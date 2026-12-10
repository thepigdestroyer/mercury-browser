/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: A11Y-2 EE8. Live regions and `ariaNotify()` announcements. The engine side of
//! `mercury_a11y::live`.
//!
//! * A live region (a node whose `LiveState` the semantics computed) always gets the AccessKit
//!   `live` property. Its `value` (and, for Linux, `label`) is the spoken text, and only when the
//!   text changed after the node was first seen: a page that loads with `role=alert` says nothing,
//!   a change later does (F3). The `Announcer` holds each region's last text and the per-second
//!   budget.
//! * An `ariaNotify()` announcement becomes one transient child of the root with a fresh id
//!   (`Role::Alert` for high priority, `Role::Status` otherwise), removed in the next update: each
//!   is a node-added event, so the same text twice is spoken twice (D-EE8-2).

use std::collections::VecDeque;

use accesskit::{Live, NodeId, Role};
use layout_api::Announcement;

use super::accessibility_node::{AccessibilityNode, DirtyState, LocalAccessibilityDamage};
use super::accessibility_tree::{AccessibilityTree, AccessibilityUpdate};

/// The most announcements spoken in one second per document (the `Announcer`'s budget): a log that
/// scrolls cannot flood the screen reader.
pub(super) const MAX_PER_SECOND: u32 = 20;

/// The live regions and the `ariaNotify` announcements of this update.
pub(super) fn finish(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    announcements: Vec<Announcement>,
) {
    if mercury_a11y::features::FEATURES.live_regions {
        announce_live_regions(tree, update);
    }
    if mercury_a11y::features::FEATURES.aria_notify {
        announce_notifications(tree, update, announcements);
    }
}

/// Set `live` on every changed live region, and speak its text when it changed.
fn announce_live_regions(tree: &mut AccessibilityTree, update: &mut AccessibilityUpdate<'_>) {
    let changed: Vec<NodeId> = update.changed_nodes().iter().copied().collect();
    let now_ms = tree.live_now_ms();
    for id in changed {
        let Some(node) = tree.node_for_id(id) else {
            continue;
        };
        // Read what the pass needs, then drop the borrow before changing anything.
        let (state, text) = {
            let node = node.borrow();
            let Some(state) = node.live_state() else {
                continue;
            };
            (state, region_text(&node))
        };
        // First sight is silent (D-EE8-1): a page that loads with an alert says nothing.
        let initial = update.is_full_rebuild();
        let spoken = tree.announcer().observe(now_ms, id.0, &state, &text, initial);
        let mut node = node.borrow_mut();
        let mut damage = LocalAccessibilityDamage::empty();
        // The `live` property is always there, so both adapters know the node is live.
        damage.insert(node.set_live(match state.politeness {
            mercury_a11y::live::Politeness::Off => Live::Off,
            mercury_a11y::live::Politeness::Polite => Live::Polite,
            mercury_a11y::live::Politeness::Assertive => Live::Assertive,
        }));
        // A generic container with `aria-live` needs a role the platform adapter keeps.
        if node.role() == Role::GenericContainer {
            let role = match state.politeness {
                mercury_a11y::live::Politeness::Assertive => Some(Role::Alert),
                mercury_a11y::live::Politeness::Polite => Some(Role::Status),
                mercury_a11y::live::Politeness::Off => None,
            };
            if let Some(role) = role {
                damage.insert(node.set_role(role));
            }
        }
        if let Some(spoken) = spoken {
            damage.insert(node.announce(&spoken.text));
        }
        if !damage.is_empty() {
            update.add(&mut node);
        }
    }
}

/// The text of a live region: every visible text run under it, in order.
fn region_text(node: &AccessibilityNode) -> String {
    let mut text = String::new();
    let mut queue: VecDeque<_> = node.children().cloned().collect();
    while let Some(child) = queue.pop_front() {
        let child = child.borrow();
        if child.is_hidden() {
            continue;
        }
        if child.role() == Role::TextRun
            && let Some(value) = child.accesskit_node().value()
        {
            text.push_str(value);
        }
        queue.extend(child.children().cloned());
    }
    text
}

/// Add one transient live node per announcement at the end of the root's children, after removing
/// the ones of the previous update.
fn announce_notifications(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    announcements: Vec<Announcement>,
) {
    let old = tree.take_announcement_nodes();
    if !old.is_empty() {
        let old_ids: rustc_hash::FxHashSet<NodeId> = old.iter().copied().collect();
        if let Some(root) = tree.root_node() {
            let mut root = root.borrow_mut();
            root.remove_children_by_id(&old_ids);
            update.add(&mut root);
        }
        for id in old {
            tree.remove_synthetic_node(id);
        }
    }
    if announcements.is_empty() {
        return;
    }
    let Some(root) = tree.root_node() else {
        return;
    };
    let parent = root.downgrade();
    let mut ids = Vec::with_capacity(announcements.len());
    let mut nodes = Vec::with_capacity(announcements.len());
    for announcement in announcements {
        let (id, node) = tree.create_synthetic_node(update);
        {
            let mut node = node.borrow_mut();
            node.replace_accesskit_node(announcement_node(announcement.high, &announcement.text));
            node.add_dirty_state(DirtyState::Updated);
            update.add(&mut node);
        }
        ids.push(id);
        nodes.push(node);
    }
    let mut root = root.borrow_mut();
    root.append_synthetic_children(nodes, parent);
    update.add(&mut root);
    tree.set_announcement_nodes(ids);
}

/// The node of one announcement: live, with the text as value and (for Linux, F3) as label.
fn announcement_node(high: bool, text: &str) -> accesskit::Node {
    let role = if high { Role::Alert } else { Role::Status };
    let mut node = accesskit::Node::new(role);
    node.set_live(if high { Live::Assertive } else { Live::Polite });
    node.set_value(text);
    node.set_label(text);
    node
}
