/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: A11Y-2 (EE10). New file: the engine side of `mercury_a11y::geometry` (see MERCURY.md).
//!
//! * `display: contents` has no box: its bounds are the union of its children's, computed after the
//!   children were updated ([`contents_bounds`], called at the end of `update_subtree`).
//! * A box's bounds are the axis-aligned box of its transformed border box, in document space: the
//!   reference-frame transforms of the stacking context tree are applied, the scroll offsets are
//!   not (a scroll container translates its children, the a11y-1 convention).
//! * A scroll translates a child only when the child's spatial chain contains the scrolled node's
//!   scroll node ([`scroll_applies_to_child`]): a `position: fixed` child does not move with it.

use std::ffi::c_void;

use accesskit::Rect;
use layout_api::{BoxAreaType, TrustedNodeAddress};
use paint_api::display_list::{ScrollTree, SpatialTreeNodeInfo};
use script::layout_dom::ServoLayoutNode;
use servo_base::id::ScrollTreeNodeId;
use servo_geometry::FastLayoutTransform;
use style::dom::OpaqueNode;
use webrender_api::units::LayoutVector2D;

use crate::accessibility::AccessibilityContext;
use crate::dom::NodeExt;
use crate::query::{BoxAreaInclusion, process_box_area_request, transform_au_rectangle};

use super::accessibility_node::AccessibilityNode;
/// The transform from `node`'s reference frame to the document root: every `ReferenceFrame` on
/// the way up, conjugated by its query origin as `ScrollTree::cumulative_node_transform_inner`
/// does, plus every `Sticky` offset, and none of the scroll offsets.
pub(super) fn reference_frame_transform(
    scroll_tree: &ScrollTree,
    node: ScrollTreeNodeId,
) -> FastLayoutTransform {
    let mut transform = FastLayoutTransform::identity();
    let mut current = Some(node);
    while let Some(id) = current {
        let scroll_node = scroll_tree.get_node(id);
        match &scroll_node.info {
            SpatialTreeNodeInfo::ReferenceFrame(info) => {
                // T(origin) · M · T(-origin): the box's coordinate space is the frame's, so a
                // rotated box at (100, 100) is placed around its own origin, not the document's.
                let offset = info.frame_origin_for_query.to_vector();
                let frame = FastLayoutTransform::with_vector(-offset)
                    .then(&info.transform)
                    .then(&FastLayoutTransform::with_vector(offset));
                transform = transform.then(&frame);
            },
            SpatialTreeNodeInfo::Sticky(_) => {
                // The sticky node's own offset: cumulative offsets are a sum, so the parent's
                // cumulative offset subtracted from this node's is this node's own.
                let own = scroll_tree.cumulative_sticky_offsets(id) -
                    scroll_node
                        .parent
                        .map(|parent| scroll_tree.cumulative_sticky_offsets(parent))
                        .unwrap_or_else(LayoutVector2D::zero);
                transform = transform.then(&FastLayoutTransform::with_vector(own));
            },
            SpatialTreeNodeInfo::Scroll(_) => {},
        }
        current = scroll_node.parent;
    }
    transform
}

/// The spatial nodes from `node` to the root of the scroll tree, as the kinds
/// `mercury_a11y::geometry::scroll_applies` reads. A scroll node is named by its index.
fn spatial_chain(scroll_tree: &ScrollTree, node: ScrollTreeNodeId) -> Vec<mercury_a11y::geometry::SpatialKind> {
    use mercury_a11y::geometry::SpatialKind;
    let mut chain = Vec::new();
    let mut current = Some(node);
    while let Some(id) = current {
        let scroll_node = scroll_tree.get_node(id);
        chain.push(match &scroll_node.info {
            SpatialTreeNodeInfo::Scroll(_) => SpatialKind::Scroll(id.index as u64),
            SpatialTreeNodeInfo::ReferenceFrame(_) => SpatialKind::ReferenceFrame,
            SpatialTreeNodeInfo::Sticky(_) => SpatialKind::Sticky,
        });
        current = scroll_node.parent;
    }
    chain
}

