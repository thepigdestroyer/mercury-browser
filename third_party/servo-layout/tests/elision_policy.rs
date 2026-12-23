/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: tests of the `overflow` policy of `text-overflow` (lane txt-1b review fix, M1).
//!
//! `flow/inline/elision_policy.rs` depends on `style` only, so this test includes the file itself
//! with `#[path]` and calls the same functions that the inline layout calls.

#[path = "../flow/inline/elision_policy.rs"]
#[allow(dead_code)]
mod elision_policy;

mod elision_policy_tests {
    use style::computed_values::overflow_x::T as OverflowX;

    use super::elision_policy::{clips_inline_content, drops_elided_glyphs, is_scroll_port};

    /// `overflow: visible` has no ellipsis at all.
    #[test]
    fn visible_does_not_clip() {
        assert!(!clips_inline_content(OverflowX::Visible));
        assert!(!is_scroll_port(OverflowX::Visible));
        assert!(!drops_elided_glyphs(OverflowX::Visible));
    }

    /// `hidden | clip`: the line is elided and the glyphs after the cut are dropped, since
    /// nothing can reach them.
    #[test]
    fn hidden_and_clip_drop_the_elided_glyphs() {
        for overflow in [OverflowX::Hidden, OverflowX::Clip] {
            assert!(clips_inline_content(overflow), "{overflow:?} clips");
            assert!(!is_scroll_port(overflow), "{overflow:?} is no scroll port");
            assert!(
                drops_elided_glyphs(overflow),
                "{overflow:?} drops the glyphs after the cut"
            );
        }
    }

    /// `auto | scroll`: the line is elided, but it is a scroll port, so every glyph stays painted
    /// and hittable (the ellipsis is a marker, as in Gecko) and scrolling never shows blank space.
    #[test]
    fn auto_and_scroll_keep_the_elided_glyphs() {
        for overflow in [OverflowX::Auto, OverflowX::Scroll] {
            assert!(clips_inline_content(overflow), "{overflow:?} clips");
            assert!(is_scroll_port(overflow), "{overflow:?} is a scroll port");
            assert!(
                !drops_elided_glyphs(overflow),
                "{overflow:?} keeps the glyphs after the cut"
            );
        }
    }
}
