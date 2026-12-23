// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The customise session: every change is one undo step, back to the opening layout.

use mercury_toolbar::{
    CustomiseSession, MAX_UNDO, ToolbarEditError, ToolbarItem, ToolbarLayout, ToolbarRegion,
};

#[test]
fn a_change_is_undoable() {
    let mut session = CustomiseSession::new(ToolbarLayout::default());
    assert!(!session.can_undo());
    session
        .place(ToolbarItem::Settings, ToolbarRegion::Leading, 0)
        .unwrap();
    assert!(session.can_undo());
    assert!(session.layout().contains(ToolbarItem::Settings));
    assert!(session.undo());
    assert!(!session.layout().contains(ToolbarItem::Settings));
    assert!(!session.can_undo());
}

#[test]
fn undo_walks_back_to_the_opening_state() {
    let opening = ToolbarLayout::default();
    let mut session = CustomiseSession::new(opening.clone());
    session
        .place(ToolbarItem::NewTab, ToolbarRegion::Leading, 0)
        .unwrap();
    session
        .place(ToolbarItem::Find, ToolbarRegion::Trailing, 0)
        .unwrap();
    session.remove(ToolbarItem::Downloads).unwrap();
    let mut steps = 0;
    while session.undo() {
        steps += 1;
    }
    assert_eq!(steps, 3);
    assert_eq!(session.layout(), &opening);
}

#[test]
fn a_refused_change_is_not_recorded() {
    let mut session = CustomiseSession::new(ToolbarLayout::default());
    assert_eq!(
        session.remove(ToolbarItem::BrowserMenu),
        Err(ToolbarEditError::NotRemovable)
    );
    assert_eq!(
        session.place(ToolbarItem::BrowserMenu, ToolbarRegion::Leading, 0),
        Err(ToolbarEditError::CannotLead)
    );
    assert!(!session.can_undo());
}

#[test]
fn a_change_that_changes_nothing_is_not_recorded() {
    let mut session = CustomiseSession::new(ToolbarLayout::default());
    session
        .place(ToolbarItem::Back, ToolbarRegion::Leading, 0)
        .unwrap();
    assert!(!session.can_undo());
}

#[test]
fn reset_is_one_undo_step() {
    let mut session = CustomiseSession::new(ToolbarLayout::default());
    session
        .place(ToolbarItem::Share, ToolbarRegion::Leading, 0)
        .unwrap();
    session.reset();
    assert_eq!(session.layout(), &ToolbarLayout::default());
    assert!(session.undo());
    assert!(session.layout().contains(ToolbarItem::Share));
}

#[test]
fn undo_on_an_empty_stack_is_false() {
    let mut session = CustomiseSession::new(ToolbarLayout::default());
    assert!(!session.undo());
}

#[test]
fn the_stack_keeps_the_newest_states() {
    let mut session = CustomiseSession::new(ToolbarLayout::default());
    for step in 0..(MAX_UNDO + 10) {
        // Alternate an item between the start and the end: every step changes the layout.
        let index = if step % 2 == 0 { 0 } else { 1 };
        session
            .place(ToolbarItem::Back, ToolbarRegion::Leading, index)
            .unwrap();
    }
    let mut undos = 0;
    while session.undo() {
        undos += 1;
    }
    assert_eq!(undos, MAX_UNDO);
}

#[test]
fn the_stack_evicts_the_oldest_state() {
    // One more change than the stack holds. Each change alternates Back between two
    // positions, so every state differs from the one before it. The oldest states are the
    // ones evicted: undoing to exhaustion must land on the state after the first extra
    // changes, not on the opening layout.
    const EXTRA: usize = 5;
    let mut session = CustomiseSession::new(ToolbarLayout::default());
    let mut after_first_extra = ToolbarLayout::default();
    for step in 0..(MAX_UNDO + EXTRA) {
        let index = if step % 2 == 0 { 1 } else { 0 };
        session
            .place(ToolbarItem::Back, ToolbarRegion::Leading, index)
            .unwrap();
        if step + 1 == EXTRA {
            after_first_extra = session.layout().clone();
        }
    }
    while session.undo() {}
    assert_eq!(session.layout(), &after_first_extra);
    assert_ne!(session.layout(), &ToolbarLayout::default());
}

#[test]
fn done_returns_the_edited_layout() {
    let mut session = CustomiseSession::new(ToolbarLayout::default());
    session
        .place(ToolbarItem::History, ToolbarRegion::Trailing, 0)
        .unwrap();
    let done = session.done();
    assert_eq!(done.trailing()[0], ToolbarItem::History);
}
