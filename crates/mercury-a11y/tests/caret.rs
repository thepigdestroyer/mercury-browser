// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The pure caret core (EF14): the key map, the goal column, the page step, text boundaries,
//! caret advance and the viewport inverse. No engine: every case is a hand-built table.

use mercury_a11y::caret::{
    CaretCommand, CaretDirection, CaretKey, CaretModifiers, CaretMotion, GoalColumn, Platform,
    TextUnit, caret_advance, command_for_key, page_step, text_boundary_offset, viewport_point,
};

fn plain() -> CaretModifiers {
    CaretModifiers::default()
}
fn shift() -> CaretModifiers {
    CaretModifiers {
        shift: true,
        ..plain()
    }
}
fn alt() -> CaretModifiers {
    CaretModifiers {
        alt: true,
        ..plain()
    }
}
fn ctrl() -> CaretModifiers {
    CaretModifiers {
        ctrl: true,
        ..plain()
    }
}
fn meta() -> CaretModifiers {
    CaretModifiers {
        meta: true,
        ..plain()
    }
}

#[test]
fn f7_toggles_only_alone() {
    assert_eq!(
        command_for_key(CaretKey::F7, plain(), Platform::Mac),
        Some(CaretCommand::Toggle)
    );
    assert_eq!(command_for_key(CaretKey::F7, shift(), Platform::Mac), None);
}

#[test]
fn plain_arrows_are_grapheme_and_line() {
    assert_eq!(
        command_for_key(CaretKey::ArrowLeft, plain(), Platform::Mac),
        Some(CaretCommand::Move {
            motion: CaretMotion::Grapheme,
            direction: CaretDirection::Backward,
            extend: false
        })
    );
    assert_eq!(
        command_for_key(CaretKey::ArrowDown, plain(), Platform::Mac),
        Some(CaretCommand::Move {
            motion: CaretMotion::Line,
            direction: CaretDirection::Forward,
            extend: false
        })
    );
}

#[test]
fn shift_extends() {
    assert_eq!(
        command_for_key(CaretKey::ArrowRight, shift(), Platform::Mac),
        Some(CaretCommand::Move {
            motion: CaretMotion::Grapheme,
            direction: CaretDirection::Forward,
            extend: true
        })
    );
}

#[test]
fn option_is_word_on_mac_and_control_elsewhere() {
    assert_eq!(
        command_for_key(CaretKey::ArrowLeft, alt(), Platform::Mac),
        Some(CaretCommand::Move {
            motion: CaretMotion::Word,
            direction: CaretDirection::Backward,
            extend: false
        })
    );
    assert_eq!(
        command_for_key(CaretKey::ArrowLeft, alt(), Platform::Other),
        None
    );
    assert_eq!(
        command_for_key(CaretKey::ArrowLeft, ctrl(), Platform::Other),
        Some(CaretCommand::Move {
            motion: CaretMotion::Word,
            direction: CaretDirection::Backward,
            extend: false
        })
    );
}

#[test]
fn command_is_line_or_document_on_mac() {
    assert_eq!(
        command_for_key(CaretKey::ArrowLeft, meta(), Platform::Mac),
        Some(CaretCommand::Move {
            motion: CaretMotion::LineStartOrEnd,
            direction: CaretDirection::Backward,
            extend: false
        })
    );
    assert_eq!(
        command_for_key(CaretKey::ArrowUp, meta(), Platform::Mac),
        Some(CaretCommand::Move {
            motion: CaretMotion::DocumentStartOrEnd,
            direction: CaretDirection::Backward,
            extend: false
        })
    );
    assert_eq!(
        command_for_key(CaretKey::Home, ctrl(), Platform::Other),
        Some(CaretCommand::Move {
            motion: CaretMotion::DocumentStartOrEnd,
            direction: CaretDirection::Backward,
            extend: false
        })
    );
}

#[test]
fn reserved_modifiers_leave_home_end_and_page_to_the_page() {
    // macOS: Control+Home/End and Control+Page belong to the system.
    assert_eq!(command_for_key(CaretKey::Home, ctrl(), Platform::Mac), None);
    assert_eq!(command_for_key(CaretKey::End, ctrl(), Platform::Mac), None);
    assert_eq!(
        command_for_key(CaretKey::PageDown, ctrl(), Platform::Mac),
        None
    );
    // Alt+Home is the browser's home page on every platform.
    assert_eq!(command_for_key(CaretKey::Home, alt(), Platform::Mac), None);
    assert_eq!(
        command_for_key(CaretKey::Home, alt(), Platform::Other),
        None
    );
    // Elsewhere Alt/Meta+Home and Ctrl/Meta+Page are the chrome's.
    assert_eq!(
        command_for_key(CaretKey::Home, meta(), Platform::Other),
        None
    );
    assert_eq!(
        command_for_key(CaretKey::PageDown, ctrl(), Platform::Other),
        None
    );
    assert_eq!(
        command_for_key(CaretKey::PageDown, meta(), Platform::Other),
        None
    );
    // Shift still extends.
    assert_eq!(
        command_for_key(
            CaretKey::PageDown,
            CaretModifiers {
                shift: true,
                ..plain()
            },
            Platform::Mac
        ),
        Some(CaretCommand::Move {
            motion: CaretMotion::Page,
            direction: CaretDirection::Forward,
            extend: true
        })
    );
}

