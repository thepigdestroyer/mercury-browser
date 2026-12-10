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
    assert_eq!(
        text_boundary_offset("Hello, world", 0, TextUnit::Word, CaretDirection::Forward),
        Some(5)
    );
    assert_eq!(
        text_boundary_offset("Hello, world", 5, TextUnit::Word, CaretDirection::Forward),
        Some(7)
    );
    assert_eq!(
        text_boundary_offset("Hello, world", 12, TextUnit::Word, CaretDirection::Backward),
        Some(7)
    );
    assert_eq!(
        text_boundary_offset("Hello", 0, TextUnit::Word, CaretDirection::Backward),
        None
    );
}

#[test]
fn grapheme_boundaries_count_code_points() {
    let text = "a👨‍👩‍👧b"; // family emoji is one grapheme, five code points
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
}

#[test]
fn caret_advance_walks_glyphs_and_justification() {
    let glyphs = [(2, 10.0, false), (1, 5.0, true)];
    assert_eq!(caret_advance(&glyphs, 1.0, 0, 0), 0.0);
    assert_eq!(caret_advance(&glyphs, 1.0, 0, 2), 10.0);
    assert_eq!(caret_advance(&glyphs, 1.0, 0, 3), 16.0);
    assert_eq!(caret_advance(&glyphs, 1.0, 2, 9), 6.0); // clamps at the end
}

#[test]
fn viewport_point_inverts_the_fragment_transform() {
    let identity = accesskit::Affine::IDENTITY;
    assert_eq!(
        viewport_point(identity, 0.0, 0.0, (5.0, 7.0)),
        Some((5.0, 7.0))
    );
    let translated = accesskit::Affine::translate((10.0, 20.0));
    assert_eq!(
        viewport_point(translated, 0.0, 0.0, (5.0, 7.0)),
        Some((-5.0, -13.0))
    );
    let scaled = accesskit::Affine::scale(2.0);
    assert_eq!(
        viewport_point(scaled, 0.0, 0.0, (5.0, 7.0)),
        Some((2.5, 3.5))
    );
    assert_eq!(
        viewport_point(accesskit::Affine::scale(0.0), 0.0, 0.0, (5.0, 7.0)),
        None
    );
}
