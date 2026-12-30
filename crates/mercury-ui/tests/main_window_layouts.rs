// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The main window's two trees (layout-switch plan, task 5): the tab row, the toolbar, the address
//! field, the page area and the tab pill over it, for the Mercury and the Classic layout. Rust
//! pushes the layout through the `MainWindow` properties (`push_plan` in the desktop app); these
//! tests set the same properties directly.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use common::a11y::{self, Rect, TOLERANCE, node_in, reading_order};
use i_slint_backend_testing::AccessibleRole as Role;
use mercury_appearance::Metrics;
use mercury_ui::tab_pill::{Group, LOOSE, Rows, Tab, TabPill};
use mercury_ui::{Look, MainWindow, PillBridge, PillPanel, WindowLayout, apply_look};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

const WIDTH: f32 = 1180.0;
const HEIGHT: f32 = 760.0;

/// A window with the layout sizes preset (tab row 46, toolbar 52) shown at `width` x `height`.
fn layout_window(width: f32, height: f32) -> MainWindow {
    a11y::init();
    let window = MainWindow::new().unwrap();
    apply_look(&window, &Look::hermes_roomy().with_metrics(Metrics::LAYOUT));
    a11y::open_window(&window, width, height);
    window
}

/// The Mercury tree: no tab row, the tab pill over the page.
fn show_mercury(window: &MainWindow) {
    window.set_layout(WindowLayout::Mercury);
    window.set_tab_row_shown(false);
    window.set_pill_shown(true);
    window.set_window_controls_inset(0.0);
    window.set_bookmarks_bar_shown(false);
}

/// The Classic tree: the tab row above the toolbar, no pill.
fn show_classic(window: &MainWindow) {
    window.set_layout(WindowLayout::Classic);
    window.set_tab_row_shown(true);
    window.set_pill_shown(false);
    window.set_window_controls_inset(0.0);
    window.set_bookmarks_bar_shown(false);
}

/// The pill with `groups` groups of one tab each and a loose tab, which is the current one.
fn fill(window: &MainWindow, groups: i32) -> TabPill {
    let bridge = window.global::<PillBridge>();
    bridge.set_reduce_motion(true);
    let pill = TabPill::install(&bridge);
    let tab = |id, group| Tab {
        id,
        group,
        title: format!("Page {id}"),
        host: "example.com".to_owned(),
        active: group == LOOSE,
        ..Tab::default()
    };
    let rows = Rows {
        groups: (1..=groups)
            .map(|id| Group {
                id,
                name: format!("Group {id}"),
                colour: "brown".to_owned(),
                key: None,
            })
            .collect(),
        tabs: (1..=groups)
            .map(|id| tab(id, id))
            .chain([tab(groups + 1, LOOSE)])
            .collect(),
        dark: false,
        scale: 1.0,
    };
    pill.set_rows(&bridge, rows);
    pill
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= TOLERANCE
}

fn rect(window: &MainWindow, role: Role, label: &str) -> Rect {
    node_in(&reading_order(window), role, label).rect()
}

#[test]
fn mercury_has_one_row_of_52() {
    let window = layout_window(WIDTH, HEIGHT);
    show_mercury(&window);
    let page_y = window.get_controls_page_y();
    assert!(
        close(page_y, 52.0),
        "Mercury has one toolbar row of 52 px above the page, not {page_y}"
    );
}

#[test]
fn classic_has_46_plus_52() {
    let window = layout_window(WIDTH, HEIGHT);
    show_classic(&window);
    let page_y = window.get_controls_page_y();
    assert!(
        close(page_y, 98.0),
        "Classic has the 46 px tab row and the 52 px toolbar above the page, not {page_y}"
    );
}

#[test]
fn the_pill_takes_no_room_from_the_page() {
    let window = layout_window(800.0, 600.0);
    show_mercury(&window);
    let _pill = fill(&window, 3);

    let with = window.get_web_view_height();
    assert!(close(with, 600.0 - 52.0), "with the pill: {with}");
    window.set_pill_shown(false);
    let without = window.get_web_view_height();
    assert!(close(without, 600.0 - 52.0), "without it: {without}");

    window.set_pill_shown(true);
    window.set_chrome_hidden(true);
    let hidden = window.get_web_view_height();
    assert!(close(hidden, 600.0), "chrome hidden: {hidden}");
    assert!(
        reading_order(&window)
            .iter()
            .all(|node| node.label != "Tab groups"),
        "the pill goes with the rest of the chrome"
    );
}

#[test]
fn an_unpushed_window_is_roomy_classic() {
    a11y::init();
    let window = MainWindow::new().unwrap();
    window.set_bookmarks_bar_shown(false);
    a11y::open_window(&window, WIDTH, HEIGHT);
    let page_y = window.get_controls_page_y();
    assert!(
        close(page_y, 108.0),
        "a window nobody pushed to is the roomy Classic tree: 48 + 60, not {page_y}"
    );
}

#[test]
fn the_inset_moves_the_first_control_by_exactly_the_inset() {
    let window = layout_window(WIDTH, HEIGHT);

    show_mercury(&window);
    let before = rect(&window, Role::Button, "Back").x;
    window.set_window_controls_inset(78.0);
    let after = rect(&window, Role::Button, "Back").x;
    assert!(
        close(after - before, 78.0),
        "Mercury: the toolbar pads its left edge by the inset; Back moved {}",
        after - before
    );

    show_classic(&window);
    let before = rect(&window, Role::TabList, "Tabs").x;
    window.set_window_controls_inset(78.0);
    let after = rect(&window, Role::TabList, "Tabs").x;
    assert!(
        close(after - before, 78.0),
        "Classic: the tab row pads its left edge by the inset; the strip moved {}",
        after - before
    );
}

