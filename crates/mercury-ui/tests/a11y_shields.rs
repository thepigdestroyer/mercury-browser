// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The protections panel, read the way an assistive technology reads it (protections-ui): the
//! shield in the address bar and, once opened, the panel's controls found by role and label,
//! each pressed through its default action, the reading order frozen in
//! `tests/a11y-snapshots/shields-panel.txt`.
//!
//! `cargo test --release -p mercury-ui --features test-support --test a11y_shields`;
//! bless the golden file with `MERCURY_A11Y_BLESS=1` in front of it.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::a11y::{
    self, assert_bounds, assert_labelled, assert_snapshot, control, reading_order, subtree,
    window_size,
};
use i_slint_backend_testing::AccessibleRole as Role;
use mercury_ui::{
    BrowserTab, ChromePalette, ChromeTheme, MainWindow, ShieldCategoryRow, ShieldHostRow,
    ShieldsView, TabAudioState,
};
use slint::{ComponentHandle, Image, ModelRc, VecModel};

const WIDTH: f32 = 1180.0;
const HEIGHT: f32 = 760.0;

type Log = Rc<RefCell<Vec<String>>>;

macro_rules! record {
    ($window:expr, $log:expr, $on:ident, || $text:expr) => {{
        let log = Rc::clone(&$log);
        $window.$on(move || log.borrow_mut().push($text.to_string()));
    }};
    ($window:expr, $log:expr, $on:ident, |$($arg:ident),+| $text:expr) => {{
        let log = Rc::clone(&$log);
        $window.$on(move |$($arg),+| log.borrow_mut().push($text));
    }};
}

fn window() -> (MainWindow, Log) {
    a11y::init();
    let window = MainWindow::new().unwrap();
    window
        .global::<ChromePalette>()
        .set_theme(ChromeTheme::Light);
    window.set_tabs(ModelRc::new(VecModel::from(vec![BrowserTab {
        title: "Example".into(),
        icon: Image::default(),
        has_icon: false,
        active: true,
        loading: false,
        id: 1,
        pinned: false,
        url: "https://example.com/".into(),
        audio: TabAudioState::Silent,
        ..Default::default()
    }])));
    window.set_is_new_tab(false);
    window.set_web_view_visible(true);
    window.set_address("https://example.com/".into());
    let log = Log::default();
    record!(window, log, on_shields_toggled, |on| format!(
        "shields {on}"
    ));
    record!(window, log, on_shields_level_chosen, |index| format!(
        "level {index}"
    ));
    record!(
        window,
        log,
        on_shields_category_toggled,
        |index, on| format!("category {index} {on}")
    );
    record!(window, log, on_shields_site_reset, || "reset".to_string());
    record!(window, log, on_shields_open_settings, || "settings"
        .to_string());
    a11y::open_window(&window, WIDTH, HEIGHT);
    (window, log)
}

/// The nine categories, as the desktop builds them, with the counts of one page.
fn categories() -> Vec<ShieldCategoryRow> {
    [
        ("ads_and_trackers", "Ads and trackers"),
        ("social_trackers", "Social trackers"),
        ("cross_site_cookies", "Cross-site cookies"),
        ("fingerprinting", "Fingerprinting protection"),
        ("cryptominers", "Cryptominers"),
        ("cookie_banners", "Cookie banners"),
        ("bounce_tracking", "Bounce tracking"),
        ("url_cleaning", "Tracking parameters"),
        ("local_network", "Local network"),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (id, name))| ShieldCategoryRow {
        id: id.into(),
        name: name.into(),
        state: if index == 2 { "Off" } else { "Standard" }.into(),
        active: index != 2,
        count: i32::try_from(index).unwrap_or(0) * 2,
        overridden: index == 2,
    })
    .collect()
}

/// Fifty blocked hosts: the panel must scroll, not grow past the window.
fn hosts() -> Vec<ShieldHostRow> {
    (0..50)
        .map(|index| ShieldHostRow {
            host: if index == 0 {
                "ads.example".into()
            } else {
                format!("tracker-{index}.example").into()
            },
            category: "Ads and trackers".into(),
            count: index + 1,
        })
        .collect()
}

