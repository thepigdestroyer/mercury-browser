/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: a11y-1 item 4: `VecDeque` and `FxHashSet` were only used by the name-from-descendants code
// that `semantics::update_semantics` replaces.
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::LazyLock;

use accesskit::{Affine, NodeId, Role};
use app_units::Au;
use bitflags::bitflags;
use euclid::Rect;
use layout_api::{
    ARIA_ROLE_TO_ACCESSKIT_ROLE, AccessibilityDamage, BoxAreaType, LayoutElement, LayoutNode,
    LayoutNodeType, SUPPORTED_ARIA_ROLES,
};
use mercury_a11y::text::RunSpec;
use num_traits::ToPrimitive;
use rustc_hash::FxHashMap;
use script::layout_dom::{ServoLayoutElement, ServoLayoutNode};
use servo_base::print_tree::PrintTree;
use servo_base::text::RangeAny;
use servo_config::pref;
use style::dom::{NodeInfo, OpaqueNode};
use style_traits::CSSPixel;
use web_atoms::{LocalName, local_name, ns};
use webrender_api::units::LayoutVector2D;

use super::accessibility_tree::{AccessibilityTree, AccessibilityUpdate, TreeChange};
// Mercury: a11y-1 item 4: roles, names, states and relations are computed in `semantics.rs`.
use super::{dom_adapter, semantics};
use crate::ArcRefCell;
use crate::accessibility::AccessibilityContext;
use crate::cell::WeakRefCell;
use crate::query::{BoxAreaInclusion, process_box_area_request};

/// Convert a rectangle as layout reports it into the one [`accesskit`] wants.
fn au_rect_to_accesskit_rect(rect: Rect<Au, CSSPixel>) -> accesskit::Rect {
    accesskit::Rect::new(
        rect.min_x().to_f64_px(),
        rect.min_y().to_f64_px(),
        rect.max_x().to_f64_px(),
        rect.max_y().to_f64_px(),
    )
}

fn scroll_offset_to_affine(layout_vector: LayoutVector2D) -> Affine {
    Affine::translate((
        -layout_vector.x.to_f64().unwrap_or(0.),
        -layout_vector.y.to_f64().unwrap_or(0.),
    ))
}

/// Mercury: A11Y-2 EE10: walk one subtree of a scrolled node and give each node the part of the
/// scroller's translation it needs. `translated` is whether an ancestor already carries it:
/// a node that scrolls is translated once, at the outermost scrolling node; a node that does not
/// scroll (`position: fixed`) gets the inverse, so the composed transform (AccessKit multiplies
/// through ancestors) stays identity, and its subtree needs nothing more.
fn apply_scroll_translation(
    node: &ArcRefCell<AccessibilityNode>,
    scroller: u64,
    transform: Affine,
    translated: bool,
    scrolled: Option<u64>,
    update: &mut AccessibilityUpdate,
) {
    let mut node_ref = node.borrow_mut();
    if node_ref.is_hidden() {
        return;
    }
    // A node with no box (text, a synthetic child) moves exactly like its parent.
    let scrolls = match (node_ref.scroll_chain.as_deref(), scrolled) {
        (Some(chain), Some(index)) => mercury_a11y::geometry::scroll_applies(chain, index),
        (_, None) if node_ref.opaque_node().is_some() => true,
        _ => translated,
    };
    let contribution = if scrolls {
        if translated {
            Affine::IDENTITY
        } else {
            transform
        }
    } else if translated {
        transform.inverse()
    } else {
        Affine::IDENTITY
    };
    node_ref.set_scroll_contribution(scroller, contribution);
    if node_ref.dirty_state().updated() {
        update.add(&mut *node_ref);
    }
    for child in node_ref.children() {
        apply_scroll_translation(child, scroller, transform, scrolls, scrolled, update);
    }
}

pub(super) struct AccessibilityNode {
    /// The unique ID for the node. This is used both as a key in [`AccessibilityTree`]'s cache of
    /// nodes, and as an identifier in [`accesskit`] datastructures: [`accesskit::Node`]s,
    /// [`accesskit::TreeUpdate`]s and [`accesskit::ActionRequest`]s.
    id: NodeId,
    /// The computed [`accesskit::Node`] data. This will be copied and serialized into a
    /// [`accesskit::TreeUpdate`] whenever it is changed during an update.
    accesskit_node: accesskit::Node,
    /// This node's parent, if any.
    parent_node: Option<WeakRefCell<AccessibilityNode>>,
    /// All this node's children.
    child_nodes: Vec<ArcRefCell<AccessibilityNode>>,
    /// The [`OpaqueNode`] for the DOM node which corresponds to this accessibility node, if any.
    /// An accessibility node may not correspond to a DOM node if it corresponds to a
    /// pseudo-element, or in a test.
    opaque_node: Option<OpaqueNode>,
    // Mercury: ancestry from the last live layout pass, absent for boxless nodes.
    scroll_chain: Option<Box<[mercury_a11y::geometry::SpatialKind]>>,
    /// This node's scroll offset, if it is a scroll container which has scrolled. This is used to
    /// translate this node's children.
    scroll_offset: Option<LayoutVector2D>,
    /// Mercury: A11Y-2 EE10: the scroll tree index last applied as a translation to the children,
    /// so that a later re-apply (new children) can still skip fixed-position ones.
    last_scrolled: Option<u64>,
    /// Mercury: A11Y-2 EE10: the transform each scroll container contributes to this node, by
    /// scroller index (the root scroller is `u64::MAX`). Kept per scroller so a re-apply is
    /// idempotent and nested scrollers compose; the node's own transform is their product.
    scroll_contributions: BTreeMap<u64, Affine>,
    /// Mercury: A11Y-2 EE10-a: this node is a `display: contents` element, so its bounds are the
    /// union of its children's, recomputed at the end of every update that reaches it.
    is_contents: bool,
    /// Any dirty state for the current update.
    dirty_state: DirtyState,
    // Mercury: A11Y-2 EE6-B. The `TextRun` children built from layout (one per line-box fragment, or
    // more when split at AccessKit's 255-character limit). They are synthetic: no DOM node is behind
    // them, so they are owned here and reconciled by `text_runs::update_children`, not by the DOM
    // child diff. Empty for every node that is not a text node or a text control.
    text_run_children: Vec<ArcRefCell<AccessibilityNode>>,
    // Mercury: A11Y-2 EE6-C. The run specs behind `text_run_children`, in the same order: what the
    // selection maths (`mercury_a11y::text`) needs to clip a document selection to this node.
    text_run_specs: Vec<RunSpec>,
    // Mercury: A11Y-2 EE6-C. On a text-run node: the DOM offset of each of its characters, plus one
    // past the end. Empty for every other node. It is how a `SetTextSelection` action's run
    // positions become DOM offsets.
    text_run_dom_offsets: Vec<usize>,
    // Mercury: a11y-1 item 4: a node is hidden when layout hides it (`display: none`) or its semantics
    // do (`aria-hidden`, `inert`, `visibility: hidden`); two flags, so that one does not clear the other.
    layout_hidden: bool,
    semantic_hidden: bool,
    // Mercury: a11y-1 item 4: what the node's `id` (and, for a `<label>`, `for`) were when its semantics
    // were last computed, so that a change tells `semantics::apply_followups` that elements which
    // referred to the old value must be computed again.
    id_signature: Option<Box<str>>,
    // Mercury: A11Y-2 EE9: the `ListMarker` child of a list item, kept apart from the DOM children
    // (like the text runs) so the DOM child diff never removes it as if it were a DOM node.
    list_marker_child: Option<ArcRefCell<AccessibilityNode>>,
}

