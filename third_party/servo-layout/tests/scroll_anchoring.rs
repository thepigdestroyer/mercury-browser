/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file for SCR-1 (ED21). Tests of `scroll_anchoring.rs`, which names no Servo or
// Stylo type and is therefore included by path: this test needs no engine at all.

#[path = "../scroll_anchoring.rs"]
#[allow(dead_code)]
mod scroll_anchoring;

use app_units::Au;
use euclid::{Point2D, Rect, Size2D, UnknownUnit};
use webrender_api::units::LayoutVector2D;

use scroll_anchoring::{AnchorCandidate, AnchorKey, anchored_offset, select_anchor};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect<Au, UnknownUnit> {
    Rect::new(
        Point2D::new(Au::from_f32_px(x), Au::from_f32_px(y)),
        Size2D::new(Au::from_f32_px(w), Au::from_f32_px(h)),
    )
}

#[test]
fn a_fully_visible_candidate_beats_a_partially_visible_one() {
    // scrollport 0,0 100x100; candidate A peeks in at the top (partly visible),
    // candidate B is fully inside and comes later in tree order.
    let candidates = vec![
        AnchorCandidate {
            key: AnchorKey(1),
            rect: rect(0.0, -50.0, 100.0, 60.0),
            excluded: false,
        },
        AnchorCandidate {
            key: AnchorKey(2),
            rect: rect(0.0, 20.0, 100.0, 40.0),
            excluded: false,
        },
    ];
    assert_eq!(
        select_anchor(candidates.into_iter(), rect(0.0, 0.0, 100.0, 100.0)),
        Some(AnchorKey(2))
    );
}

#[test]
fn without_a_fully_visible_candidate_the_first_partial_one_wins() {
    let candidates = vec![
        AnchorCandidate {
            key: AnchorKey(7),
            rect: rect(0.0, 80.0, 100.0, 40.0),
            excluded: false,
        },
        AnchorCandidate {
            key: AnchorKey(8),
            rect: rect(0.0, -10.0, 100.0, 20.0),
            excluded: false,
        },
    ];
    assert_eq!(
        select_anchor(candidates.into_iter(), rect(0.0, 0.0, 100.0, 100.0)),
        Some(AnchorKey(7))
    );
}

#[test]
fn an_excluded_candidate_is_skipped() {
    let candidates = vec![
        AnchorCandidate {
            key: AnchorKey(1),
            rect: rect(0.0, 10.0, 50.0, 50.0),
            excluded: true,
        },
        AnchorCandidate {
            key: AnchorKey(2),
            rect: rect(0.0, 30.0, 50.0, 50.0),
            excluded: false,
        },
    ];
    assert_eq!(
        select_anchor(candidates.into_iter(), rect(0.0, 0.0, 100.0, 100.0)),
        Some(AnchorKey(2))
    );
}

#[test]
fn nothing_visible_has_no_anchor() {
    let candidates = vec![AnchorCandidate {
        key: AnchorKey(1),
        rect: rect(0.0, 200.0, 50.0, 50.0),
        excluded: false,
    }];
    assert_eq!(
        select_anchor(candidates.into_iter(), rect(0.0, 0.0, 100.0, 100.0)),
        None
    );
}

#[test]
fn anchored_offset_moves_with_the_anchor() {
    let current = LayoutVector2D::new(40.0, 300.0);
    // Content moved down 500 px: keep the anchor in place by scrolling 500 more.
    let offset = anchored_offset(
        current,
        Point2D::new(Au(0), Au::from_f32_px(100.0)),
        Point2D::new(Au(0), Au::from_f32_px(600.0)),
    );
    assert_eq!(offset, LayoutVector2D::new(40.0, 800.0));
    // Content moved up: the offset shrinks; the scroll tree clamps the negative result.
    let offset = anchored_offset(
        current,
        Point2D::new(Au(0), Au::from_f32_px(600.0)),
        Point2D::new(Au(0), Au::from_f32_px(100.0)),
    );
    assert_eq!(offset, LayoutVector2D::new(40.0, -200.0));
}
