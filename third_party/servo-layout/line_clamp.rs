/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: the pure part of `line-clamp` (lane lay-2, item ED8).
//!
//! This file has no Stylo, Servo or font type in it, so that the decisions can be tested without an
//! engine (`tests/line_clamp.rs` includes it with `#[path]`). The engine half reads
//! `line-clamp` from the computed style of the block container, feeds the number of line boxes it
//! has placed to [`LineClamp`], and asks [`LineClamp::marker`] what the last kept line is elided
//! with (`flow/inline/mod.rs`).
//!
//! **What it decides.** A block container with `line-clamp: <integer>` places at most that many
//! line boxes; its block size is the block size of those lines, and the rest of the content is
//! hidden. The last line that is kept is the one the ellipsis goes on, when there is one.
//!
//! **What it does not decide.** Whether the line really overflows (the ellipsis is placed by the
//! `text-overflow` code, `ellipsis.rs`), which lines are counted (the inline formatting context of
//! the element itself; nested block-level descendants are not counted), and the legacy
//! `display: -webkit-box` form (Stylo 0.23 parses it only in its Gecko build).

/// What replaces the end of the last line kept by a clamp.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClampMarker {
    /// An ellipsis: U+2026, or three full stops in a font that has no ellipsis.
    Ellipsis,
    /// The string of `line-clamp: <integer> "<string>"`.
    String(String),
    /// `line-clamp: <integer> none`: the line is cut, nothing stands in for it.
    None,
}

/// How many line boxes a block container may place, and what its last kept line is elided with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LineClamp {
    max_lines: u32,
    marker: ClampMarker,
}

impl LineClamp {
    /// The clamp for a maximum of `max_lines` lines, or `None` when there is nothing to clamp
    /// (a maximum of zero, which the parser never produces, means no clamping rather than an
    /// empty box).
    pub fn new(max_lines: u32, marker: ClampMarker) -> Option<Self> {
        (max_lines > 0).then_some(Self { max_lines, marker })
    }

    /// The maximum number of line boxes.
    pub fn max_lines(&self) -> u32 {
        self.max_lines
    }

    /// What the last kept line is elided with.
    pub fn marker(&self) -> &ClampMarker {
        &self.marker
    }

    /// Whether the line about to be placed, with `lines_placed` lines already placed, is the last
    /// one the clamp keeps.
    pub fn is_last_line(&self, lines_placed: u32) -> bool {
        lines_placed.saturating_add(1) == self.max_lines
    }

    /// Whether another line box may be placed after `lines_placed` lines.
    pub fn allows_another_line(&self, lines_placed: u32) -> bool {
        lines_placed < self.max_lines
    }
}
