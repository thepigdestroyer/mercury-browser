// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The pure caret core of caret browsing (EF14): what a key means, the goal column for
//! vertical moves, the page step, text boundaries, caret advance and the viewport inverse.
//!
//! None of it touches Servo: `servo-script` owns the document, the selection and the key event
//! and asks these functions for every decision, and `servo-layout` answers the geometry queries
//! with the same maths. Owner: lane `a11y-3` (`.superpowers/sdd/plans/a11y-3-plan.md`, T1).

use unicode_segmentation::UnicodeSegmentation;

/// The keys caret browsing acts on, as script's `keyboard_types` event maps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretKey {
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Home,
    End,
    PageUp,
    PageDown,
    F7,
}

/// The modifiers of a key event, in the order the platforms report them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaretModifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
}

/// Which platform's modifier convention applies: macOS treats Option and Command specially,
/// every other platform uses Control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Other,
}

/// What a move steps over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretMotion {
    Grapheme,
    Word,
    Line,
    LineStartOrEnd,
    Paragraph,
    Page,
    DocumentStartOrEnd,
}

/// Which way a move goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretDirection {
    Forward,
    Backward,
}

/// What a key does: toggle the mode, or move the caret (extending the selection when Shift is
/// held).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretCommand {
    Toggle,
    Move {
        motion: CaretMotion,
        direction: CaretDirection,
        extend: bool,
    },
}

/// The command a key makes, or `None` when caret browsing should leave the key to the page.
///
/// The table is the one of the spec's §2.2: the arrows move by grapheme and line, Option (macOS)
/// or Control (elsewhere) by word and paragraph, Command (macOS) to the line edge and the
/// document edge, Home/End to the line edge, and Control+Home/End (or Command+Home/End on macOS)
/// to the document edge. F7 toggles only without modifiers; the caller must ignore repeated
/// keydowns, because auto-repeat sends unmodified F7 events (D-EF14-8). Shift only ever sets
/// `extend`.
pub fn command_for_key(
    key: CaretKey,
    modifiers: CaretModifiers,
    platform: Platform,
) -> Option<CaretCommand> {
    if key == CaretKey::F7 {
        let alone = !modifiers.shift && !modifiers.alt && !modifiers.ctrl && !modifiers.meta;
        return alone.then_some(CaretCommand::Toggle);
    }

    let mac = platform == Platform::Mac;
    let extend = modifiers.shift;
    let word_modifier = if mac { modifiers.alt } else { modifiers.ctrl };
    let edge_modifier = if mac { modifiers.meta } else { modifiers.ctrl };

    match key {
        CaretKey::ArrowLeft | CaretKey::ArrowRight | CaretKey::ArrowUp | CaretKey::ArrowDown => {
            // A modifier the platform does not use for caret browsing is the page's or the
            // system's key, not ours (e.g. Alt+arrow on Linux scrolls history).
            if platform_reserved(modifiers, platform) {
                return None;
            }
            let horizontal = matches!(key, CaretKey::ArrowLeft | CaretKey::ArrowRight);
            let motion = if mac && modifiers.meta {
                if horizontal {
                    CaretMotion::LineStartOrEnd
                } else {
                    CaretMotion::DocumentStartOrEnd
                }
            } else if word_modifier {
                if horizontal {
                    CaretMotion::Word
                } else {
                    CaretMotion::Paragraph
                }
            } else if horizontal {
                CaretMotion::Grapheme
            } else {
                CaretMotion::Line
            };
            let direction = match key {
                CaretKey::ArrowLeft | CaretKey::ArrowUp => CaretDirection::Backward,
                _ => CaretDirection::Forward,
            };
            Some(CaretCommand::Move {
                motion,
                direction,
                extend,
            })
        }
        CaretKey::Home | CaretKey::End => {
            // Alt+Home/End is the browser's home page, and the platform-reserved
            // combos are not caret moves either.
            if modifiers.alt || platform_reserved(modifiers, platform) {
                return None;
            }
            let direction = if key == CaretKey::Home {
                CaretDirection::Backward
            } else {
                CaretDirection::Forward
            };
            let motion = if edge_modifier {
                CaretMotion::DocumentStartOrEnd
            } else {
                CaretMotion::LineStartOrEnd
            };
            Some(CaretCommand::Move {
                motion,
                direction,
                extend,
            })
        }
        CaretKey::PageUp | CaretKey::PageDown => {
            // Ctrl/Meta+Page switch tabs and Alt+Page belongs to the browser.
            if modifiers.alt || modifiers.ctrl || modifiers.meta {
                return None;
            }
            Some(CaretCommand::Move {
                motion: CaretMotion::Page,
                direction: if key == CaretKey::PageUp {
                    CaretDirection::Backward
                } else {
                    CaretDirection::Forward
                },
                extend,
            })
        }
        CaretKey::F7 => unreachable!("F7 returns above"),
    }
}

/// The modifier combinations the platform or the browser chrome reserves, so caret browsing
/// leaves the key to the page: Control on macOS (Mission Control, app switching), Alt and Meta
/// elsewhere (menu, window manager).
fn platform_reserved(modifiers: CaretModifiers, platform: Platform) -> bool {
    match platform {
        Platform::Mac => modifiers.ctrl,
        Platform::Other => modifiers.alt || modifiers.meta,
    }
}