/// The layout node of an opaque node. The opaque node is the address of a DOM node that the
/// current layout update keeps alive.
#[expect(unsafe_code)]
fn layout_node(opaque: OpaqueNode) -> ServoLayoutNode<'static> {
    let address = TrustedNodeAddress(opaque.0 as *const c_void);
    // SAFETY: see above; the caller only uses it during the update.
    unsafe { ServoLayoutNode::new(&address) }
}

/// The first spatial node of a DOM node's fragments, if it has a box.
fn spatial_node(node: ServoLayoutNode<'_>) -> Option<ScrollTreeNodeId> {
    node.with_fragments(|fragments| {
        fragments
            .first()?
            .retrieve_box_fragment()?
            .spatial_tree_node()
    })?
}

/// Whether scrolling the scroll node with index `scrolled` moves the node `child`: its spatial
/// chain contains that scroll node. `None` for a node with no box (text, an out-of-flow
/// placeholder): the caller treats it as moving with its parent.
pub(super) fn scroll_applies_to_child(
    scroll_tree: &ScrollTree,
    child: OpaqueNode,
    scrolled: u64,
) -> Option<bool> {
    let spatial = spatial_node(layout_node(child))?;
    Some(mercury_a11y::geometry::scroll_applies(
        &spatial_chain(scroll_tree, spatial),
        scrolled,
    ))
}

/// The transform that applies to a DOM node's fragments: the reference-frame transform of the
/// nearest node (itself or an ancestor) with a box. Text nodes have no box of their own.
pub(super) fn reference_frame_transform_for_dom_node(
    dom_node: &ServoLayoutNode<'_>,
    context: &AccessibilityContext<'_>,
) -> FastLayoutTransform {
    let mut current = Some(*dom_node);
    while let Some(node) = current {
        if let Some(spatial) = spatial_node(node) {
            return reference_frame_transform(
                &context.stacking_context_tree.paint_info.scroll_tree,
                spatial,
            );
        }
        current = super::dom_adapter::flat_tree_parent(node);
    }
    FastLayoutTransform::identity()
}

/// An AccessKit rectangle through a layout transform; unchanged when the result is not finite.
pub(super) fn transform_bounds(rect: Rect, transform: FastLayoutTransform) -> Rect {
    let to_layout = |rect: &Rect| {
        euclid::Rect::new(
            euclid::Point2D::new(rect.x0 as f32, rect.y0 as f32),
            euclid::Size2D::new((rect.x1 - rect.x0) as f32, (rect.y1 - rect.y0) as f32),
        )
    };
    let Some(transformed) = crate::query::transform_f32_rectangle(to_layout(&rect), transform)
    else {
        return rect;
    };
    Rect::new(
        transformed.min_x() as f64,
        transformed.min_y() as f64,
        transformed.max_x() as f64,
        transformed.max_y() as f64,
    )
}

/// The bounds of a box from its fragments: the union of the border-box rectangles, transformed
/// by the reference-frame transforms (no scroll), as an axis-aligned box in CSS pixels. `None`
/// when the node has no box (text, `display: contents`) or no finite rectangle.
pub(super) fn bounds_for(
    _node: &mut AccessibilityNode,
    dom_node: &ServoLayoutNode<'_>,
    context: &AccessibilityContext<'_>,
) -> Option<Rect> {
    let spatial = spatial_node(*dom_node)?;
    let rect = process_box_area_request(
        context.layout_thread,
        context.stacking_context_tree,
        *dom_node,
        BoxAreaType::Border,
        BoxAreaInclusion::Inlines,
    )?;
    let transform = reference_frame_transform(
        &context.stacking_context_tree.paint_info.scroll_tree,
        spatial,
    );
    let transformed = transform_au_rectangle(rect, transform)?;
    Some(Rect::new(
        transformed.min_x().to_f64_px(),
        transformed.min_y().to_f64_px(),
        transformed.max_x().to_f64_px(),
        transformed.max_y().to_f64_px(),
    ))
}

/// A `display: contents` node has no box: its bounds are the union of its children's. Called
/// after the children of this update were updated, so nested contents nodes are final already.
pub(super) fn contents_bounds(node: &mut AccessibilityNode) {
    let children: Vec<Rect> = node
        .children()
        .filter_map(|child| child.borrow().bounds())
        .collect();
    match mercury_a11y::geometry::union_rects(children) {
        Some(bounds) => node.set_bounds(bounds),
        None => node.clear_bounds(),
    }
}