impl AccessibilityNode {
    pub(super) fn new(id: NodeId) -> Self {
        Self::new_with_role(id, Role::Unknown)
    }

    pub(super) fn new_with_role(id: NodeId, role: Role) -> Self {
        Self {
            id,
            accesskit_node: accesskit::Node::new(role),
            parent_node: None,
            child_nodes: vec![],
            opaque_node: None,
            scroll_chain: None,
            scroll_offset: None,
            last_scrolled: None, // Mercury: A11Y-2 EE10
            scroll_contributions: BTreeMap::new(), // Mercury: A11Y-2 EE10
            is_contents: false, // Mercury: A11Y-2 EE10-a
            dirty_state: DirtyState::empty(),
            text_run_children: vec![], // Mercury: A11Y-2 EE6-B
            text_run_specs: vec![],    // Mercury: A11Y-2 EE6-C
            text_run_dom_offsets: vec![], // Mercury: A11Y-2 EE6-C
            layout_hidden: false,   // Mercury: a11y-1 item 4
            semantic_hidden: false, // Mercury: a11y-1 item 4
            id_signature: None,     // Mercury: a11y-1 item 4
            list_marker_child: None, // Mercury: A11Y-2 EE9
        }
    }

    /// Update this node and its subtree based on damage from the DOM.
    ///
    /// - First, if this node has damage from the DOM to be resolved, update the node from the DOM
    ///   tree, recursively populating any new children.
    /// - Next, recursively call this method for any children which are dirty, or have dirty
    ///   descendants.
    /// - Finally, update any properties on this node which are may have changed due to other
    ///   changes in the tree.
    ///
    /// At the end of this method, both `has_dirty_descendants` and `is_dirty` should be false for
    /// this node and all its descendants.
    pub(super) fn update_subtree<'update>(
        &mut self,
        ref_self: ArcRefCell<Self>,
        damage_from_parent: AccessibilityDamage,
        hidden: bool,
        context: &AccessibilityContext,
        tree: &mut AccessibilityTree,
        update: &mut AccessibilityUpdate<'update>,
    ) -> LocalAccessibilityDamage {
        let mut local_damage = LocalAccessibilityDamage::empty();

        let dom_node = update.dom_node(&self.id);
        let mut damage = update.take_damage(&self.id) | damage_from_parent; // Mercury: a11y-1 item 4: `mut`
        let mut children_changed = false;

        if let Some(dom_node) = dom_node {
            self.scroll_chain = super::geometry::scroll_chain(
                &context.stacking_context_tree.paint_info.scroll_tree, dom_node,
            );
            local_damage.insert(self.update_properties_and_children_from_dom_node(
                &ref_self, &dom_node, damage, hidden, context, tree, update,
            ));
            // Mercury: a11y-1 item 4: a node that is no longer hidden by its semantics has no bounds
            // yet (they are not computed in a hidden subtree), nor have its descendants: treat it as
            // having layout damage. `update_properties_and_children_from_dom_node` already walked the
            // children for the same reason.
            if local_damage.contains(LocalAccessibilityDamage::VisibilityChanged) &&
                !self.is_hidden()
            {
                damage |= AccessibilityDamage::Layout;
            }
            // Mercury: a11y-1 item 4: other nodes' names may depend on this node's children.
            if local_damage.contains(LocalAccessibilityDamage::SubtreeChanged) {
                update.semantics.note_children_changed(dom_node);
            }
            local_damage
                .insert(self.update_node_from_layout(&dom_node, damage, hidden, context, update));

            if local_damage.contains(LocalAccessibilityDamage::SubtreeChanged) {
                children_changed = true;
            }

            self.dirty_state -= DirtyState::HasDamage;
        }

        let layout_damage = damage & AccessibilityDamage::Layout;
        if self.dirty_state.descendant_has_damage() || !layout_damage.is_empty() {
            for child_node in self.children() {
                let child_node_ref = child_node.clone();
                let mut child_node = child_node.borrow_mut();
                let child_local_damage = child_node.update_subtree(
                    child_node_ref,
                    layout_damage,
                    hidden || self.is_hidden(),
                    context,
                    tree,
                    update,
                );
                if !child_local_damage.is_empty() {
                    local_damage.insert(LocalAccessibilityDamage::SubtreeChanged);
                    if child_local_damage.contains(LocalAccessibilityDamage::VisibilityChanged) {
                        children_changed = true;
                    }
                }
            }
        }
        self.dirty_state -= DirtyState::DescendantHasDamage;

        if children_changed && let Some(scroll_offset) = self.scroll_offset {
            // If this node may have new, or newly-visible, children, update their scroll offsets.
            // Mercury: A11Y-2 EE10: with the same fixed-position rule as the first application.
            self.set_scroll_offset(scroll_offset, update, self.last_scrolled);
        }

        // Mercury: A11Y-2 EE10-a: a `display: contents` node has no box; its bounds are the union
        // of its children's, which are final only now (the loop above updated them). This runs
        // from the node's own flag and not from a DOM node: on a partial update the contents node
        // may be reached only through `DescendantHasDamage` and have no DOM node of its own.
        if self.is_contents {
            super::geometry::contents_bounds(self);
        }

        local_damage.insert(self.update_node_local(local_damage, update));

        if self.dirty_state.updated() {
            update.add(self);
        }

        local_damage
    }

    /// Update each of this node's ancestors based on changes which have already been applied in the
    /// tree.
    pub(super) fn update_ancestors(
        &self,
        local_damage: LocalAccessibilityDamage,
        update: &mut AccessibilityUpdate,
    ) {
        if local_damage.is_empty() {
            return;
        }
        for node in self.ancestors() {
            let mut node = node.borrow_mut();
            node.update_node_local(LocalAccessibilityDamage::SubtreeChanged, update);
            node.dirty_state -= DirtyState::DescendantHasDamage;
            if node.dirty_state.updated() {
                update.add(&mut node);
            }
        }
    }

    pub(super) fn initialize_from_dom_node(&mut self, dom_node: &ServoLayoutNode) {
        self.opaque_node = Some(dom_node.opaque());
        if let Some(dom_element) = dom_node.as_element() {
            let local_name = dom_element.local_name().to_ascii_lowercase();
            self.set_html_tag(&local_name);
        }
    }

    /// Update the given [`AccessibilityNode`] from its corresponding DOM node and
    /// [`AccessibilityDamage`].
    /// If it has new children, those will be created here, but not yet populated.
    // Any changed nodes will be added to the given [`AccessibilityUpdate`].
    fn update_properties_and_children_from_dom_node<'update>(
        &mut self,
        ref_self: &ArcRefCell<Self>,
        dom_node: &ServoLayoutNode<'update>,
        mut dom_damage: AccessibilityDamage, // Mercury: a11y-1 item 4: `mut`
        hidden: bool, // Mercury: A11Y-2 EE6-B: an ancestor is hidden: no text runs below it
        context: &AccessibilityContext, // Mercury: A11Y-2 EE6-B: the fragment tree for text runs
        tree: &mut AccessibilityTree,
        update: &mut AccessibilityUpdate<'update>,
    ) -> LocalAccessibilityDamage {
        let mut local_damage = LocalAccessibilityDamage::empty();

        if dom_damage.is_empty() {
            return local_damage;
        }

        // We check for layout damage here because we need to walk the DOM children of nodes with
        // layout damage in order to be able to recompute their bounds. Text nodes don't have
        // child nodes, so if the only damage is layout, we can early return here.
        // Mercury: resize and selection changes also affect synthetic text children.
        if dom_node.is_text_node() || dom_adapter::is_text_control(dom_node) {
            dom_damage |= AccessibilityDamage::Children;
        }

        update.counters.nodes_updated_from_dom += 1;

        // Elements revealed by a layout change may have had neither a name
        // nor a role while unstyled. Recompute these from the current style.
        if dom_damage.intersects(AccessibilityDamage::Node | AccessibilityDamage::Layout) {
            // Mercury: a11y-1 item 4: the semantics need the tree (relations) and the update (the id index).
            local_damage.insert(self.update_properties_from_dom_node(dom_node, tree, update));
        }

        // Mercury: a11y-1 item 4: a node that stopped being hidden by its semantics needs its
        // children and their bounds again (see `update_subtree`).
        if local_damage.contains(LocalAccessibilityDamage::VisibilityChanged) && !self.is_hidden() {
            dom_damage |= AccessibilityDamage::Layout;
        }

        if dom_damage.intersects(AccessibilityDamage::Children | AccessibilityDamage::Layout) {
            // If this node has damage from layout, this ensures that all of its children have
            // their corresponding DOM nodes in `update`.
            local_damage.insert(
                self.update_children_from_dom_node(ref_self, dom_node, hidden, context, tree, update),
            );
        }

        local_damage
    }

    /// Update this node's [`Self::children`] from its corresponding DOM node.
    /// If it has new children, those will be created here, but not yet populated.
    fn update_children_from_dom_node<'update>(
        &mut self,
        ref_self: &ArcRefCell<AccessibilityNode>,
        dom_node: &ServoLayoutNode<'update>,
        hidden: bool, // Mercury: A11Y-2 EE6-B: an ancestor is hidden: no text runs below it
        context: &AccessibilityContext, // Mercury: A11Y-2 EE6-B: the fragment tree for text runs
        tree: &mut AccessibilityTree,
        update: &mut AccessibilityUpdate<'update>,
    ) -> LocalAccessibilityDamage {
        let mut local_damage = LocalAccessibilityDamage::empty();
        // Mercury: a11y-1 item 4: an `<iframe>` has no children here: its node is a graft.
        // Mercury: A11Y-2 EE6-B: the text runs are detached first, so the DOM child diff below
        // never treats them as removed DOM children (they have no opaque node).
        self.detach_text_run_children();
        // Mercury: A11Y-2 EE9: same for the list marker child.
        self.detach_list_marker();
        let previous_marker = self.list_marker_child().cloned();
        let weak_self = ref_self.downgrade();
        let mut remaining_dom_children = dom_adapter::flat_children(dom_node).peekable();
        let mut old_child_ids = self.child_ids().iter().peekable();

        // Iterate over existing children and DOM children while they match. No action is necessary
        // for these nodes.
        let mut unchanged_count = 0usize;
        while let Some(&old_id) = old_child_ids.peek() &&
            let Some(dom_child) = remaining_dom_children.peek()
        {
            if tree.existing_id_for_opaque(dom_child.opaque()) == Some(*old_id) {
                update.insert_dom_node(*old_id, *dom_child);
                unchanged_count += 1;
                old_child_ids.next();
                remaining_dom_children.next();
            } else {
                break;
            }
        }

        // If we iterated over all the DOM children without finding any changes, the DOM child list
        // is done; the text runs below are still reconciled (layout may have moved them).
        if old_child_ids.peek().is_some() || remaining_dom_children.peek().is_some() {
            // Remove all child nodes after the first `unchanged_count`.
            self.child_nodes.truncate(unchanged_count);
            let mut new_child_ids = Vec::from(self.child_ids());
            for removed_child_id in new_child_ids.split_off(unchanged_count) {
                update.set_tree_state_change(removed_child_id, TreeChange::Removed);
            }

            // Then, (re-)add all the remaining DOM children. Note that this means that some children
            // may end up being "Moved" even though they haven't changed parents, and may even be in the
            // same position as previously.
            for dom_child in remaining_dom_children {
                let (child_id, child_ref) = tree.get_or_create_node(&dom_child, update);
                // TODO(#47162): Since we need to update bounds for all nodes, we need to ensure every
                // AccessibilityNode has a corresponding DOM node available to be retrieved from the
                // AccessibilityUpdate. Once we no longer update bounds on all nodes, we won't need to
                // add all nodes like this.
                update.insert_dom_node(child_id, dom_child);

                // Update self.child_nodes in place.
                self.child_nodes.push(child_ref.clone());
                new_child_ids.push(child_id);

                let mut child = child_ref.borrow_mut();
                child.parent_node = Some(weak_self.clone());

                if update.is_new(&child_id) {
                    self.dirty_state |= DirtyState::DescendantHasDamage;
                } else {
                    update.set_tree_state_change(child_id, TreeChange::PendingMove);
                }

                self.dirty_state
                    .propagate_descendant_has_damage(child.dirty_state);
            }

            // We can't update the AccessKit node's `children` in place, so we build up the full list
            // and then set it here.
            self.accesskit_node.set_children(new_child_ids);
            self.dirty_state |= DirtyState::Updated;

            local_damage.insert(LocalAccessibilityDamage::SubtreeChanged);
        }

        // Mercury: A11Y-2 EE6-B. After the DOM child diff (which drops the previous runs from the
        // child list): build the text runs from layout and re-append the ones that did not change.
        if let Some(marker) = previous_marker {
            self.append_list_marker(marker, weak_self.clone());
        }
        local_damage.insert(super::text_runs::update_children(
            self, dom_node, hidden, context, tree, update, weak_self,
        ));

        local_damage
    }

    /// Update this node's properties from its corresponding DOM node.
    // Mercury: a11y-1 item 4: takes the tree and the update, which `semantics::update_semantics` needs.
    fn update_properties_from_dom_node<'update>(
        &mut self,
        dom_node: &ServoLayoutNode<'update>,
        tree: &mut AccessibilityTree,
        update: &mut AccessibilityUpdate<'update>,
    ) -> LocalAccessibilityDamage {
        let mut local_damage = if let Some(dom_element) = dom_node.as_element() {
            self.set_properties_from_dom_element(&dom_element)
        } else if dom_node.type_id() == Some(LayoutNodeType::Text) {
            self.set_role(Role::TextRun)
        } else {
            self.set_role(Role::GenericContainer)
        };
        // Mercury: a11y-1 item 4: role, name, description, states, value, relations and actions
        // come from `mercury_a11y` (the text value is set from the rendered text in
        // `update_node_from_layout`).
        local_damage.insert(semantics::update_semantics(self, dom_node, tree, update));
        local_damage
    }

    fn set_properties_from_dom_element(
        &mut self,
        element: &ServoLayoutElement<'_>,
    ) -> LocalAccessibilityDamage {
        let local_name = element.local_name().to_ascii_lowercase();

        let mut local_damage = LocalAccessibilityDamage::empty();

        let role = if let Some(aria_role) = role_from_role_attribute(element) {
            // Role from `role` attribute takes precedence.
            Some(aria_role)
        } else if let Some(&html_element_role) = HTML_ELEMENT_ROLE_MAPPINGS.get(&local_name) {
            // HTML_ELEMENT_ROLE_MAPPINGS are for roles which can be straightforwardly mapped from
            // the element's tag name with no other computation.
            Some(html_element_role)
        } else {
            None
        };

        match local_name {
            local_name!("a") => {
                local_damage.insert(self.set_properties_from_anchor_element(element, role));
            },
            _ => local_damage.insert(self.set_role(role.unwrap_or(Role::GenericContainer))),
        }

        local_damage
    }

    fn set_properties_from_anchor_element(
        &mut self,
        element: &ServoLayoutElement<'_>,
        role: Option<Role>,
    ) -> LocalAccessibilityDamage {
        let local_damage = LocalAccessibilityDamage::empty();
        // Upstream's anchor URL, kept beside Mercury's semantics (which owns the role and the
        // actions): <a> with href has an implicit role of `link` unless it is overridden.
        if let Some(href) = element.attribute(&ns!(), &local_name!("href")) {
            if role.unwrap_or(Role::Link) == Role::Link {
                self.set_url(href);
            }
        } else {
            self.clear_url();
        }

        local_damage
    }

    /// Update this node's bounds from the current layout geometry.
    fn update_node_from_layout(
        &mut self,
        dom_node: &ServoLayoutNode<'_>,
        layout_damage: AccessibilityDamage,
        hidden: bool,
        context: &AccessibilityContext,
        update: &mut AccessibilityUpdate,
    ) -> LocalAccessibilityDamage {
        let mut local_damage = LocalAccessibilityDamage::empty();
        // Mercury: A11Y-2 EE10: the bounds of this node from its fragments: the union of the
        // border boxes, transformed by the reference frames (no scroll). `None` for a node with
        // no box (text, `display: contents`): the code below falls back to the box-area query.
        let geometric_bounds = super::geometry::bounds_for(self, dom_node, context);

        // Don't update bounds on nodes in hidden subtrees.
        if hidden || !layout_damage.intersects(AccessibilityDamage::Layout) {
            return local_damage;
        }

        if let Some(dom_element) = dom_node.as_element() &&
            dom_element.style_data().is_some()
        {
            let data = dom_element.element_data();
            let style = data.styles.primary();
            if style.get_display().is_none() {
                self.clear_bounds();
                local_damage.insert(self.set_hidden());
            } else {
                local_damage.insert(self.clear_hidden());
            }
            // Mercury: A11Y-2 EE10-a: a `display: contents` node has no box; remember it so
            // `update_subtree` recomputes its union at the end of every update that reaches it.
            self.is_contents = style.get_box().display.is_contents();
        } else if dom_node.is_text_node() {
            if let Some(layout_data) = dom_node.layout_data() &&
                let Some(rendered_text) = layout_data.rendered_text(RangeAny::new(None, None)) &&
                !rendered_text.is_empty()
            {
                log::trace!("node text length = {}", rendered_text.len());
                // FIXME: this should take into account editing selection units (grapheme clusters?)
                local_damage.insert(self.set_value(rendered_text.as_str()));
                local_damage.insert(self.clear_hidden());
            } else {
                local_damage.insert(self.set_hidden());
            };

            return local_damage;
        }

        if self.is_hidden() {
            return local_damage;
        }

        update.counters.nodes_updated_bounds += 1;

        // Border box without transforms. Bounds are in CSS pixels, relative to the document origin;
        // scroll containers set translations on their child nodes, and the embedder's graft node
        // carries the transform that composes them into AccessKit's coordinate space (see the
        // "Coordinates" section of
        // <https://docs.rs/accesskit/latest/accesskit/struct.Node.html>).
        // Mercury: A11Y-2 EE10: `geometry::bounds_for` answered above with the AABB of the
        // transformed border box (reference frames only); the box-area query is the fallback.
        let bounds = geometric_bounds.or_else(|| {
            process_box_area_request(
                context.layout_thread,
                context.stacking_context_tree,
                *dom_node,
                BoxAreaType::Border,
                BoxAreaInclusion::Inlines,
            )
            .map(au_rect_to_accesskit_rect)
        });

        // For now only nodes with a box of their own get bounds; anything else, including
        // `display: none` content, gets its bounds cleared. That leaves two kinds of nodes
        // without geometry which assistive technology would like to have some:
        //
        // TODO(#47164): A text node never has bounds of its own: `LayoutBox::Text` has no
        // `LayoutBoxBase`, and `Fragment::Text` has no box area, so the query above always returns
        // `None` for one. Text nodes should get the union of the rectangles of their own
        // `Fragment::Text` fragments, once `cumulative_box_area_rect()` can handle those.
        //
        // TODO(#47163): A `display: contents` element generates no box either. Other
        // engines (Blink, WebKit, Gecko) compute its bounds as the union of the bounding boxes of
        // its rendered descendants.
        match bounds {
            Some(bounds) => self.set_bounds(bounds),
            None => self.clear_bounds(),
        }
        local_damage
    }

    /// Update this node's properties based on changes already made to the accessibility tree.
    /// For example, if there were nodes added or removed in its subtree, its computed text may have
    /// changed, so that will be recomputed here.
    /// If any changes are made, add this node to the given [`AccessibilityUpdate`].
    fn update_node_local(
        &mut self,
        local_damage: LocalAccessibilityDamage,
        update: &mut AccessibilityUpdate,
    ) -> LocalAccessibilityDamage {
        let new_damage = LocalAccessibilityDamage::empty(); // Mercury: a11y-1 item 4: no longer `mut`
        if local_damage.is_empty() {
            return new_damage;
        }

        update.counters.nodes_updated_from_tree += 1;

        // Mercury: a11y-1 item 4: upstream recomputed the name of a heading or link here from its
        // descendants' text runs when the subtree or the role changed. Names are computed from the
        // DOM now (`semantics::update_semantics`), and `semantics::apply_followups` recomputes the
        // nodes whose name depends on a node that changed (an ancestor that names itself from its
        // content, a control and its `<label>`, ...). Removed: `label_from_descendants`,
        // `NAME_FROM_CONTENTS_ROLES`, `set_label`, `clear_label` and `value`.

        new_damage
    }

    pub(super) fn print(&self, print_tree: &mut PrintTree, tree: &AccessibilityTree) {
        let focused = if tree.focused_node_id() == Some(self.id) {
            "[focused] "
        } else {
            ""
        };
        let node_string = format!("{focused}{self:?}");

        if self.child_nodes.is_empty() {
            print_tree.add_item(node_string);
            return;
        }

        print_tree.new_level(node_string);

        for child in self.children() {
            child.borrow().print(print_tree, tree);
        }
        print_tree.end_level();
    }

    pub(super) fn clone_accesskit_node(&self) -> accesskit::Node {
        self.accesskit_node.clone()
    }

    pub(super) fn id(&self) -> NodeId {
        self.id
    }

    pub(super) fn opaque_node(&self) -> Option<OpaqueNode> {
        self.opaque_node
    }

    pub(super) fn dirty_state(&self) -> DirtyState {
        self.dirty_state
    }

    pub(super) fn add_dirty_state(&mut self, state: DirtyState) {
        self.dirty_state |= state;
    }

    pub(super) fn remove_dirty_state(&mut self, state: DirtyState) {
        self.dirty_state -= state;
    }

    pub(super) fn parent(&self) -> Option<ArcRefCell<AccessibilityNode>> {
        self.parent_node.as_ref().and_then(|weak| weak.upgrade())
    }

    pub(super) fn children(
        &self,
    ) -> impl DoubleEndedIterator<Item = &ArcRefCell<AccessibilityNode>> {
        self.child_nodes.iter()
    }

    #[cfg(test)]
    pub(super) fn set_children_for_testing(
        &mut self,
        child_ids: Vec<NodeId>,
        child_nodes: Vec<ArcRefCell<AccessibilityNode>>,
    ) {
        self.accesskit_node.set_children(child_ids);
        self.child_nodes = child_nodes;
    }

    pub(super) fn ancestors(&self) -> impl Iterator<Item = ArcRefCell<AccessibilityNode>> {
        AccessibilityNodeIterator::new(self.parent(), |node| node.parent_node.clone()?.upgrade())
    }

    pub(super) fn child_ids(&self) -> &[NodeId] {
        self.accesskit_node.children()
    }

    // Mercury: A11Y-2 EE6-B. Detach the synthetic text-run children from the child list (the DOM
    // children stay) before the DOM child diff, so the diff never sees them; the runs themselves
    // stay in `text_run_children` for the text-run reconciliation that follows it.
    pub(super) fn detach_text_run_children(&mut self) {
        if self.text_run_children.is_empty() {
            return;
        }
        let old_ids: rustc_hash::FxHashSet<NodeId> = self
            .text_run_children
            .iter()
            .map(|node| node.borrow().id())
            .collect();
        self.child_nodes
            .retain(|child| !old_ids.contains(&child.borrow().id()));
        let ids: Vec<NodeId> = self.child_nodes.iter().map(|child| child.borrow().id()).collect();
        self.accesskit_node.set_children(ids);
    }

    // Mercury: A11Y-2 EE9. Detach the `ListMarker` child before the DOM child diff, so the diff
    // never treats it as a removed DOM child.
    pub(super) fn detach_list_marker(&mut self) {
        let Some(marker) = &self.list_marker_child else {
            return;
        };
        let id = marker.borrow().id();
        self.child_nodes
            .retain(|child| child.borrow().id() != id);
        let ids: Vec<NodeId> = self.child_nodes.iter().map(|child| child.borrow().id()).collect();
        self.accesskit_node.set_children(ids);
    }

    // Mercury: A11Y-2 EE9. Drop the `ListMarker` child for good (its node is removed from the tree
    // by the caller).
    pub(super) fn clear_list_marker(&mut self) -> Option<ArcRefCell<AccessibilityNode>> {
        self.detach_list_marker();
        self.list_marker_child.take()
    }

    // Mercury: A11Y-2 EE9. The `ListMarker` child, if any.
    pub(super) fn list_marker_child(&self) -> Option<&ArcRefCell<AccessibilityNode>> {
        self.list_marker_child.as_ref()
    }

    // Mercury: A11Y-2 EE9. Append a `ListMarker` child after the DOM children.
    pub(super) fn append_list_marker(
        &mut self,
        marker: ArcRefCell<AccessibilityNode>,
        parent: WeakRefCell<AccessibilityNode>,
    ) {
        marker.borrow_mut().parent_node = Some(parent);
        let id = marker.borrow().id();
        if !self
            .child_nodes
            .iter()
            .any(|child| child.borrow().id() == id)
        {
            self.child_nodes.push(marker.clone());
            self.accesskit_node.push_child(id);
        }
        self.list_marker_child = Some(marker);
        self.dirty_state |= DirtyState::Updated;
    }

    // Mercury: A11Y-2 EE6-B. The text runs the node had before the current reconciliation.
    pub(super) fn text_run_children(&self) -> &[ArcRefCell<AccessibilityNode>] {
        &self.text_run_children
    }

    // Mercury: A11Y-2 EE6-C. The specs of those runs, in the same order.
    pub(super) fn text_run_specs(&self) -> &[RunSpec] {
        &self.text_run_specs
    }

    pub(super) fn set_text_run_specs(&mut self, specs: Vec<RunSpec>) {
        self.text_run_specs = specs;
    }

    // Mercury: A11Y-2 EE6-C. On a run: its DOM offsets, one per character plus one past the end.
    pub(super) fn set_text_run_dom_offsets(&mut self, offsets: Vec<usize>) {
        self.text_run_dom_offsets = offsets;
    }

    /// The DOM offset of the character at `index` of this run (the end for the last index).
    pub(super) fn text_run_dom_offset(&self, index: usize) -> usize {
        self.text_run_dom_offsets
            .get(index)
            .copied()
            .or_else(|| self.text_run_dom_offsets.last().copied())
            .unwrap_or(index)
    }

    // Mercury: A11Y-2 EE6-C. Set or clear the node's text selection; damage only when it changed.
    pub(super) fn set_text_selection(
        &mut self,
        selection: Option<accesskit::TextSelection>,
    ) -> LocalAccessibilityDamage {
        if self.accesskit_node.text_selection() == selection.as_ref() {
            return LocalAccessibilityDamage::empty();
        }
        match selection {
            Some(selection) => self.accesskit_node.set_text_selection(selection),
            None => self.accesskit_node.clear_text_selection(),
        }
        self.dirty_state |= DirtyState::Updated;
        LocalAccessibilityDamage::TextChanged
    }

    // Mercury: A11Y-2 EE6-B. Append the synthetic text-run children after the DOM children, in the
    // order AccessKit reads them, and give each the parent pointer the tree's integrity check
    // expects.
    pub(super) fn append_text_run_children(
        &mut self,
        runs: Vec<ArcRefCell<AccessibilityNode>>,
        parent: WeakRefCell<AccessibilityNode>,
    ) {
        if runs.is_empty() && self.text_run_children.is_empty() {
            return;
        }
        for run in &runs {
            run.borrow_mut().parent_node = Some(parent.clone());
        }
        let mut ids: Vec<NodeId> = self.child_ids().to_vec();
        for run in &runs {
            ids.push(run.borrow().id());
        }
        self.child_nodes.extend(runs.iter().cloned());
        self.accesskit_node.set_children(ids);
        self.text_run_children = runs;
        self.dirty_state |= DirtyState::Updated;
    }

    pub(super) fn set_scroll_offset(
        &mut self,
        offset: LayoutVector2D,
        update: &mut AccessibilityUpdate,
        scrolled: Option<u64>,
    ) {
        self.scroll_offset = Some(offset);
        self.last_scrolled = scrolled;
        let scroller = scrolled.unwrap_or(u64::MAX);
        let transform = scroll_offset_to_affine(offset);
        for child in self.children() {
            apply_scroll_translation(child, scroller, transform, false, scrolled, update);
        }
    }

    /// Mercury: A11Y-2 EE10: set this node's contribution of one scroll container and recompute
    /// its transform as the product of every scroller's contribution.
    fn set_scroll_contribution(&mut self, scroller: u64, contribution: Affine) {
        if contribution == Affine::IDENTITY {
            self.scroll_contributions.remove(&scroller);
        } else {
            self.scroll_contributions.insert(scroller, contribution);
        }
        let mut total = Affine::IDENTITY;
        for contribution in self.scroll_contributions.values() {
            total = total * *contribution;
        }
        self.set_transform(total);
    }

    pub(super) fn role(&self) -> Role {
        self.accesskit_node.role()
    }

    pub(super) fn set_role(&mut self, role: Role) -> LocalAccessibilityDamage {
        if role == self.accesskit_node.role() {
            return LocalAccessibilityDamage::empty();
        }
        self.accesskit_node.set_role(role);
        self.dirty_state |= DirtyState::Updated;
        LocalAccessibilityDamage::RoleChanged
    }

    fn label(&self) -> Option<&str> {
        self.accesskit_node.label()
    }

    // Mercury: a11y-1 item 4: `set_label` and `clear_label` are removed (the name is part of the node
    // that `semantics::update_semantics` computes); `accesskit_node` and `replace_accesskit_node` below
    // are how it reads and replaces that node.

    /// Remember the `id`/`for` signature of the DOM node. Returns whether the node had one before and it
    /// is different now (the node lost an id that other elements may have referred to).
    pub(super) fn replace_id_signature(&mut self, signature: Option<String>) -> bool {
        let changed = self
            .id_signature
            .as_deref()
            .is_some_and(|old| Some(old) != signature.as_deref());
        self.id_signature = signature.map(String::into_boxed_str);
        changed
    }

    /// The accesskit node as it is now.
    pub(super) fn accesskit_node(&self) -> &accesskit::Node {
        &self.accesskit_node
    }

    /// Mercury: A11Y-2 EE8/EE9: change the accesskit node in place (table data, live text),
    /// marking the node as updated.
    pub(super) fn with_accesskit_node(&mut self, change: impl FnOnce(&mut accesskit::Node)) {
        change(&mut self.accesskit_node);
        self.dirty_state |= DirtyState::Updated;
    }

    /// Replace the accesskit node with a computed one (see `semantics::merge_computed`, which keeps
    /// the children, bounds, transform and hidden flag this node owns).
    pub(super) fn replace_accesskit_node(&mut self, accesskit_node: accesskit::Node) {
        self.accesskit_node = accesskit_node;
        self.dirty_state |= DirtyState::Updated;
    }

    fn html_tag(&self) -> Option<&str> {
        self.accesskit_node.html_tag()
    }

    fn set_html_tag(&mut self, html_tag: &str) {
        if Some(html_tag) == self.accesskit_node.html_tag() {
            return;
        }
        self.accesskit_node.set_html_tag(html_tag);
        self.dirty_state |= DirtyState::Updated;
    }

    fn value(&self) -> Option<&str> {
        self.accesskit_node.value()
    }

    fn set_value(&mut self, value: &str) -> LocalAccessibilityDamage {
        if Some(value) == self.accesskit_node.value() {
            return LocalAccessibilityDamage::empty();
        }
        self.accesskit_node.set_value(value);
        self.dirty_state |= DirtyState::Updated;
        LocalAccessibilityDamage::TextChanged
    }

    pub(super) fn is_hidden(&self) -> bool {
        self.accesskit_node.is_hidden()
    }

    // Mercury: a11y-1 item 4: layout's `display: none` and the semantics' hide are two flags and the
    // node is hidden when either is set, so that `clear_hidden` (layout says visible) never clears a
    // hide that `aria-hidden` or `inert` asked for.
    fn set_hidden(&mut self) -> LocalAccessibilityDamage {
        self.layout_hidden = true;
        self.sync_hidden()
    }

    fn clear_hidden(&mut self) -> LocalAccessibilityDamage {
        self.layout_hidden = false;
        self.sync_hidden()
    }

    /// Set whether the node's semantics hide it (`aria-hidden`, `inert`, `visibility: hidden`, ...).
    pub(super) fn set_semantic_hidden(&mut self, hidden: bool) -> LocalAccessibilityDamage {
        self.semantic_hidden = hidden;
        self.sync_hidden()
    }

    /// Make the accesskit node's hidden flag the OR of the two flags.
    fn sync_hidden(&mut self) -> LocalAccessibilityDamage {
        let hidden = self.layout_hidden || self.semantic_hidden;
        if hidden == self.is_hidden() {
            return LocalAccessibilityDamage::empty();
        }
        if hidden {
            self.accesskit_node.set_hidden();
        } else {
            self.accesskit_node.clear_hidden();
        }
        self.dirty_state |= DirtyState::Updated;
        LocalAccessibilityDamage::VisibilityChanged
    }

    pub(super) fn bounds(&self) -> Option<accesskit::Rect> {
        self.accesskit_node.bounds()
    }

    pub(super) fn set_bounds(&mut self, bounds: accesskit::Rect) {
        if Some(bounds) == self.accesskit_node.bounds() {
            return;
        }
        self.accesskit_node.set_bounds(bounds);
        self.dirty_state |= DirtyState::Updated;
    }

    pub(super) fn clear_bounds(&mut self) {
        if self.accesskit_node.bounds().is_none() {
            return;
        }
        self.accesskit_node.clear_bounds();
        self.dirty_state |= DirtyState::Updated;
    }

    // Mercury: A11Y-2 (EE8): the live-region glue in `live.rs` needs to set `live`/`atomic` and the
    // announcement text, and to add and remove transient announcement children of the root.
    /// Set the live properties, and the text a platform announces when there is one. The spoken
    /// text is put in `value` (macOS/Windows) and `label` (AT-SPI) only for the update that
    /// announces it; `previous` is what this node announced last time, so the fields are cleared
    /// again instead of being read back as the region's text.
    pub(super) fn set_live(
        &mut self,
        live: accesskit::Live,
        atomic: bool,
        announcement: Option<&str>,
        previous: Option<&str>,
    ) {
        if self.accesskit_node.live() != Some(live) {
            self.accesskit_node.set_live(live);
            self.dirty_state |= DirtyState::Updated;
        }
        if self.accesskit_node.is_live_atomic() != atomic {
            if atomic {
                self.accesskit_node.set_live_atomic();
            } else {
                self.accesskit_node.clear_live_atomic();
            }
            self.dirty_state |= DirtyState::Updated;
        }
        match announcement {
            Some(announcement) => {
                if self.accesskit_node.value() != Some(announcement) {
                    self.accesskit_node.set_value(announcement);
                    self.dirty_state |= DirtyState::Updated;
                }
                // Linux AT-SPI reads a live node's name; the value is what macOS and Windows read.
                if self.accesskit_node.label() != Some(announcement) {
                    self.accesskit_node.set_label(announcement);
                    self.dirty_state |= DirtyState::Updated;
                }
            },
            None => {
                let Some(previous) = previous else {
                    return;
                };
                if self.accesskit_node.value() == Some(previous) {
                    self.accesskit_node.clear_value();
                    self.dirty_state |= DirtyState::Updated;
                }
                if self.accesskit_node.label() == Some(previous) {
                    self.accesskit_node.clear_label();
                    self.dirty_state |= DirtyState::Updated;
                }
            },
        }
    }

    /// Append `child` as this node's last child (`parent` is this node's weak handle).
    pub(super) fn push_child(
        &mut self,
        child: &ArcRefCell<AccessibilityNode>,
        parent: WeakRefCell<AccessibilityNode>,
    ) {
        let id = child.borrow().id();
        child.borrow_mut().parent_node = Some(parent);
        self.child_nodes.push(child.clone());
        self.accesskit_node.push_child(id);
        self.dirty_state |= DirtyState::Updated;
    }

    /// Remove the child with this id, if it is still one; `false` when it is already gone.
    pub(super) fn remove_child(&mut self, child_id: NodeId) -> bool {
        let Some(index) = self
            .child_nodes
            .iter()
            .position(|child| child.borrow().id() == child_id)
        else {
            return false;
        };
        self.child_nodes.remove(index);
        let children: Vec<NodeId> = self
            .accesskit_node
            .children()
            .iter()
            .copied()
            .filter(|id| *id != child_id)
            .collect();
        self.accesskit_node.set_children(children);
        self.dirty_state |= DirtyState::Updated;
        true
    }

    fn set_transform(&mut self, transform: Affine) {
        // TODO(#47166): Right now a node will only ever have a single transform from a scroll
        // container, if any. Once we correctly support CSS transforms, a node may have multiple
        // transforms, which we'll need to be able to combine.
        if self.accesskit_node.transform() == Some(&transform) {
            return;
        }
        if transform == Affine::IDENTITY {
            self.clear_transform();
            return;
        }
        self.accesskit_node.set_transform(transform);
        self.dirty_state |= DirtyState::Updated;
    }

    fn clear_transform(&mut self) {
        if self.accesskit_node.transform().is_none() {
            return;
        }
        self.accesskit_node.clear_transform();
        self.dirty_state |= DirtyState::Updated;
    }

    #[expect(unused)]
    fn url(&self) -> Option<&str> {
        self.accesskit_node.url()
    }

    fn set_url(&mut self, url: &str) {
        if let Some(existing_url) = self.accesskit_node.url() &&
            existing_url == url
        {
            return;
        }
        self.accesskit_node.set_url(url);
        self.dirty_state |= DirtyState::Updated;
    }

    fn clear_url(&mut self) {
        if self.accesskit_node.url().is_none() {
            return;
        }
        self.accesskit_node.clear_url();
        self.dirty_state |= DirtyState::Updated;
    }

    pub(super) fn assert_integrity(&self, expected_parent: Option<WeakRefCell<AccessibilityNode>>) {
        debug_assert!(pref!(expensive_accessibility_test_assertions_enabled));

        if let Some(actual_parent) = &self.parent_node {
            let expected = expected_parent.expect("Actual parent but no expected parent");
            let expected = expected.upgrade().expect("Expected parent was dropped");
            let actual = actual_parent.upgrade().expect("Actual parent was dropped");
            assert!(actual.ptr_eq(&expected));
        } else {
            assert!(
                expected_parent.is_none(),
                "Expected parent but no actual parent"
            );
        }

        assert!(
            self.dirty_state.is_empty(),
            "{self:?} has dirty state {:?}",
            self.dirty_state
        );

        let children_ids: Vec<_> = self.children().map(|child| child.borrow().id).collect();
        assert_eq!(
            children_ids,
            self.child_ids(),
            "children() IDs didn't match child_ids() for {self:?}"
        );
    }
}

