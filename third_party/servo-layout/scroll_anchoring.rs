/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file for SCR-1 (ED21 scroll anchoring). The selection and the offset math follow
// CSS Scroll Anchoring 1 §2.1 (<https://drafts.csswg.org/css-scroll-anchoring-1/>) and Gecko's
// ScrollAnchorContainer::FindAnchor (layout/generic/ScrollAnchorContainer.cpp, MPL-2.0) as a
// design; no Gecko code is copied. The fragment-tree adapter is SCR-1 T6.

// Mercury: staged in SCR-1 T2; the layout hooks that use the rest land in T6.
#![allow(dead_code)]

use app_units::Au;
use euclid::{Point2D, Rect, UnknownUnit};
use webrender_api::units::LayoutVector2D;

/// The identity of an anchor candidate: `Tag::to_display_list_fragment_id()`, stable across a
/// reflow and across a rebuilt fragment tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AnchorKey(pub(crate) u64);

pub(crate) type AnchorRect = Rect<Au, UnknownUnit>;
pub(crate) type AnchorPoint = Point2D<Au, UnknownUnit>;

/// One element that can anchor a scroller, with its border-box rectangle in the scroller's
/// scrollport coordinates.
pub(crate) struct AnchorCandidate {
    pub(crate) key: AnchorKey,
    pub(crate) rect: AnchorRect,
    pub(crate) excluded: bool,
}

/// CSS Scroll Anchoring 1 §2.1 (Gecko's `ScrollAnchorContainer::FindAnchor`): the first candidate
/// in tree order that is fully visible in the scrollport and not excluded; otherwise the first
/// partially visible one. `None` when nothing intersects the scrollport.
pub(crate) fn select_anchor(
    candidates: impl Iterator<Item = AnchorCandidate>,
    scrollport: AnchorRect,
) -> Option<AnchorKey> {
    let mut first_partially_visible = None;
    for candidate in candidates {
        if candidate.excluded {
            continue;
        }
        if candidate.rect.intersection(&scrollport).is_none() {
            continue;
        }
        if scrollport.contains_rect(&candidate.rect) {
            return Some(candidate.key);
        }
        if first_partially_visible.is_none() {
            first_partially_visible = Some(candidate.key);
        }
    }
    first_partially_visible
}

/// O' = O + (P' - P), per axis: keep the anchor where it was on screen by moving the offset by
/// its displacement. The scroll tree clamps the result to the scroll range.
pub(crate) fn anchored_offset(
    current: LayoutVector2D,
    old_anchor_position: AnchorPoint,
    new_anchor_position: AnchorPoint,
) -> LayoutVector2D {
    let displacement = new_anchor_position - old_anchor_position;
    LayoutVector2D::new(
        current.x + displacement.x.to_f32_px(),
        current.y + displacement.y.to_f32_px(),
    )
}
