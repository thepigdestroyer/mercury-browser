// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The date and time picker in the window: each kind shows its own parts, and all of them fit in
//! the height the popover is given for that kind.

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::a11y::{self, Node, Rect};
use mercury_ui::date_picker::{POPUP_WIDTH, PickerKind, popup_height};
use mercury_ui::{DateCell, MainWindow};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, ModelRc, VecModel};

/// The room the popover leaves under its last row.
const PADDING: f32 = 10.0;

/// The window with the picker open for `kind` at 09:41, and the picker's rectangle.
fn window_with_picker(kind: PickerKind) -> (MainWindow, Rect) {
    a11y::init();
    let window = MainWindow::new().unwrap();
    let cells = if kind == PickerKind::Month { 12 } else { 42 };
    let days = (1..=cells).map(|day| DateCell {
        day,
        in_month: true,
        disabled: false,
        selected: false,
    });
    window.set_controls_date_days(ModelRc::new(VecModel::from_iter(days)));
    window.set_controls_date_show_calendar(kind != PickerKind::Time);
    window.set_controls_date_show_months(kind == PickerKind::Month);
    window
        .set_controls_date_show_time(matches!(kind, PickerKind::Time | PickerKind::DatetimeLocal));
    window.set_controls_date_hour(9);
    window.set_controls_date_minute(41);
    let popup = Rect::new(100.0, 80.0, POPUP_WIDTH, popup_height(kind));
    window.set_controls_popup_x(popup.x);
    window.set_controls_popup_y(popup.y);
    window.set_controls_popup_width(popup.width);
    window.set_controls_popup_height(popup.height);
    window.set_controls_popup(4);
    a11y::open_window(&window, 1180.0, 760.0);
    (window, popup)
}

/// The one element with this label.
fn part(window: &MainWindow, label: &str) -> Node {
    let mut found = a11y::reading_order(window)
        .into_iter()
        .filter(|node| node.label == label);
    let node = found
        .next()
        .unwrap_or_else(|| panic!("nothing is called {label:?}"));
    assert!(found.next().is_none(), "two elements are called {label:?}");
    node
}

fn click(window: &MainWindow, position: LogicalPosition) {
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        window.window().dispatch_event(event);
    }
}

#[test]
fn every_kind_fits_in_its_popover() {
    let month: &[&str] = &["Previous month", "Next month"];
    let year: &[&str] = &["Previous year", "Next year", "Jan", "Dec"];
    let time: &[&str] = &["Hour", "Minute"];
    for (kind, parts) in [
        (PickerKind::Date, vec![month]),
        (PickerKind::Week, vec![month]),
        (PickerKind::Month, vec![year]),
        (PickerKind::Time, vec![time]),
        (PickerKind::DatetimeLocal, vec![month, time]),
    ] {
        let (window, popup) = window_with_picker(kind);
        for label in parts.concat().into_iter().chain(["Cancel", "Done"]) {
            let rect = part(&window, label).rect();
            assert!(
                popup.contains(&rect),
                "{kind:?}: {label} at {rect:?} is not inside {popup:?}"
            );
        }
        let below = popup.bottom() - part(&window, "Done").rect().bottom();
        assert!(
            (below - PADDING).abs() < 1.0,
            "{kind:?}: {below} px are left under the buttons"
        );
    }
}

#[test]
fn the_arrows_change_the_hour_and_the_minute() {
    let (window, _) = window_with_picker(PickerKind::Time);
    let answer = Rc::new(Cell::new((-1, -1)));
    window.on_controls_date_hour_changed({
        let answer = Rc::clone(&answer);
        move |hour| answer.set((hour, answer.get().1))
    });
    window.on_controls_date_minute_changed({
        let answer = Rc::clone(&answer);
        move |minute| answer.set((answer.get().0, minute))
    });
    let press = |label: &str, up: bool| {
        let field = part(&window, label).rect();
        let share = if up { 0.25 } else { 0.75 };
        click(
            &window,
            LogicalPosition::new(field.right() - 11.0, field.y + field.height * share),
        );
    };

    assert_eq!(part(&window, "Hour").value, "09");
    assert_eq!(part(&window, "Minute").value, "41");
    press("Hour", true);
    press("Minute", false);
    assert_eq!(answer.get(), (10, 40));

    // Past the last hour comes midnight, and before the first minute the last one.
    window.set_controls_date_hour(23);
    window.set_controls_date_minute(0);
    press("Hour", true);
    press("Minute", false);
    assert_eq!(answer.get(), (0, 59));
}

#[test]
fn a_month_is_picked_by_its_name() {
    let (window, _) = window_with_picker(PickerKind::Month);
    let picked = Rc::new(Cell::new(-1));
    window.on_controls_date_day_picked({
        let picked = Rc::clone(&picked);
        move |index| picked.set(index)
    });

    part(&window, "May").press();
    assert_eq!(picked.get(), 4);
}