#[test]
fn page_keys_are_page_moves() {
    assert_eq!(
        command_for_key(CaretKey::PageDown, plain(), Platform::Mac),
        Some(CaretCommand::Move {
            motion: CaretMotion::Page,
            direction: CaretDirection::Forward,
            extend: false
        })
    );
}

#[test]
fn goal_column_survives_vertical_moves_only() {
    let mut goal = GoalColumn::new();
    assert_eq!(goal.for_vertical(10.0), 10.0);
    assert_eq!(goal.for_vertical(3.0), 10.0);
    goal.clear();
    assert_eq!(goal.for_vertical(3.0), 3.0);
}

#[test]
fn a_page_step_is_ninety_percent() {
    assert_eq!(page_step(800.0), 720.0);
    assert_eq!(page_step(0.0), 1.0);
}

#[test]
fn word_boundaries_go_forward_and_back() {
    // UAX #29 word boundaries of "Hello, world" are 0, 5, 6, 7, 12: the word ends,
    // the punctuation, the space and the next word start are all reachable.
    let boundary =
        |offset, direction| text_boundary_offset("Hello, world", offset, TextUnit::Word, direction);
    assert_eq!(boundary(0, CaretDirection::Forward), Some(5));
    assert_eq!(boundary(5, CaretDirection::Forward), Some(6));
    assert_eq!(boundary(6, CaretDirection::Forward), Some(7));
    assert_eq!(boundary(7, CaretDirection::Forward), Some(12));
    assert_eq!(boundary(12, CaretDirection::Forward), None);
    assert_eq!(boundary(12, CaretDirection::Backward), Some(7));
    assert_eq!(boundary(7, CaretDirection::Backward), Some(6));
    assert_eq!(boundary(6, CaretDirection::Backward), Some(5));
    assert_eq!(boundary(5, CaretDirection::Backward), Some(0));
    assert_eq!(boundary(0, CaretDirection::Backward), None);
}

#[test]
fn word_boundaries_cover_punctuation_space_and_leading_space() {
    // Punctuation run: every character is its own boundary.
    for (offset, forward) in [(0, Some(1)), (1, Some(2)), (2, Some(3))] {
        assert_eq!(
            text_boundary_offset("!!!", offset, TextUnit::Word, CaretDirection::Forward),
            forward
        );
    }
    assert_eq!(
        text_boundary_offset("!!!", 3, TextUnit::Word, CaretDirection::Backward),
        Some(2)
    );
    // Whitespace run: one segment with both ends.
    assert_eq!(
        text_boundary_offset("  ", 0, TextUnit::Word, CaretDirection::Forward),
        Some(2)
    );
    assert_eq!(
        text_boundary_offset("  ", 2, TextUnit::Word, CaretDirection::Backward),
        Some(0)
    );
    // Leading whitespace: the start is reachable backward and the word after it forward.
    assert_eq!(
        text_boundary_offset("  word", 2, TextUnit::Word, CaretDirection::Backward),
        Some(0)
    );
    assert_eq!(
        text_boundary_offset("  word", 2, TextUnit::Word, CaretDirection::Forward),
        Some(6)
    );
}

#[test]
fn grapheme_boundaries_count_code_points() {
    let text = "a👨‍👩‍👧b"; // family emoji: one extended grapheme, five code points
    assert_eq!(
        text_boundary_offset(text, 0, TextUnit::Grapheme, CaretDirection::Forward),
        Some(1)
    );
    assert_eq!(
        text_boundary_offset(text, 1, TextUnit::Grapheme, CaretDirection::Forward),
        Some(6)
    );
    assert_eq!(
        text_boundary_offset(text, 6, TextUnit::Grapheme, CaretDirection::Forward),
        Some(7)
    );
    // The family emoji is one cluster under the legacy algorithm too, so pin the
    // extended one with a prepend mark (GB9b): it joins the next character only
    // under `graphemes(true)`.
    let prepend = "ൎക"; // U+0D4E prepend + Malayalam ka
    assert_eq!(
        text_boundary_offset(prepend, 0, TextUnit::Grapheme, CaretDirection::Forward),
        Some(2)
    );
}

