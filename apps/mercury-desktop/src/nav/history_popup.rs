// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The back and forward history popup (nav-basics, MN02): the glue between the tab's back
//! list (`talaria_core::BackList`) and the popup under the Back and Forward buttons
//! (`crates/mercury-ui/ui/menus/history-popup.slint`).
//!
//! `show` fills the popup's rows from the active tab's list and opens it; the rows carry only
//! their step count, and a chosen row is checked against the list as it is when it is chosen
//! (a page may have navigated while the popup was open), so a stale row does nothing.

use std::cell::RefCell;
use std::rc::Rc;

use mercury_ui::{HistoryPopupRow, MainWindow};
use slint::ComponentHandle;
use talaria_core::{BrowserCommand, BrowserController, Direction, HistoryPopup, PopupAction};

use super::Context;

/// The popup's rows for `popup`: one per entry; "Show full history" is drawn by the component
/// itself and is not in the list.
pub(crate) fn rows_for(popup: &HistoryPopup) -> Vec<HistoryPopupRow> {
    popup
        .rows
        .iter()
        .map(|row| HistoryPopupRow {
            label: row.label.as_str().into(),
        })
        .collect()
}

/// What choosing row `row` of `popup` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Traverse(i32),
    ShowFullHistory,
    Nothing,
}

pub(crate) fn outcome_for(popup: &HistoryPopup, row: usize) -> Outcome {
    match popup.action(row) {
        Some(PopupAction::Traverse(steps)) => Outcome::Traverse(steps),
        Some(PopupAction::ShowFullHistory) => Outcome::ShowFullHistory,
        None => Outcome::Nothing,
    }
}

/// Opens the history popup under the Back or Forward button, if the active tab has entries
/// that way.
pub(crate) fn show(window: &MainWindow, controller: &RefCell<BrowserController>, forward: bool) {
    let popup = active_popup(&controller.borrow(), forward);
    if popup.is_empty() {
        return;
    }
    window.set_history_popup_rows(slint::ModelRc::new(slint::VecModel::from(rows_for(&popup))));
    window.set_history_popup_truncated(popup.truncated);
    window.set_history_popup_forward(forward);
    window.invoke_show_history_popup(forward);
}

fn active_popup(controller: &BrowserController, forward: bool) -> HistoryPopup {
    let direction = if forward {
        Direction::Forward
    } else {
        Direction::Back
    };
    controller.active_state().back_list().popup(direction)
}

/// The activation callback's work: the row is re-checked against the list as it is now.
fn activate(
    window: &MainWindow,
    controller: &RefCell<BrowserController>,
    forward: bool,
    row: usize,
    show_full_history: &dyn Fn(),
) {
    let popup = active_popup(&controller.borrow(), forward);
    match outcome_for(&popup, row) {
        Outcome::Traverse(steps) => {
            controller
                .borrow_mut()
                .queue_command(BrowserCommand::TraverseHistory { steps });
            window.invoke_accept_address_draft();
        }
        Outcome::ShowFullHistory => show_full_history(),
        Outcome::Nothing => {}
    }
    window.window().request_redraw();
}

pub(super) fn install(cx: &Context<'_>) {
    let requested_window = cx.window.as_weak();
    let requested_controller = Rc::clone(cx.controller);
    cx.window.on_history_popup_requested(move |forward| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = requested_window.upgrade() {
            show(&window, &requested_controller, forward);
        }
    });
    let activated_window = cx.window.as_weak();
    let activated_controller = Rc::clone(cx.controller);
    cx.window.on_history_popup_activated(move |forward, row| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(window) = activated_window.upgrade() else {
            return;
        };
        let Ok(row) = usize::try_from(row) else {
            return;
        };
        activate(
            &window,
            &activated_controller,
            forward,
            row,
            &crate::history_ui::show_history,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use talaria_core::BackList;

    fn popup(urls: &[&str], current: usize, forward: bool) -> HistoryPopup {
        let mut list = BackList::default();
        list.set_entries(urls.iter().map(|url| (*url).to_owned()).collect(), current);
        list.popup(if forward {
            Direction::Forward
        } else {
            Direction::Back
        })
    }

    #[test]
    fn rows_are_the_labels_in_order_without_the_full_history_row() {
        let rows = rows_for(&popup(
            &["https://a.test/", "https://b.test/", "https://c.test/"],
            2,
            false,
        ));
        let labels = rows
            .iter()
            .map(|row| row.label.to_string())
            .collect::<Vec<_>>();
        assert_eq!(labels, ["b.test/", "a.test/"]);
    }

    #[test]
    fn a_row_traverses_by_its_step_count_and_the_full_history_row_is_last() {
        let popup = popup(
            &["https://a.test/", "https://b.test/", "https://c.test/"],
            2,
            false,
        );
        assert_eq!(outcome_for(&popup, 0), Outcome::Traverse(-1));
        assert_eq!(outcome_for(&popup, 1), Outcome::Traverse(-2));
        assert_eq!(outcome_for(&popup, 2), Outcome::ShowFullHistory);
        assert_eq!(outcome_for(&popup, 3), Outcome::Nothing);
    }

    #[test]
    fn a_stale_row_does_nothing() {
        // The popup was built for three rows; the list has since shrunk to one.
        let built_for_three = popup(
            &["https://a.test/", "https://b.test/", "https://c.test/"],
            2,
            false,
        );
        let shrunk = popup(&["https://a.test/"], 0, false);
        assert_eq!(outcome_for(&built_for_three, 1), Outcome::Traverse(-2));
        assert_eq!(outcome_for(&shrunk, 1), Outcome::Nothing);
    }

    #[test]
    fn an_empty_list_opens_no_popup() {
        let empty = popup(&["https://a.test/"], 0, false);
        assert!(empty.is_empty());
        assert!(rows_for(&empty).is_empty());
    }

    #[test]
    fn the_forward_popup_lists_the_next_entries_in_order() {
        let forward = popup(
            &["https://a.test/", "https://b.test/", "https://c.test/"],
            0,
            true,
        );
        assert_eq!(outcome_for(&forward, 0), Outcome::Traverse(1));
        assert_eq!(outcome_for(&forward, 1), Outcome::Traverse(2));
    }
}
