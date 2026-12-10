/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: A11Y-2 (EE8). New file: the engine side of `mercury_a11y::live` (see MERCURY.md).
//!
//! A node that is a live region (by role or `aria-live`) gets AccessKit's `live` and `live_atomic`
//! properties, and its text is fed to [`Announcer`]: the first sight of a region (a full tree
//! rebuild, i.e. page load) only remembers its text, a later change is spoken (the whole text of an
//! atomic region, the added text otherwise) at most twenty times a second, and a `aria-busy` region
//! waits until it clears. The spoken text goes into the node's `value` (what macOS and Windows read)
//! and `label` (AT-SPI). Text is never logged: only the nodes and counts.
//!
//! `ariaNotify()` announcements are transient children of the root: one `Alert` (priority high) or
//! `Status` node per announcement, with `live`, `value` and `label`, removed by the next update. A
//! fresh node id each time makes the same text twice two announcements.

use std::fmt;
use std::ffi::c_void;
use std::time::Instant;

use accesskit::{Live, NodeId, Role};
use layout_api::{Announcement, LayoutNode, TrustedNodeAddress};
use mercury_a11y::features::FEATURES;
use mercury_a11y::live::{Announcer, LiveState, Politeness};
use rustc_hash::FxHashSet;
use script::layout_dom::ServoLayoutNode;

use super::accessibility_node::AccessibilityNode;
use super::accessibility_tree::{
    AccessibilityTree, AccessibilityUpdate, TreeChange, allocate_node_id,
};
use super::dom_adapter::{AccDocument, AccNode, document_root};
use crate::ArcRefCell;

/// The most live-region announcements per second (`mercury_a11y::live::Announcer` budget).
const MAX_SPEECH_PER_SECOND: u32 = 20;

/// The live-region state kept across accessibility updates.
pub(super) struct LiveRegions {
    /// The node ids known to be live regions (their text is in the announcer).
    regions: FxHashSet<NodeId>,
    /// What each region said last, and the rate budget.
    announcer: Announcer,
    /// When the tree was created; the announcer's clock counts milliseconds from here.
    started: Instant,
    /// The transient announcement nodes of the last update, to remove next time.
    announcement_nodes: Vec<NodeId>,
}

impl LiveRegions {
    pub(super) fn new() -> Self {
        Self {
            regions: FxHashSet::default(),
            announcer: Announcer::new(MAX_SPEECH_PER_SECOND),
            started: Instant::now(),
            announcement_nodes: Vec::new(),
        }
    }
}

impl fmt::Debug for LiveRegions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never the regions' text: only counts.
        formatter
            .debug_struct("LiveRegions")
            .field("regions", &self.regions.len())
            .field("announcement_nodes", &self.announcement_nodes.len())
            .finish()
    }
}

/// The layout node of an accessibility node id, while the update runs. The id was handed out for
/// this DOM node in this update, so the pointer is valid for `'update`.
#[expect(unsafe_code)]
fn dom_node_for<'update>(
    tree: &AccessibilityTree,
    id: NodeId,
) -> Option<ServoLayoutNode<'update>> {
    let opaque = tree.opaque_for_id(id)?;
    let address = TrustedNodeAddress(opaque.0 as *const c_void);
    // SAFETY: the opaque node is the address of a DOM node that the layout update keeps alive.
    Some(unsafe { ServoLayoutNode::new(&address) })
}

/// The live state of a node, read from the DOM exactly as `mercury_a11y::live` reads it.
fn live_state_of(tree: &AccessibilityTree, id: NodeId) -> Option<LiveState> {
    let dom_node = dom_node_for(tree, id)?;
    if dom_node.as_element().is_none() {
        return None;
    }
    let acc = AccNode::new(dom_node);
    let root = document_root(acc);
    let doc = AccDocument::new(root);
    mercury_a11y::live::live_state(&doc, acc)
}

/// The text of a node's subtree as the accessibility tree holds it: the node's own value or label,
/// else the children's text in order.
fn text_of(node: &AccessibilityNode) -> String {
    let accesskit_node = node.accesskit_node();
    if let Some(value) = accesskit_node.value() {
        return value.to_owned();
    }
    if let Some(label) = accesskit_node.label() {
        return label.to_owned();
    }
    let mut text = String::new();
    for child in node.children() {
        text.push_str(&text_of(&child.borrow()));
    }
    text
}

