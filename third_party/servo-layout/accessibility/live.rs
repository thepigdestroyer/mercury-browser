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
use std::time::Instant;

use a11y_dom::{Node as _, NodeKind};
use accesskit::{Live, NodeId, Role};
use layout_api::{Announcement, LayoutNode};
use mercury_a11y::features::FEATURES;
use mercury_a11y::live::{Announcer, LiveState, Politeness, platform_role};
use rustc_hash::{FxHashMap, FxHashSet};

use super::accessibility_tree::{
    AccessibilityTree, AccessibilityUpdate, TreeChange,
};
use super::dom_adapter::{AccDocument, AccNode, document_root};

/// The most live-region announcements per second (`mercury_a11y::live::Announcer` budget).
const MAX_SPEECH_PER_SECOND: u32 = 20;

/// The live-region state kept across accessibility updates.
pub(super) struct LiveRegions {
    /// The node ids known to be live regions (their text is in the announcer).
    regions: FxHashSet<NodeId>,
    /// What each region said last, and the rate budget.
    announcer: Announcer,
    /// The text each region last announced in its `value`/`label`, so the next update can clear it
    /// instead of letting it be read back as the region's text.
    announced: FxHashMap<NodeId, String>,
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
            announced: FxHashMap::default(),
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

/// The live state of a node, read from the DOM exactly as `mercury_a11y::live` reads it.
fn live_state_of(update: &AccessibilityUpdate<'_>, id: NodeId) -> Option<LiveState> {
    let dom_node = update.dom_node(&id)?;
    if dom_node.as_element().is_none() {
        return None;
    }
    let acc = AccNode::new(dom_node);
    let root = document_root(acc);
    let doc = AccDocument::new(root);
    mercury_a11y::live::live_state(&doc, acc)
}

/// The text of a DOM subtree in document order: the source text a live region's announcement is
/// a change of. The region's own AccessKit `value`/`label` is deliberately not part of it (it
/// holds the last announcement), so an in-place text-node update is always seen as a change.
fn subtree_text(node: AccNode<'_>) -> String {
    let mut text = String::new();
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if node.kind() == NodeKind::Text {
            text.push_str(node.text());
            continue;
        }
        let children: Vec<AccNode<'_>> = node.children().collect();
        stack.extend(children.into_iter().rev());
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
    // The region's current text comes from the DOM, never from the node's own value/label: those
    // hold the previous announcement (cleared below when there is nothing new to say).
    let text = update.dom_node(&id)
        .map(|dom_node| subtree_text(AccNode::new(dom_node)))
        .unwrap_or_default();
    let live = match state.politeness {
        Politeness::Off => Live::Off,
        Politeness::Polite => Live::Polite,
        Politeness::Assertive => Live::Assertive,
    };
    let spoken = tree
        .live
        .announcer
        .observe(now_ms, id.0, state, &text, initial);
    let announcement = spoken.map(|spoken| spoken.text);
    let previous = tree.live.announced.get(&id).cloned();
    {
        let mut node = node_ref.borrow_mut();
        // Brief §6: a generic container with `aria-live` is given a platform role, or the
        // consumer filter would drop it and it could never be announced.
        let role = platform_role(node.role(), state.politeness);
        node.set_role(role);
        node.set_live(
            live,
            state.atomic,
            announcement.as_deref(),
            previous.as_deref(),
        );
        if node.dirty_state().updated() {
            update.add(&mut *node);
        }
    }
    match announcement {
        Some(text) => {
            tree.live.announced.insert(id, text);
        },
        None => {
            tree.live.announced.remove(&id);
        },
    }
}

/// Add the transient nodes of this update's `ariaNotify()` announcements and remove the ones of the
/// previous update.
fn announce(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    announcements: Vec<Announcement>,
) {
    if announcements.is_empty() && tree.live.announcement_nodes.is_empty() {
        return;
    }
    let Some(document) = tree.root_node() else {
        return;
    };
    // The platform traverses the body (RootWebArea), not its HTML siblings.
    let root_ref = document.borrow().children()
        .find(|child| child.borrow().role() == Role::RootWebArea)
        .cloned().unwrap_or_else(|| document.clone());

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
        let (id, node_ref) = tree.create_synthetic_node(update);
        {
            let mut node = node_ref.borrow_mut();
            let (role, live) = if announcement.high {
                (Role::Alert, Live::Assertive)
            } else {
                (Role::Status, Live::Polite)
            };
            node.set_role(role);
            node.set_live(live, false, Some(&announcement.text), None);
        }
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

    let changed: Vec<NodeId> = update.changed_nodes().collect();
    let mut touched: FxHashSet<NodeId> = FxHashSet::default();
    let mut discovered: Vec<(NodeId, LiveState)> = Vec::new();
    for id in changed {
        let Some(node_ref) = tree.node_for_id(id) else {
            continue;
        };
        if tree.live.regions.contains(&id) {
            touched.insert(id);
        } else if let Some(state) = live_state_of(update, id) {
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
            // A scroll-only update may have no DOM damage for this region.
            if update.dom_node(&id).is_none() {
                continue;
            }
            match live_state_of(update, id) {
                Some(state) => speak(tree, update, id, &state, false, now_ms),
                None => {
                    tree.live.regions.remove(&id);
                    tree.live.announcer.forget(id.0);
                    tree.live.announced.remove(&id);
                },
            }
        }
    }

    // A removed subtree drops every node under its top id without a `TreeChange` of its own, so
    // walk it here, while it is still in the tree (the drop happens in `finalize`): a live region
    // inside it must not stay in the bookkeeping (the maps would grow for the life of the page,
    // and hold page text). This runs after the speech pass so a removed node that was also
    // changed cannot be re-discovered.
    for id in update.removed_nodes().collect::<Vec<_>>() {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            if let Some(node) = tree.node_for_id(id) {
                stack.extend(node.borrow().child_ids().iter().copied());
            }
            tree.live.regions.remove(&id);
            tree.live.announcer.forget(id.0);
            tree.live.announced.remove(&id);
        }
    }

    if FEATURES.aria_notify {
        announce(tree, update, announcements);
    }
}
