// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! What assistive technology is given for the back and forward history popup: its list, each
//! entry as a button with its title, and "Show full history". Checked on the panel alone and on
//! a real `MainWindow` with the popup open, against the golden files in
//! `tests/a11y-snapshots/history-popup-*.txt`.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::a11y::{
    self, Node, assert_bounds, assert_labelled_except, assert_snapshot, window_size,
};
use i_slint_backend_testing::AccessibleRole as Role;
use mercury_ui::{HistoryPopupPreview, HistoryPopupRow, MainWindow};
use slint::{ModelRc, SharedString, VecModel};

const PREVIEW_WIDTH: f32 = 344.0;
const PREVIEW_HEIGHT: f32 = 260.0;
const WIDTH: f32 = 1180.0;
const HEIGHT: f32 = 760.0;

fn entries(titles: &[&str]) -> ModelRc<HistoryPopupRow> {
    ModelRc::new(VecModel::from(
        titles
            .iter()
            .map(|title| HistoryPopupRow {
                label: SharedString::from(*title),
            })
            .collect::<Vec<_>>(),
    ))
}

const TITLES: [&str; 3] = [
    "Mercury Browser",
    "Rust Documentation",
    "Slint Language Reference",
];

fn preview() -> HistoryPopupPreview {
    a11y::init();
    let window = HistoryPopupPreview::new().unwrap();
    a11y::open_window(&window, PREVIEW_WIDTH, PREVIEW_HEIGHT);
    window.set_rows(entries(&TITLES));
    window.set_show_full_history_row(true);
    window.set_accessible_title("Back history".into());
    window
}

#[test]
fn each_entry_is_a_labelled_button_and_full_history_is_too() {
    let window = preview();
    let nodes = a11y::reading_order(&window);

    assert_labelled_except(&nodes, "the history popup", &[]);
    for title in TITLES {
        let node = a11y::node_in(&nodes, Role::Button, title);
        assert_eq!(node.item, None, "the rows are buttons, not items: {title}");
    }
    a11y::node_in(&nodes, Role::Button, "Show full history");
    assert_bounds(&nodes, window_size(&window));
    assert_snapshot("history-popup-panel", &nodes);
}

#[test]
fn the_list_is_named_by_its_title() {
    let window = preview();
    let nodes = a11y::reading_order(&window);
    let list = a11y::node_in(&nodes, Role::List, "Back history");
    assert!(list.enabled);
}

#[test]
fn full_history_is_left_out_when_not_asked_for() {
    let window = preview();
    window.set_show_full_history_row(false);
    let nodes = a11y::reading_order(&window);
    assert!(
        !nodes.iter().any(|n: &Node| n.label == "Show full history"),
        "without the row, it is not offered"
    );
    assert_snapshot("history-popup-without-full-history", &nodes);
}

#[test]
fn pressing_an_entry_reports_its_index() {
    let window = preview();
    let chosen = Rc::new(RefCell::new(Vec::<i32>::new()));
    let log = Rc::clone(&chosen);
    window.on_activated(move |index| log.borrow_mut().push(index));

    let nodes = a11y::reading_order(&window);
    a11y::control_in(&nodes, Role::Button, "Rust Documentation").invoke_accessible_default_action();
    a11y::control_in(&nodes, Role::Button, "Show full history").invoke_accessible_default_action();

    assert_eq!(*chosen.borrow(), vec![1, TITLES.len() as i32]);
}

fn main_window_with_history_open(forward: bool) -> MainWindow {
    a11y::init();
    let window = MainWindow::new().unwrap();
    a11y::open_window(&window, WIDTH, HEIGHT);
    window.set_history_popup_rows(entries(&TITLES));
    // More history than the popup lists: the case "Show full history" is for.
    window.set_history_popup_truncated(true);
    window.invoke_show_history_popup(forward);
    window
}

#[test]
fn full_history_is_offered_on_the_main_window_only_when_the_list_is_truncated() {
    let window = main_window_with_history_open(false);
    let shown = || {
        a11y::subtree(&a11y::control(&window, Role::List, "Back history"))
            .iter()
            .any(|node| node.label == "Show full history")
    };
    assert!(shown(), "more history than listed: it is offered");

    window.set_history_popup_truncated(false);

    assert!(!shown(), "all history listed: it is not");
}

#[test]
fn the_back_popup_on_the_main_window_is_labelled() {
    let window = main_window_with_history_open(false);
    let nodes = a11y::subtree(&a11y::control(&window, Role::List, "Back history"));
    assert_labelled_except(&nodes, "the back history popup", &[]);
    assert_bounds(&nodes, window_size(&window));
    assert_snapshot("history-popup-back", &nodes);
}

#[test]
fn the_forward_popup_on_the_main_window_is_labelled() {
    let window = main_window_with_history_open(true);
    let nodes = a11y::subtree(&a11y::control(&window, Role::List, "Forward history"));
    assert_labelled_except(&nodes, "the forward history popup", &[]);
    assert_bounds(&nodes, window_size(&window));
    assert_snapshot("history-popup-forward", &nodes);
}
