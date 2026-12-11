/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-1b review fix, M1). The `overflow` policy of `text-overflow`:
// which `overflow-x` values elide a line, and whether the glyphs after the cut are dropped or
// only the marker is added. It depends on `style` only, so `tests/elision_policy.rs` includes
// this file by path and checks it without an engine.

use style::computed_values::overflow_x::T as OverflowX;

/// Whether a box with this `overflow-x` clips its inline content at its inline end. Every value
/// but `visible` clips, the scroll port of `auto` and `scroll` too, as in CSS Overflow and
/// Gecko's `TextOverflow`.
pub(crate) fn clips_inline_content(overflow_x: OverflowX) -> bool {
    overflow_x != OverflowX::Visible
}

/// Whether a box with this `overflow-x` is a scroll port that the user can scroll: `auto` or
/// `scroll`. (`hidden` can be scrolled by script, but it is not a scroll port.)
pub(crate) fn is_scroll_port(overflow_x: OverflowX) -> bool {
    matches!(overflow_x, OverflowX::Auto | OverflowX::Scroll)
}

/// Whether the glyphs after the cut are dropped. They are kept in a scroll port, which the user
/// can scroll to them: Gecko paints the text and the ellipsis is only a marker
/// (w3c/csswg-drafts#10418). For `hidden | clip` the user cannot reach them (script can scroll
/// `hidden`, but that is not a scroll port), so dropping them is the same as clipping.
pub(crate) fn drops_elided_glyphs(overflow_x: OverflowX) -> bool {
    clips_inline_content(overflow_x) && !is_scroll_port(overflow_x)
}
