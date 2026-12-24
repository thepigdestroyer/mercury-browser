/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: A11Y-2 (EE11). New file: the engine side of `mercury_a11y::gate` (see MERCURY.md).
//!
//! An accessibility update that carries only layout damage (a relayout, a scroll, an animation:
//! no DOM change, no focus change, no pending action) is coalesced to at most one per 250 ms. A
//! dropped update is kept: the next update recomputes the whole tree from the root and is sent
//! even if the interval has not passed, and the caller re-arms a rendering opportunity so the
//! trailing edge arrives within a frame or two. DOM damage, a focus change, a first tree and
//! assistive-technology actions flush at once.
//!
//! Damage scoping: a relayout that touched only known layout roots puts `Layout` damage on those
//! roots, not on the document root ([`note_layout_roots`]), so the tree updates only them.

use std::fmt;
use std::time::Instant;

use layout_api::{AccessibilityDamage, LayoutNode};
use script::layout_dom::ServoLayoutNode;

use mercury_a11y::gate::{Damage, Decision, UpdateGate};

use super::AccessibilityDamageMap;
use super::accessibility_tree::{AccessibilityTree, AccessibilityUpdate};

/// The shortest interval between two layout-only updates (D-EE11-1).
const MIN_INTERVAL_MS: u64 = 250;

/// The coalescing state kept in [`AccessibilityTree`].
pub(super) struct DamageGate {
    gate: UpdateGate,
    started: Instant,
    /// A layout-only update was dropped: the next update must carry its damage (the whole tree
    /// is recomputed from the root) instead of losing it.
    pending_layout_damage: bool,
}

impl DamageGate {
    pub(super) fn new() -> Self {
        Self {
            gate: UpdateGate::new(MIN_INTERVAL_MS),
            started: Instant::now(),
            pending_layout_damage: false,
        }
    }

    /// Whether an update is waiting for its trailing send.
    pub(super) fn is_pending(&self) -> bool {
        self.pending_layout_damage
    }
}

impl fmt::Debug for DamageGate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("DamageGate").finish_non_exhaustive()
    }
}

/// Coalesce this update if it is layout-only and one was sent less than [`MIN_INTERVAL_MS`] ago.
/// Returns `true` when the update is dropped. The dropped damage is kept: the next call puts
/// `Layout` on the root (so every node's bounds are recomputed) and sends, and the caller asks for
/// another rendering opportunity in the meantime, so the trailing edge is not lost.
pub(super) fn gate<'a>(tree: &mut AccessibilityTree, update: &mut AccessibilityUpdate<'a>, root_dom_node: ServoLayoutNode<'a>) -> bool {
    let now_ms = tree.damage.started.elapsed().as_millis() as u64;

    if tree.damage.pending_layout_damage {
        // The damage of the dropped update: Layout on the root reaches every node with a DOM
        // node (damage propagates to children), so a scoped update cannot be lost either.
        if let Some(root) = tree.root_node() {
            let root = root.borrow();
            let (id, opaque) = (root.id(), root.opaque_node());
            drop(root);
            if opaque == Some(root_dom_node.opaque()) {
                // Merge with any damage the root already carries in this update.
                let damage = update.take_damage(&id) | AccessibilityDamage::Layout;
                update.insert_damage(id, damage);
                update.insert_dom_node(id, root_dom_node);
            }
        }
        if !update.is_layout_only() || tree.root_node().is_none() {
            tree.damage.pending_layout_damage = false;
            tree.damage.gate.sent(now_ms);
            return false;
        }
        return match tree.damage.gate.offer(now_ms, Some(Damage::LayoutOnly)) {
            Decision::Send => {
                tree.damage.pending_layout_damage = false;
                tree.damage.gate.sent(now_ms);
                false
            },
            // Not due yet: keep it; the caller re-arms a rendering opportunity.
            Decision::WaitMs(_) | Decision::Nothing => true,
        };
    }

    if !update.is_layout_only() || tree.root_node().is_none() {
        tree.damage.gate.sent(now_ms);
        return false;
    }
    match tree.damage.gate.offer(now_ms, Some(Damage::LayoutOnly)) {
        Decision::Send => {
            tree.damage.gate.sent(now_ms);
            false
        },
        Decision::WaitMs(_) | Decision::Nothing => {
            tree.damage.pending_layout_damage = true;
            true
        },
    }
}

/// Put `Layout` damage on each layout root that was laid out on its own, instead of on the
/// document root: the accessibility tree then updates only those subtrees.
pub(crate) fn note_layout_roots<'dom>(
    layout_roots: impl Iterator<Item = ServoLayoutNode<'dom>>,
    accessibility_damage: Option<&mut AccessibilityDamageMap<'dom>>,
) {
    let Some(map) = accessibility_damage else {
        return;
    };
    for node in layout_roots {
        map.entry(node.opaque())
            .or_insert((node, AccessibilityDamage::empty()))
            .1
            .insert(AccessibilityDamage::Layout);
    }
}