#[test]
fn hard_line_breaks_are_after_newlines() {
    assert_eq!(
        text_boundary_offset(
            "ab\ncd\nef",
            0,
            TextUnit::HardLineBreak,
            CaretDirection::Forward
        ),
        Some(3)
    );
    assert_eq!(
        text_boundary_offset(
            "ab\ncd\nef",
            6,
            TextUnit::HardLineBreak,
            CaretDirection::Backward
        ),
        Some(3)
    );
    // The text start and end are boundaries too: from the start of line 2 the
    // last line is reachable forward and the first line backward.
    assert_eq!(
        text_boundary_offset(
            "ab\ncd",
            3,
            TextUnit::HardLineBreak,
            CaretDirection::Forward
        ),
        Some(5)
    );
    assert_eq!(
        text_boundary_offset(
            "ab\ncd",
            3,
            TextUnit::HardLineBreak,
            CaretDirection::Backward
        ),
        Some(0)
    );
    assert_eq!(
        text_boundary_offset(
            "ab\ncd",
            0,
            TextUnit::HardLineBreak,
            CaretDirection::Backward
        ),
        None
    );
    assert_eq!(
        text_boundary_offset(
            "ab\ncd",
            5,
            TextUnit::HardLineBreak,
            CaretDirection::Forward
        ),
        None
    );
}

#[test]
fn caret_advance_walks_glyphs_and_justification() {
    let glyphs = [(2, 10.0, false), (1, 5.0, true)];
    assert_eq!(caret_advance(&glyphs, 1.0, 0, 0), 0.0);
    assert_eq!(caret_advance(&glyphs, 1.0, 0, 2), 10.0);
    assert_eq!(caret_advance(&glyphs, 1.0, 0, 3), 16.0);
    assert_eq!(caret_advance(&glyphs, 1.0, 2, 9), 6.0); // clamps at the end
    // A zero-length move from inside a glyph advances nothing, even though a
    // forward move from there counts the whole glyph.
    assert_eq!(caret_advance(&[(2, 10.0, false)], 0.0, 1, 1), 0.0);
    assert_eq!(caret_advance(&[(2, 10.0, false)], 0.0, 1, 2), 10.0);
}

#[test]
fn viewport_point_inverts_the_fragment_transform() {
    let identity = accesskit::Affine::IDENTITY;
    assert_eq!(
        viewport_point(identity, (0.0, 0.0), (0.0, 0.0), (5.0, 7.0)),
        Some((5.0, 7.0))
    );
    let translated = accesskit::Affine::translate((10.0, 20.0));
    assert_eq!(
        viewport_point(translated, (0.0, 0.0), (0.0, 0.0), (5.0, 7.0)),
        Some((-5.0, -13.0))
    );
    let scaled = accesskit::Affine::scale(2.0);
    assert_eq!(
        viewport_point(scaled, (0.0, 0.0), (0.0, 0.0), (5.0, 7.0)),
        Some((2.5, 3.5))
    );
    assert_eq!(
        viewport_point(
            accesskit::Affine::scale(0.0),
            (0.0, 0.0),
            (0.0, 0.0),
            (5.0, 7.0)
        ),
        None
    );
}

#[test]
fn viewport_point_applies_the_origin_delta_per_axis() {
    // The inverse of offset_in_fragment: p + (fragment_content_origin - reference_frame_origin).
    // ref=(100,200), frag=(40,60), p=(5,7) -> (5 + -60, 7 + -140) = (-55, -133).
    assert_eq!(
        viewport_point(
            accesskit::Affine::IDENTITY,
            (100.0, 200.0),
            (40.0, 60.0),
            (5.0, 7.0)
        ),
        Some((-55.0, -133.0))
    );
}

#[test]
fn viewport_point_with_non_zero_origins_pins_each_axis() {
    // Identity: p + (11 - 2, 3 - 7) = (5 + 9, 7 - 4) = (14, 3). A flipped delta gives
    // (-4, 11) and an x-only delta gives (14, 16).
    assert_eq!(
        viewport_point(
            accesskit::Affine::IDENTITY,
            (2.0, 7.0),
            (11.0, 3.0),
            (5.0, 7.0)
        ),
        Some((14.0, 3.0))
    );
    // Translation: T^-1(p + frag - ref) = (8, 11) - (10, 20) = (-2, -9). A flipped delta
    // gives (-8, -17) and an x-only delta gives (-2, -10).
    let translated = accesskit::Affine::translate((10.0, 20.0));
    assert_eq!(
        viewport_point(translated, (1.0, 2.0), (4.0, 6.0), (5.0, 7.0)),
        Some((-2.0, -9.0))
    );
    // Scale: the origin delta is added before the inverse scale: (8, 11) / 2 = (4, 5.5).
    // A flipped delta gives (1, 1.5) and an x-only delta gives (4, 5).
    let scaled = accesskit::Affine::scale(2.0);
    assert_eq!(
        viewport_point(scaled, (1.0, 2.0), (4.0, 6.0), (5.0, 7.0)),
        Some((4.0, 5.5))
    );
}