impl Debug for AccessibilityNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_hidden() {
            write!(f, "[hidden] ")?;
        }
        write!(f, "{:?}: {:?}", self.id, self.role())?;

        let write_truncated = |f: &mut std::fmt::Formatter<'_>, value: &str| {
            let mut truncated = value.to_string();
            truncated.truncate(30);
            let ellipsis = if truncated.len() < value.len() {
                "…"
            } else {
                ""
            };
            let truncated = truncated.replace("\n", "↵");
            write!(f, "\"{truncated}{ellipsis}\"")
        };

        if let Some(value) = self.value() {
            write!(f, " ")?;
            write_truncated(f, value)?;
        }
        if let Some(html_tag) = self.html_tag() {
            write!(f, " (html_tag: {html_tag:?})")?;
        }
        if let Some(label) = self.label() {
            write!(f, "\nlabel: ")?;
            write_truncated(f, label)?;
        }
        if let Some(bounds) = self.bounds() {
            write!(f, "\nbounds: {bounds:?}")?;
        }
        if !self.child_ids().is_empty() {
            write!(f, "\nchildren: {:?}", self.child_ids())?;
        }
        Ok(())
    }
}

/// <https://w3c.github.io/aria/#host_general_role>
// Mercury: a11y-1 item 4: superseded by `mercury_a11y::roles`, kept so that the upstream text stays
// diffable until servo#46241 lands.
#[allow(dead_code)]
fn role_from_role_attribute(dom_element: &ServoLayoutElement<'_>) -> Option<Role> {
    let role_attribute = dom_element.attribute(&ns!(), &local_name!("role"))?;
    role_attribute
        .as_tokens()
        .iter()
        .filter_map(|role_name_in_attribute| SUPPORTED_ARIA_ROLES.get(role_name_in_attribute))
        .next()
        .and_then(|aria_role| ARIA_ROLE_TO_ACCESSKIT_ROLE.get(aria_role))
        .cloned()
}