/// Keeps the column across consecutive vertical moves (the "desired column": Down over a short
/// line and Down again return to the first column instead of drifting left).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GoalColumn {
    x: Option<f32>,
}

impl GoalColumn {
    pub fn new() -> Self {
        Self { x: None }
    }

    /// The goal for this vertical move: `x` if none is kept yet, else the kept one.
    pub fn for_vertical(&mut self, x: f32) -> f32 {
        *self.x.get_or_insert(x)
    }

    /// Forget the goal (any non-vertical move or non-move key).
    pub fn clear(&mut self) {
        self.x = None;
    }
}

/// How far PageUp/PageDown move, in CSS px: 90% of the viewport, so one line of context stays.
/// A viewport with no height still moves by one pixel, never by zero.
pub fn page_step(viewport_height: f32) -> f32 {
    if viewport_height > 0.0 {
        viewport_height * 9.0 / 10.0
    } else {
        1.0
    }
}

/// The text unit a boundary query walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextUnit {
    Grapheme,
    Word,
    HardLineBreak,
}

/// The next (Forward) or previous (Backward) boundary strictly beyond `offset`, in UTF-32 code
/// points of `text`; `None` at the ends. Grapheme and word boundaries are UAX #29 via
/// `unicode-segmentation`; HardLineBreak boundaries are after each '\n'. An `offset` past the
/// text clamps to its length.
pub fn text_boundary_offset(
    text: &str,
    offset: usize,
    unit: TextUnit,
    direction: CaretDirection,
) -> Option<usize> {
    let byte = utf32_to_byte(text, offset);
    let boundary = match unit {
        TextUnit::Grapheme => boundary_offset(
            text.grapheme_indices(true)
                .map(|(index, _)| index)
                .chain(std::iter::once(text.len())),
            byte,
            direction,
        ),
        TextUnit::Word => boundary_offset(
            text.split_word_bound_indices()
                .map(|(index, _)| index)
                .chain(std::iter::once(text.len())),
            byte,
            direction,
        ),
        TextUnit::HardLineBreak => boundary_offset(
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(index, _)| index + 1))
                .chain(std::iter::once(text.len())),
            byte,
            direction,
        ),
    };
    boundary.map(|byte| text[..byte].chars().count())
}

/// The UTF-32 offset as a byte offset; past the end it is the text's length.
fn utf32_to_byte(text: &str, offset: usize) -> usize {
    text.char_indices()
        .nth(offset)
        .map_or(text.len(), |(byte, _)| byte)
}

/// The first boundary after `offset` (Forward) or the last one before it (Backward).
fn boundary_offset<I>(boundaries: I, offset: usize, direction: CaretDirection) -> Option<usize>
where
    I: Iterator<Item = usize>,
{
    let mut boundaries = boundaries;
    match direction {
        CaretDirection::Forward => boundaries.find(|&boundary| boundary > offset),
        CaretDirection::Backward => boundaries.take_while(|&boundary| boundary < offset).last(),
    }
}

/// The x advance of `target` characters of one text fragment, mirroring the glyph walk of
/// `servo-layout`'s display list. `glyphs` is (characters, advance, is word separator), and a word
/// separator also takes `justification`. Starting inside a glyph counts that whole glyph. Past
/// the end it clamps to the fragment's advance.
pub fn caret_advance(
    glyphs: &[(u32, f32, bool)],
    justification: f32,
    start: u32,
    target: u32,
) -> f32 {
    // A zero-length (or backward) move advances nothing, even from inside a glyph.
    if target <= start {
        return 0.0;
    }
    let mut position = 0u32;
    let mut advance = 0.0f32;
    for &(characters, glyph_advance, is_word_separator) in glyphs {
        let next = position.saturating_add(characters);
        // Glyphs entirely before `start` are behind the caret.
        if next <= start {
            position = next;
            continue;
        }
        // The target was reached: the rest of the fragment is after the caret.
        if position >= target {
            break;
        }
        advance += glyph_advance;
        if is_word_separator {
            advance += justification;
        }
        position = next;
    }
    advance
}

/// Fragment-space point to viewport point, the inverse of
/// `StackingContextTree::offset_in_fragment`, for a transform and a reference-frame origin.
///
/// Both origins are 2D: `offset_in_fragment` subtracts the reference frame's 2D offset from the
/// content box's 2D origin, so the delta is applied per axis. `None` when the transform has no
/// finite inverse.
pub fn viewport_point(
    transform: accesskit::Affine,
    reference_frame_origin: (f32, f32),
    fragment_content_origin: (f32, f32),
    point_in_fragment: (f32, f32),
) -> Option<(f32, f32)> {
    let origin_delta_x = f64::from(fragment_content_origin.0) - f64::from(reference_frame_origin.0);
    let origin_delta_y = f64::from(fragment_content_origin.1) - f64::from(reference_frame_origin.1);
    let x = f64::from(point_in_fragment.0) + origin_delta_x;
    let y = f64::from(point_in_fragment.1) + origin_delta_y;
    let inverse = transform.inverse();
    let [a, b, c, d, e, f] = inverse.as_coeffs();
    let viewport_x = a * x + c * y + e;
    let viewport_y = b * x + d * y + f;
    if viewport_x.is_finite() && viewport_y.is_finite() {
        Some((viewport_x as f32, viewport_y as f32))
    } else {
        None
    }
}