fn shields() -> ShieldsView {
    ShieldsView {
        available: true,
        site: "example.com".into(),
        shields_down: false,
        level_index: 0,
        blocked: 7,
        week: 42,
        has_exception: true,
        categories: ModelRc::new(VecModel::from(categories())),
        hosts: ModelRc::new(VecModel::from(hosts())),
    }
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn the_shield_names_what_it_blocks() {
    let (window, _) = window();
    window.set_shields_view(shields());
    let nodes = reading_order(&window);
    let shield = common::a11y::node_in(&nodes, Role::Button, "Protections, 7 blocked");
    assert!(shield.rect().width > 0.0);
}

#[test]
fn the_panel_reads_as_a_group_with_every_control_named() {
    let (window, _) = window();
    window.set_shields_view(shields());
    window.invoke_show_shields();
    let nodes = subtree(&control(&window, Role::Groupbox, "Protections"));
    assert_labelled(&nodes, "the protections panel");
    assert_bounds(&nodes, window_size(&window));
    assert_snapshot("shields-panel", &nodes);

    // Every control, by role and label.
    common::a11y::node_in(&nodes, Role::Checkbox, "Protections on this site");
    for level in ["Standard", "Strict", "Custom"] {
        common::a11y::node_in(&nodes, Role::RadioButton, level);
    }
    common::a11y::node_in(&nodes, Role::Checkbox, "Ads and trackers");
    common::a11y::node_in(
        &nodes,
        Role::Checkbox,
        "Cross-site cookies (set for this site)",
    );
    common::a11y::node_in(&nodes, Role::Button, "Reset this site");
    common::a11y::node_in(&nodes, Role::Button, "Settings…");
}

#[test]
fn a_full_panel_scrolls_and_keeps_its_actions_reachable() {
    let (window, _) = window();
    window.set_shields_view(shields());
    window.invoke_show_shields();

    let nodes = subtree(&control(&window, Role::Groupbox, "Protections"));
    a11y::assert_labelled(&nodes, "the full protections panel");
    // Nine categories and fifty hosts fit a 760 px window only by scrolling: everything the
    // assistive technology is given must still be inside it, and the actions stay at the bottom.
    assert_bounds(&nodes, window_size(&window));
    common::a11y::node_in(&nodes, Role::Button, "Reset this site");
    common::a11y::node_in(&nodes, Role::Button, "Settings…");
    assert!(
        nodes
            .iter()
            .all(|node| !node.label.contains("tracker-49.example")),
        "the last host is below the fold before scrolling"
    );

    // Scrolling the panel brings the hosts list into the tree (and takes the header out).
    let panel = common::a11y::node_in(&nodes, Role::Groupbox, "Protections").rect();
    let position = slint::LogicalPosition::new(panel.x + panel.width / 2.0, panel.y + 200.0);
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y: -2_000.0,
        });
    let scrolled = subtree(&control(&window, Role::Groupbox, "Protections"));
    assert_bounds(&scrolled, window_size(&window));
    assert!(
        scrolled
            .iter()
            .any(|node| node.label.contains("tracker-40.example")),
        "a late host is reachable after the scroll"
    );
    assert!(
        scrolled.iter().all(|node| node.label != "example.com"),
        "the header scrolled out"
    );
    // The actions did not scroll away.
    common::a11y::node_in(&scrolled, Role::Button, "Settings…");
}

#[test]
fn the_panel_controls_do_what_a_click_does() {
    let (window, log) = window();
    window.set_shields_view(shields());
    window.invoke_show_shields();

    control(&window, Role::Checkbox, "Protections on this site").invoke_accessible_default_action();
    assert_eq!(take(&log), ["shields false"]);

    control(&window, Role::RadioButton, "Strict").invoke_accessible_default_action();
    assert_eq!(take(&log), ["level 1"]);

    control(&window, Role::Checkbox, "Ads and trackers").invoke_accessible_default_action();
    assert_eq!(take(&log), ["category 0 false"]);

    control(&window, Role::Button, "Reset this site").invoke_accessible_default_action();
    assert_eq!(take(&log), ["reset"]);

    control(&window, Role::Button, "Settings…").invoke_accessible_default_action();
    assert_eq!(take(&log), ["settings"]);
}

#[test]
fn a_shields_down_panel_says_so() {
    let (window, _) = window();
    let mut view = shields();
    view.shields_down = true;
    view.has_exception = false;
    window.set_shields_view(view);
    window.invoke_show_shields();
    let nodes = subtree(&control(&window, Role::Groupbox, "Protections"));
    let toggle = common::a11y::node_in(&nodes, Role::Checkbox, "Protections on this site");
    assert_eq!(toggle.checked, Some(false));
    assert!(
        nodes.iter().all(|node| node.label != "Reset this site"),
        "no reset without an exception"
    );
}