/// Compute a live region's text, decide whether it is spoken and put `live` (always) and the spoken
/// text (when there is one) on the node.
fn speak(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    id: NodeId,
    state: &LiveState,
    initial: bool,
    now_ms: u64,
) {
    let Some(node_ref) = tree.node_for_id(id) else {
        return;
    };
    let text = text_of(&node_ref.borrow());
    let live = match state.politeness {
        Politeness::Off => Live::Off,
        Politeness::Polite => Live::Polite,
        Politeness::Assertive => Live::Assertive,
    };
    let spoken = tree
        .live
        .announcer
        .observe(now_ms, id.0, state, &text, initial);
    let announcement = spoken.as_ref().map(|spoken| spoken.text.as_str());
    let mut node = node_ref.borrow_mut();
    node.set_live(live, state.atomic, announcement);
    if node.dirty_state().updated() {
        update.add(&mut *node);
    }
}

/// Add the transient nodes of this update's `ariaNotify()` announcements and remove the ones of the
/// previous update.
fn announce(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    announcements: Vec<Announcement>,
) {
    let Some(root_ref) = tree.root_node() else {
        return;
    };

    let previous = std::mem::take(&mut tree.live.announcement_nodes);
    let mut removed_any = false;
    {
        let mut root = root_ref.borrow_mut();
        for id in previous {
            // The child walk may already have removed it (it is not a DOM child of the root).
            if root.remove_child(id) {
                update.set_tree_state_change(id, TreeChange::Removed);
                removed_any = true;
            }
        }
        if removed_any {
            update.add(&mut *root);
        }
    }

    if announcements.is_empty() {
        return;
    }
    let weak_root = root_ref.downgrade();
    for announcement in announcements {
        let id = allocate_node_id();
        let node_ref = ArcRefCell::new(AccessibilityNode::new(id));
        {
            let mut node = node_ref.borrow_mut();
            let (role, live) = if announcement.high {
                (Role::Alert, Live::Assertive)
            } else {
                (Role::Status, Live::Polite)
            };
            node.set_role(role);
            node.set_live(live, false, Some(&announcement.text));
        }
        tree.insert_node(node_ref.clone());
        tree.live.announcement_nodes.push(id);
        root_ref.borrow_mut().push_child(&node_ref, weak_root.clone());
        let mut announcement_node = node_ref.borrow_mut();
        update.add(&mut *announcement_node);
        let mut root = root_ref.borrow_mut();
        update.add(&mut *root);
    }
}

/// The live-region pass at the end of an accessibility update.
pub(super) fn finish(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    announcements: Vec<Announcement>,
) {
    let now_ms = tree.live.started.elapsed().as_millis() as u64;

    for id in update.removed_nodes().collect::<Vec<_>>() {
        if tree.live.regions.remove(&id) {
            tree.live.announcer.forget(id.0);
        }
    }

    let changed: Vec<NodeId> = update.changed_nodes().collect();
    let mut touched: FxHashSet<NodeId> = FxHashSet::default();
    let mut discovered: Vec<(NodeId, LiveState)> = Vec::new();
    for id in changed {
        let Some(node_ref) = tree.node_for_id(id) else {
            continue;
        };
        if tree.live.regions.contains(&id) {
            touched.insert(id);
        } else if let Some(state) = live_state_of(tree, id) {
            discovered.push((id, state));
        }
        let ancestors: Vec<NodeId> = node_ref
            .borrow()
            .ancestors()
            .map(|ancestor| ancestor.borrow().id())
            .collect();
        touched.extend(
            ancestors
                .into_iter()
                .filter(|ancestor| tree.live.regions.contains(ancestor)),
        );
    }

    if FEATURES.live_regions {
        let initial = update.is_full_rebuild();
        for (id, state) in discovered {
            tree.live.regions.insert(id);
            // A full rebuild is the page loading: nothing is spoken. A region that appears
            // later announces its text once.
            speak(tree, update, id, &state, initial, now_ms);
            touched.remove(&id);
        }
        for id in touched {
            match live_state_of(tree, id) {
                Some(state) => speak(tree, update, id, &state, false, now_ms),
                None => {
                    tree.live.regions.remove(&id);
                    tree.live.announcer.forget(id.0);
                },
            }
        }
    }

    if FEATURES.aria_notify {
        announce(tree, update, announcements);
    }
}
