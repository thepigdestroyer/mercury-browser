// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The first-run sheet (ML08): the privacy note is readable, and each of its three buttons
//! reports what a click reports through its accessibility default action. The browser decides
//! when to show it (`apps/mercury-desktop/src/first_run.rs`); here it is shown directly.
//!
//! `cargo test --release -p mercury-ui --features test-support --test first_run_render`

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::a11y;
use i_slint_backend_testing::AccessibleRole as Role;
use mercury_ui::MainWindow;

type Log = Rc<RefCell<Vec<String>>>;

const WIDTH: f32 = 1180.0;
const HEIGHT: f32 = 760.0;

/// A main window with the sheet open and every sheet callback logging its name.
fn window(can_set_default_browser: bool) -> (MainWindow, Log) {
    a11y::init();
    let window = MainWindow::new().unwrap();
    let log = Log::default();
    let record = |name: &'static str| {
        let log = Rc::clone(&log);
        move || log.borrow_mut().push(name.to_string())
    };
    window.on_first_run_import(record("import"));
    window.on_first_run_set_default_browser(record("default-browser"));
    window.on_first_run_finished(record("finished"));
    window.set_first_run_open(true);
    window.set_can_set_default_browser(can_set_default_browser);
    a11y::open_window(&window, WIDTH, HEIGHT);
    (window, log)
}

fn press(window: &MainWindow, label: &str) {
    a11y::control(window, Role::Button, label).invoke_accessible_default_action();
}

#[test]
fn the_sheet_reads_the_welcome_and_the_privacy_note() {
    let (window, _) = window(true);

    let nodes = a11y::reading_order(&window);
    let sheet = nodes
        .iter()
        .find(|node| node.label == "Welcome to Mercury Browser")
        .expect("the sheet is in the reading order");

    assert!(
        sheet.description.contains("sends nothing about you"),
        "the privacy note is read with the sheet: {:?}",
        sheet.description
    );
}

#[test]
fn each_button_reports_what_a_click_reports() {
    let (window, log) = window(true);

    press(&window, "Import Browser Data…");
    press(&window, "Set as Default Browser");
    press(&window, "Start Browsing");

    assert_eq!(*log.borrow(), ["import", "default-browser", "finished"]);
}

#[test]
fn setting_the_default_browser_is_only_offered_where_it_can_work() {
    let (window, _) = window(false);

    let nodes = a11y::reading_order(&window);
    assert!(
        !nodes
            .iter()
            .any(|node| node.role == Role::Button && node.label == "Set as Default Browser"),
        "no button where the platform has nothing to call"
    );
    // The other two stay.
    for label in ["Import Browser Data…", "Start Browsing"] {
        a11y::control(&window, Role::Button, label);
    }
}