#[test]
fn the_address_field_keeps_its_ids_across_layouts() {
    let window = layout_window(WIDTH, HEIGHT);
    show_classic(&window);
    window.invoke_focus_address_bar();
    window.set_address("example.com".into());
    assert!(
        window.get_address_has_focus(),
        "the address field has focus"
    );

    show_mercury(&window);
    assert_eq!(
        window.get_address().as_str(),
        "example.com",
        "the typed text stays"
    );
    assert!(
        window.get_address_has_focus(),
        "the same address field keeps the focus across the layout change"
    );

    show_classic(&window);
    assert_eq!(
        window.get_address().as_str(),
        "example.com",
        "and back again"
    );
    assert!(window.get_address_has_focus());
}

#[test]
fn the_address_field_stays_between_240_and_640_in_mercury() {
    let window = layout_window(600.0, HEIGHT);
    show_mercury(&window);
    for width in [600.0, 1180.0, 3440.0] {
        a11y::open_window(&window, width, HEIGHT);
        let address = rect(&window, Role::Search, "Address bar").width;
        assert!(
            (240.0 - TOLERANCE..=640.0 + TOLERANCE).contains(&address),
            "at {width} px the address field is {address} px wide"
        );
        if width == 3440.0 {
            assert!(close(address, 640.0), "the widest window caps it at 640 px");
        }
    }
}

fn point_at(window: &MainWindow, x: f32, y: f32) {
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
}

fn click(window: &MainWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    point_at(window, x, y);
    window
        .window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
}

/// The pointer moves that reached the page.
type Moves = Rc<RefCell<Vec<(f32, f32)>>>;

/// The Mercury window with a page in it, and every pointer move that reached the page.
fn page_window() -> (MainWindow, Moves) {
    let window = layout_window(WIDTH, HEIGHT);
    show_mercury(&window);
    window.set_is_new_tab(false);
    window.set_web_view_visible(true);
    let received = Moves::default();
    let sink = received.clone();
    window.on_web_view_pointer_moved(move |x, y| sink.borrow_mut().push((x, y)));
    (window, received)
}

#[test]
fn the_pointer_reaches_the_page_everywhere_beside_the_pill() {
    let (window, received) = page_window();
    let _pill = fill(&window, 3);
    let top = window.get_controls_page_y();
    let height = window.get_web_view_height();
    let bar = rect(&window, Role::TabList, "Tab groups");

    let mut expected = Vec::new();
    for i in 0..20 {
        for j in 0..20 {
            let x = WIDTH * (i as f32 + 0.5) / 20.0;
            let y = top + height * (j as f32 + 0.5) / 20.0;
            let near = x > bar.x - 10.0
                && x < bar.right() + 10.0
                && y > bar.y - 10.0
                && y < bar.bottom() + 10.0;
            if !near {
                point_at(&window, x, y);
                expected.push((x, y - top));
            }
        }
    }

    assert!(expected.len() > 350, "the grid samples the page");
    let received = received.borrow();
    for (x, y) in expected {
        assert!(
            received
                .iter()
                .any(|(rx, ry)| (rx - x).abs() <= 0.5 && (ry - y).abs() <= 0.5),
            "the pointer at ({x}, {y}) of the page did not reach the page"
        );
    }
}

#[test]
fn a_click_beside_the_open_list_closes_it_and_stays_out_of_the_page() {
    let (window, _) = page_window();
    let pill = fill(&window, 3);
    let bridge = window.global::<PillBridge>();
    let presses = Rc::new(Cell::new(0));
    let seen = presses.clone();
    window.on_web_view_pointer_button(move |_, _, _, _| seen.set(seen.get() + 1));
    pill.open_tabs(&bridge);
    slint::platform::update_timers_and_animations();

    click(&window, 60.0, 300.0);
    assert_eq!(bridge.get_panel(), PillPanel::Closed);
    assert_eq!(presses.get(), 0, "the click only closes the list");

    click(&window, 60.0, 300.0);
    assert!(presses.get() > 0, "the page has the pointer again");
}

#[test]
fn the_pill_floats_over_the_foot_of_the_page() {
    let (window, _) = page_window();
    let _pill = fill(&window, 3);
    let bar = rect(&window, Role::TabList, "Tab groups");
    let page = Rect::new(
        0.0,
        window.get_controls_page_y(),
        window.get_web_view_width(),
        window.get_web_view_height(),
    );
    assert!(page.contains(&bar), "{bar:?} in {page:?}");
    assert!(close(HEIGHT - bar.bottom(), 24.0), "{bar:?}");
    assert!(close(bar.x, WIDTH - bar.right()), "centred: {bar:?}");
}

#[test]
fn narrow_600_keeps_every_row_inside_the_window() {
    let window_rect = Rect::new(0.0, 0.0, 600.0, HEIGHT);

    let window = layout_window(600.0, HEIGHT);
    show_mercury(&window);
    let _pill = fill(&window, 14);
    let toolbar = rect(&window, Role::Navigation, "Toolbar");
    assert!(
        window_rect.contains(&toolbar),
        "Mercury toolbar {toolbar:?}"
    );
    let bar = rect(&window, Role::TabList, "Tab groups");
    assert!(window_rect.contains(&bar), "Mercury tab pill {bar:?}");

    show_classic(&window);
    let toolbar = rect(&window, Role::Navigation, "Toolbar");
    assert!(
        window_rect.contains(&toolbar),
        "Classic toolbar {toolbar:?}"
    );
    let strip = rect(&window, Role::TabList, "Tabs");
    assert!(window_rect.contains(&strip), "Classic tab row {strip:?}");
}
