/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file for SCR-1 (ED20 smooth scrolling): the easing, the state and the
// interpolation of one smooth scroll. The cubic-bezier physics follows Gecko's
// ScrollAnimationBezierPhysics (gfx/layers/apz/util/ScrollAnimationBezierPhysics.cpp,
// MPL-2.0) as a design; no Gecko code is copied. The animation itself is driven by
// `AnimationFrameCallback::SmoothScrollTick` (SCR-1 T4).

// Mercury: staged in SCR-1 T1; the driver that uses the rest lands in T4.
#![allow(dead_code)]

use webrender_api::ExternalScrollId;
use webrender_api::units::LayoutVector2D;

use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::Dom;
use crate::dom::eventtarget::EventTarget;
use crate::dom::types::{Document, Element};

/// The duration of a smooth scroll, in milliseconds (Gecko's default for a programmatic scroll).
pub(crate) const SMOOTH_SCROLL_DURATION_MS: f64 = 300.0;

/// What a smooth scroll moves: the viewport of a document, or one element's scrolling box.
#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
pub(crate) enum SmoothScrollTarget {
    Window(Dom<Document>),
    Element(Dom<Element>),
}

impl SmoothScrollTarget {
    /// The target that receives the `scroll` and `scrollend` events.
    pub(crate) fn event_target(&self) -> &EventTarget {
        match self {
            SmoothScrollTarget::Window(document) => document.upcast::<EventTarget>(),
            SmoothScrollTarget::Element(element) => element.upcast::<EventTarget>(),
        }
    }

    /// Whether the document or element is still in a live document; a tick drops the animation
    /// of a target that is not.
    pub(crate) fn is_connected(&self) -> bool {
        match self {
            SmoothScrollTarget::Window(document) => document.is_fully_active(),
            SmoothScrollTarget::Element(element) => element.is_connected(),
        }
    }
}

/// One smooth scroll in progress, kept in `Document::smooth_scrolls`, keyed by scroll id.
#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
pub(crate) struct SmoothScroll {
    #[no_trace]
    pub(crate) scroll_id: ExternalScrollId,
    pub(crate) target: SmoothScrollTarget,
    #[no_trace]
    pub(crate) from: LayoutVector2D,
    #[no_trace]
    pub(crate) to: LayoutVector2D,
    pub(crate) start_time: f64,
}

impl SmoothScroll {
    pub(crate) fn new(
        scroll_id: ExternalScrollId,
        target: SmoothScrollTarget,
        from: LayoutVector2D,
        to: LayoutVector2D,
        start_time: f64,
    ) -> Self {
        SmoothScroll {
            scroll_id,
            target,
            from,
            to,
            start_time,
        }
    }

    /// The position for `now`, or `None` once the animation is over.
    pub(crate) fn position_at(&self, now: f64) -> Option<LayoutVector2D> {
        position_at(self.from, self.to, self.start_time, now)
    }
}

/// One coordinate of a cubic bezier curve with control points 0, `p1`, `p2`, 1.
fn bezier_sample(t: f64, p1: f64, p2: f64) -> f64 {
    let one_minus_t = 1.0 - t;
    3.0 * one_minus_t * one_minus_t * t * p1 + 3.0 * one_minus_t * t * t * p2 + t * t * t
}

/// The derivative of `bezier_sample` with respect to `t`.
fn bezier_sample_derivative(t: f64, p1: f64, p2: f64) -> f64 {
    let one_minus_t = 1.0 - t;
    3.0 * one_minus_t * one_minus_t * p1
        + 6.0 * one_minus_t * t * (p2 - p1)
        + 3.0 * t * t * (1.0 - p2)
}

/// Cubic-bezier(0.25, 0.1, 0.25, 1.0), solved for y at x = `progress` (Gecko's
/// `ScrollAnimationBezierPhysics` curve). `progress` is clamped to `[0, 1]`.
pub(crate) fn bezier_ease(progress: f64) -> f64 {
    if progress <= 0.0 {
        return 0.0;
    }
    if progress >= 1.0 {
        return 1.0;
    }
    // The x control points are 0.25 and 0.25; find the curve parameter t with x(t) = progress
    // by Newton iteration, then evaluate y at that t.
    let (x1, x2) = (0.25, 0.25);
    let (y1, y2) = (0.1, 1.0);
    let mut t = progress;
    for _ in 0..8 {
        let x = bezier_sample(t, x1, x2) - progress;
        let derivative = bezier_sample_derivative(t, x1, x2);
        if derivative.abs() < 1e-6 {
            break;
        }
        t = (t - x / derivative).clamp(0.0, 1.0);
    }
    bezier_sample(t, y1, y2)
}

/// The linear interpolation from `from` to `to`, with `progress` clamped to `[0, 1]`.
pub(crate) fn interpolate(
    from: LayoutVector2D,
    to: LayoutVector2D,
    progress: f64,
) -> LayoutVector2D {
    if progress <= 0.0 {
        return from;
    }
    if progress >= 1.0 {
        return to;
    }
    from + (to - from) * progress as f32
}

/// The eased position at `now`, or `None` once `now >= start_time + SMOOTH_SCROLL_DURATION_MS`.
/// The DOM-free core that `SmoothScroll::position_at` delegates to.
pub(crate) fn position_at(
    from: LayoutVector2D,
    to: LayoutVector2D,
    start_time: f64,
    now: f64,
) -> Option<LayoutVector2D> {
    let progress = (now - start_time) / SMOOTH_SCROLL_DURATION_MS;
    if progress >= 1.0 {
        return None;
    }
    Some(interpolate(from, to, bezier_ease(progress.max(0.0))))
}

#[cfg(test)]
mod tests {
    use webrender_api::units::LayoutVector2D;

    use super::{bezier_ease, interpolate, position_at};

    #[test]
    fn ease_starts_and_ends_exactly() {
        assert_eq!(bezier_ease(0.0), 0.0);
        assert_eq!(bezier_ease(1.0), 1.0);
    }

    #[test]
    fn ease_is_monotonic_and_front_loaded() {
        let mut last = 0.0;
        for i in 0..=100 {
            let eased = bezier_ease(i as f64 / 100.0);
            assert!(eased >= last, "bezier_ease must not go backwards");
            last = eased;
        }
        // Gecko's cubic-bezier(0.25, 0.1, 0.25, 1.0) covers most of the distance early.
        assert!(bezier_ease(0.25) > 0.25);
    }

    #[test]
    fn interpolation_is_clamped_to_the_target() {
        let from = LayoutVector2D::new(10.0, 20.0);
        let to = LayoutVector2D::new(110.0, -80.0);
        assert_eq!(interpolate(from, to, 0.0), from);
        assert_eq!(interpolate(from, to, 1.0), to);
        assert_eq!(interpolate(from, to, 2.0), to);
        let half = interpolate(from, to, 0.5);
        assert!(half.x > 10.0 && half.x < 110.0);
        assert!(half.y < 20.0 && half.y > -80.0);
    }

    #[test]
    fn position_reaches_the_target_at_the_duration() {
        let from = LayoutVector2D::zero();
        let to = LayoutVector2D::new(0.0, 500.0);
        assert_eq!(position_at(from, to, 1000.0, 1000.0), Some(from));
        let mid = position_at(from, to, 1000.0, 1150.0).expect("mid-animation");
        assert!(mid.y > 0.0 && mid.y < 500.0);
        assert_eq!(position_at(from, to, 1000.0, 1300.0), None);
    }
}