struct AccessibilityNodeIterator<I>
where
    I: Fn(&AccessibilityNode) -> Option<ArcRefCell<AccessibilityNode>>,
{
    next_value: Option<ArcRefCell<AccessibilityNode>>,
    next_fn: I,
}

impl<I> AccessibilityNodeIterator<I>
where
    I: Fn(&AccessibilityNode) -> Option<ArcRefCell<AccessibilityNode>>,
{
    fn new(next_value: Option<ArcRefCell<AccessibilityNode>>, next_fn: I) -> Self {
        AccessibilityNodeIterator {
            next_value,
            next_fn,
        }
    }
}

impl<I> Iterator for AccessibilityNodeIterator<I>
where
    I: Fn(&AccessibilityNode) -> Option<ArcRefCell<AccessibilityNode>>,
{
    type Item = ArcRefCell<AccessibilityNode>;

    fn next(&mut self) -> Option<Self::Item> {
        let next_value = self.next_value.take();
        self.next_value = next_value
            .as_ref()
            .and_then(|node| (self.next_fn)(&node.borrow()));
        next_value
    }
}

bitflags! {
    /// Damage which was caused by changes to the accessibility tree. These changes can cause other
    /// properties to need to be re-computed based on the updated values, either on the same node or
    /// on other nodes.
    #[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
    pub(super) struct LocalAccessibilityDamage: u16 {
        /// This node's children changed, and/or any node in its subtree changed.
        const SubtreeChanged = 1 << 0;
        /// This node's computed role changed.
        const RoleChanged = 1 << 1;
        /// This node's computed label or text value (for a text node) changed.
        const TextChanged = 1 << 2;
        /// This node's visibility changed.
        const VisibilityChanged = 1 << 3;
    }
}

