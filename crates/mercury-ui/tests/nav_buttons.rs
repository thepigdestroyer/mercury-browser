// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The toolbar's Back and Forward buttons (a long press, or a right click, opens their history)
//! and Reload, which becomes Stop while the page loads. The pointer is driven through the window
//! with Slint's testing backend, and the long-press timer by advancing mocked time.

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use common::a11y;
use i_slint_backend_testing::{AccessibleRole as Role, ElementHandle, mock_elapsed_time};
use mercury_ui::{HistoryPopupRow, MainWindow};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, ModelRc, SharedString, VecModel};

const WIDTH: f32 = 1180.0;
const HEIGHT: f32 = 760.0;
const LONG_PRESS: Duration = Duration::from_millis(500);

fn window() -> MainWindow {
    a11y::init();
    let window = MainWindow::new().unwrap();
    a11y::open_window(&window, WIDTH, HEIGHT);
    window.set_can_go_back(true);
    window.set_can_go_forward(true);
    window.set_history_popup_rows(ModelRc::new(VecModel::from(vec![
        HistoryPopupRow {
            label: SharedString::from("Mercury Browser"),
        },
        HistoryPopupRow {
            label: SharedString::from("Rust Documentation"),
        },
    ])));
    window
}

/// The centre of a control, in window coordinates.
fn centre(handle: &ElementHandle) -> LogicalPosition {
    let position = handle.absolute_position();
    let size = handle.size();
    LogicalPosition::new(
        position.x + size.width / 2.0,
        position.y + size.height / 2.0,
    )
}

fn press(window: &MainWindow, at: LogicalPosition, button: PointerEventButton) {
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: at });
    window.window().dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button,
    });
}

fn release(window: &MainWindow, at: LogicalPosition, button: PointerEventButton) {
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position: at,
            button,
        });
}

/// Advances mocked time by `by` and runs the timers that are due.
fn advance(by: Duration) {
    mock_elapsed_time(by);
    slint::platform::update_timers_and_animations();
}

/// The toolbar button with this accessible name.
fn toolbar_button(window: &MainWindow, name: &str) -> ElementHandle {
    a11y::control(window, Role::Button, name)
}

/// Whether the history popup with this title is on screen: its list is in the window's tree.
fn history_popup_open(window: &MainWindow, title: &str) -> bool {
    a11y::reading_order(window)
        .iter()
        .any(|node| node.role == Role::List && node.label == title)
}

#[test]
fn holding_back_for_half_a_second_opens_the_back_history_and_not_a_navigation() {
    let window = window();
    let back = toolbar_button(&window, "Back");
    let at = centre(&back);
    let navigated = Rc::new(RefCell::new(0u32));
    let log = Rc::clone(&navigated);
    window.on_go_back(move || *log.borrow_mut() += 1);
    let requested = Rc::new(RefCell::new(Vec::<bool>::new()));
    let log = Rc::clone(&requested);
    window.on_history_popup_requested(move |forward| log.borrow_mut().push(forward));

    press(&window, at, PointerEventButton::Left);
    advance(Duration::from_millis(400));
    assert!(requested.borrow().is_empty(), "not yet at 400 ms");
    advance(LONG_PRESS);
    assert_eq!(
        *requested.borrow(),
        vec![false],
        "a long press asks for the back history"
    );

    release(&window, at, PointerEventButton::Left);
    assert_eq!(
        *navigated.borrow(),
        0,
        "the release after a long press does not go back"
    );
}

#[test]
fn a_short_press_still_goes_back() {
    let window = window();
    let back = toolbar_button(&window, "Back");
    let at = centre(&back);
    let navigated = Rc::new(RefCell::new(0u32));
    let log = Rc::clone(&navigated);
    window.on_go_back(move || *log.borrow_mut() += 1);
    let requested = Rc::new(RefCell::new(0u32));
    let log = Rc::clone(&requested);
    window.on_history_popup_requested(move |_| *log.borrow_mut() += 1);

    press(&window, at, PointerEventButton::Left);
    advance(Duration::from_millis(100));
    release(&window, at, PointerEventButton::Left);
    advance(LONG_PRESS);

    assert_eq!(*navigated.borrow(), 1, "a click goes back once");
    assert_eq!(*requested.borrow(), 0, "a click does not open the history");
}

#[test]
fn a_right_click_on_forward_opens_the_forward_history_at_once() {
    let window = window();
    let forward = toolbar_button(&window, "Forward");
    let at = centre(&forward);
    let requested = Rc::new(RefCell::new(Vec::<bool>::new()));
    let log = Rc::clone(&requested);
    window.on_history_popup_requested(move |forward| log.borrow_mut().push(forward));
    let navigated = Rc::new(RefCell::new(0u32));
    let log = Rc::clone(&navigated);
    window.on_go_forward(move || *log.borrow_mut() += 1);

    press(&window, at, PointerEventButton::Right);
    release(&window, at, PointerEventButton::Right);

    assert_eq!(*requested.borrow(), vec![true]);
    assert_eq!(
        *navigated.borrow(),
        0,
        "the right click does not go forward"
    );
}

#[test]
fn reload_becomes_stop_while_the_page_loads() {
    let window = window();
    let stopped = Rc::new(RefCell::new(0u32));
    let log = Rc::clone(&stopped);
    window.on_stop(move || *log.borrow_mut() += 1);
    let reloaded = Rc::new(RefCell::new(0u32));
    let log = Rc::clone(&reloaded);
    window.on_reload(move || *log.borrow_mut() += 1);

    window.set_is_loading(false);
    let reload = toolbar_button(&window, "Reload page");
    reload.invoke_accessible_default_action();
    assert_eq!(*reloaded.borrow(), 1, "not loading: the button reloads");
    assert_eq!(*stopped.borrow(), 0);

    window.set_is_loading(true);
    let stop = toolbar_button(&window, "Stop loading");
    stop.invoke_accessible_default_action();
    assert_eq!(*stopped.borrow(), 1, "loading: the same button stops");
    assert_eq!(*reloaded.borrow(), 1, "and does not reload");
}

#[test]
fn the_history_popup_is_closed_until_asked_for() {
    let window = window();
    assert!(!history_popup_open(&window, "Back history"));
    window.invoke_show_history_popup(false);
    assert!(history_popup_open(&window, "Back history"));
    window.invoke_close_history_popup();
    assert!(!history_popup_open(&window, "Back history"));
}
