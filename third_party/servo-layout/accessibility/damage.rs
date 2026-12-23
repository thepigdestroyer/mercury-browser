/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: A11Y-2 (EE11). New file: the engine side of `mercury_a11y::gate` (see MERCURY.md).
//!
//! An accessibility update that carries only layout damage (a relayout, a scroll, an animation:
//! no DOM change, no focus change, no pending action) is coalesced to at most one per 250 ms. It is
//! safe to drop one: it has no structural change, and the next reflow recomputes the same bounds
//! from the same layout damage. DOM damage, a focus change, a first tree and assistive-technology
//! actions flush at once. There is no timer in layout for the trailing edge: the next reflow
//! after the interval is the one that sends, so the last frame of an animation may stay unsent
//! until the next reflow of any kind.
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
}

impl DamageGate {
    pub(super) fn new() -> Self {
        Self {
            gate: UpdateGate::new(MIN_INTERVAL_MS),
            started: Instant::now(),
        }
    }
}

impl fmt::Debug for DamageGate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("DamageGate").finish_non_exhaustive()
    }
}

/// Coalesce this update if it is layout-only and one was sent less than [`MIN_INTERVAL_MS`] ago.
/// Returns `true` when the update is dropped: it is safe, because a layout-only update has no
/// structural change and the next reflow recomputes the same bounds.
pub(super) fn gate(tree: &mut AccessibilityTree, update: &AccessibilityUpdate<'_>) -> bool {
    let now_ms = tree.damage.started.elapsed().as_millis() as u64;
    if !update.is_layout_only() || tree.root_node().is_none() {
        tree.damage.gate.sent(now_ms);
        return false;
    }
    match tree.damage.gate.offer(now_ms, Some(Damage::LayoutOnly)) {
        Decision::Send => {
            tree.damage.gate.sent(now_ms);
            false
        },
        Decision::WaitMs(_) | Decision::Nothing => true,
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