bitflags! {
    /// Flags tracking an [`AccessibilityNode`]'s dirty state during an update. All flags which are
    /// set during the update should be unset by the end of the update.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(super) struct DirtyState : u16 {
        /// At least one descendant of this node has unresolved damage from the DOM tree.
        const DescendantHasDamage = 1 << 0;
        /// This node has unresolved damage from the DOM tree.
        const HasDamage = 1 << 1;
        /// This node's data changed, but it hasn't yet been added to the [`AccessibilityUpdate`].
        const Updated = 1 << 2;
    }
}
impl DirtyState {
    pub(super) fn updated(&self) -> bool {
        self.contains(DirtyState::Updated)
    }

    pub(super) fn descendant_has_damage(&self) -> bool {
        self.contains(DirtyState::DescendantHasDamage)
    }

    pub(super) fn propagate_descendant_has_damage(&mut self, child_dirty_state: DirtyState) {
        if child_dirty_state.self_or_descendant_has_damage() {
            self.insert(DirtyState::DescendantHasDamage)
        }
    }

    pub(super) fn self_or_descendant_has_damage(&self) -> bool {
        self.intersects(DirtyState::HasDamage | DirtyState::DescendantHasDamage)
    }
}

#[allow(dead_code)] // Mercury: a11y-1 item 4: see `role_from_role_attribute`.
static HTML_ELEMENT_ROLE_MAPPINGS: LazyLock<FxHashMap<LocalName, Role>> = LazyLock::new(|| {
    [
        (local_name!("article"), Role::Article),
        (local_name!("aside"), Role::Complementary),
        (local_name!("body"), Role::RootWebArea),
        (local_name!("footer"), Role::ContentInfo),
        (local_name!("h1"), Role::Heading),
        (local_name!("h2"), Role::Heading),
        (local_name!("h3"), Role::Heading),
        (local_name!("h4"), Role::Heading),
        (local_name!("h5"), Role::Heading),
        (local_name!("h6"), Role::Heading),
        (local_name!("header"), Role::Banner),
        (local_name!("hr"), Role::Splitter),
        (local_name!("main"), Role::Main),
        (local_name!("nav"), Role::Navigation),
        (local_name!("p"), Role::Paragraph),
    ]
    .into_iter()
    .collect()
});

// Mercury: a11y-1 item 4: `NAME_FROM_CONTENTS_ROLES` is removed; `accname` decides which roles take
// their name from their content (see `semantics.rs`).
