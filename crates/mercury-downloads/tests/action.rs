// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The per-file-type action rules: open, save, or ask.

use mercury_downloads::action::{FileAction, FileActionRule, action_for};

fn rule(mime: &str, action: FileAction) -> FileActionRule {
    FileActionRule {
        mime: mime.into(),
        action,
    }
}

#[test]
fn without_rules_everything_is_saved() {
    assert_eq!(action_for(None, &[]), FileAction::Save);
    assert_eq!(action_for(Some("image/png"), &[]), FileAction::Save);
}

#[test]
fn an_exact_type_beats_a_wildcard_which_beats_the_default() {
    let rules = [
        rule("image/*", FileAction::Open),
        rule("image/png", FileAction::Ask),
        rule("text/*", FileAction::Open),
    ];
    assert_eq!(
        action_for(Some("image/png"), &rules),
        FileAction::Ask,
        "exact"
    );
    assert_eq!(
        action_for(Some("image/jpeg"), &rules),
        FileAction::Open,
        "wildcard"
    );
    assert_eq!(action_for(Some("text/plain"), &rules), FileAction::Open);
    assert_eq!(
        action_for(Some("application/zip"), &rules),
        FileAction::Save
    );
}

#[test]
fn the_type_is_compared_without_parameters_case_or_spaces() {
    let rules = [rule("Image/PNG", FileAction::Open)];
    assert_eq!(
        action_for(Some("image/png; charset=binary"), &rules),
        FileAction::Open
    );
    assert_eq!(action_for(Some(" IMAGE/PNG "), &rules), FileAction::Open);
}

#[test]
fn pdfs_are_left_to_the_pdf_setting() {
    // web.pdf owns PDFs: a table row can never make a PDF open or ask here.
    let rules = [
        rule("application/pdf", FileAction::Open),
        rule("application/*", FileAction::Ask),
    ];
    assert_eq!(
        action_for(Some("application/pdf"), &rules),
        FileAction::Save
    );
}

#[test]
fn malformed_rules_are_ignored() {
    let rules = [
        rule("not a mime", FileAction::Open),
        rule("image", FileAction::Open),
        rule("", FileAction::Ask),
        rule("image/gif", FileAction::Ask),
    ];
    assert_eq!(action_for(Some("image/gif"), &rules), FileAction::Ask);
    assert_eq!(action_for(Some("image/png"), &rules), FileAction::Save);
}

#[test]
fn a_type_the_server_did_not_send_is_saved() {
    assert_eq!(
        action_for(None, &[rule("*/*", FileAction::Ask)]),
        FileAction::Save
    );
}
