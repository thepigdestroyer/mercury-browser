// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The tab pill's clicks and keys: what each of them asks the app to do.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::a11y::{self, Node, Rect, node_in, reading_order};
use i_slint_backend_testing::AccessibleRole as Role;
use mercury_ui::tab_pill::{Chosen, Group, LOOSE, Menu, Rows, Tab, TabPill};
use mercury_ui::{PillBridge, PillPanel, TabPillPreview};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, SharedString};

const WIDTH: f32 = 1000.0;
const HEIGHT: f32 = 640.0;

struct Pill {
    window: TabPillPreview,
    pill: TabPill,
    asked: Rc<RefCell<Vec<String>>>,
}

fn rows() -> Rows {
    let group = |id, name: &str, colour: &str| Group {
        id,
        name: name.to_owned(),
        colour: colour.to_owned(),
        key: name.chars().next(),
    };
    let tab = |id, group, title: &str| Tab {
        id,
        group,
        title: title.to_owned(),
        host: "example.com".to_owned(),
        active: id == 2,
        ..Tab::default()
    };
    Rows {
        groups: vec![group(1, "Work", "brown"), group(2, "Research", "slate")],
        tabs: vec![
            tab(1, 1, "Inbox"),
            tab(2, 2, "Mercury"),
            tab(3, 2, "Venus"),
            tab(4, LOOSE, "Weather"),
        ],
        dark: false,
        scale: 1.0,
    }
}

impl Pill {
    fn new() -> Pill {
        a11y::init();
        let window = TabPillPreview::new().unwrap();
        let bridge = window.global::<PillBridge>();
        bridge.set_reduce_motion(true);
        let pill = TabPill::install(&bridge);
        pill.set_rows(&bridge, rows());

        let asked: Rc<RefCell<Vec<String>>> = Rc::default();
        let log = |what: &'static str| {
            let asked = asked.clone();
            move |id: i32| asked.borrow_mut().push(format!("{what} {id}"))
        };
        bridge.on_planet_activated(log("planet"));
        bridge.on_planet_menu(log("planet menu"));
        bridge.on_planet_step(log("step"));
        bridge.on_tab_activated(log("tab"));
        bridge.on_tab_closed(log("close"));
        bridge.on_tab_menu(log("tab menu"));
        bridge.on_swatch_chosen(log("swatch"));
        let sink = asked.clone();
        bridge.on_new_tab(move || sink.borrow_mut().push("new tab".to_owned()));
        let sink = asked.clone();
        bridge.on_action(move |command, target| {
            sink.borrow_mut().push(format!("{command:?} {target}"));
        });
        let sink = asked.clone();
        bridge.on_renamed(move |name| sink.borrow_mut().push(format!("name {name}")));
        let sink = asked.clone();
        bridge.on_dismissed(move || sink.borrow_mut().push("dismissed".to_owned()));

        a11y::open_window(&window, WIDTH, HEIGHT);
        Pill {
            window,
            pill,
            asked,
        }
    }

    fn with_tabs() -> Pill {
        let pill = Pill::new();
        pill.pill.open_tabs(&pill.bridge());
        pill
    }

    fn with_menu(menu: Menu) -> Pill {
        let pill = Pill::new();
        pill.pill.open_menu(&pill.bridge(), menu);
        pill
    }

    fn bridge(&self) -> PillBridge<'_> {
        self.window.global::<PillBridge>()
    }

    fn nodes(&self) -> Vec<Node> {
        // Runs the change handlers, as the event loop does before it draws.
        slint::platform::update_timers_and_animations();
        reading_order(&self.window)
    }

    fn rect(&self, role: Role, label: &str) -> Rect {
        node_in(&self.nodes(), role, label).rect()
    }

    fn asked(&self) -> Vec<String> {
        self.asked.take()
    }

    fn point_at(&self, x: f32, y: f32) {
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerMoved {
                position: LogicalPosition::new(x, y),
            });
    }

    fn click(&self, on: Rect, button: PointerEventButton) {
        let (x, y) = (on.x + on.width / 2.0, on.y + on.height / 2.0);
        let position = LogicalPosition::new(x, y);
        self.point_at(x, y);
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    }

    fn keys<K: Into<SharedString>>(&self, keys: impl IntoIterator<Item = K>) {
        for key in keys {
            let text: SharedString = key.into();
            self.window
                .window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            self.window
                .window()
                .dispatch_event(WindowEvent::KeyReleased { text });
        }
    }
}

const RESEARCH: &str = "Research, 2 tabs";
const WORK: &str = "Work, 1 tab";
const MERCURY: &str = "Mercury, example.com";
const VENUS: &str = "Venus, example.com";

#[test]
fn each_planet_is_a_tab_and_the_current_groups_is_selected() {
    let pill = Pill::new();
    let nodes = pill.nodes();
    let planets: Vec<_> = nodes
        .iter()
        .filter(|node| node.role == Role::Tab)
        .map(|node| (node.label.as_str(), node.selected))
        .collect();
    assert_eq!(
        planets,
        [
            (WORK, Some(false)),
            (RESEARCH, Some(true)),
            ("Tabs, 1 tab", Some(false))
        ]
    );
    a11y::assert_labelled(&nodes, "the closed pill");
    a11y::assert_bounds(&nodes, (WIDTH, HEIGHT));
}

#[test]
fn a_click_and_a_right_click_on_a_planet_name_its_group() {
    let pill = Pill::new();
    pill.click(pill.rect(Role::Tab, WORK), PointerEventButton::Left);
    pill.click(pill.rect(Role::Tab, WORK), PointerEventButton::Right);
    pill.click(
        pill.rect(Role::Tab, "Tabs, 1 tab"),
        PointerEventButton::Left,
    );
    assert_eq!(pill.asked(), ["planet 1", "planet menu 1", "planet -1"]);
}

#[test]
fn only_the_planet_that_is_pointed_at_shows_its_name() {
    let pill = Pill::new();
    let shown = || pill.window.get_tip_shown();
    let work = pill.rect(Role::Tab, WORK);
    pill.point_at(work.x + work.width / 2.0, work.y + work.height / 2.0);
    pill.nodes();
    assert!(shown());

    // The planets are made again under the pointer, which then leaves the bar.
    pill.pill.set_rows(&pill.bridge(), Rows::default());
    pill.pill.set_rows(&pill.bridge(), rows());
    pill.point_at(10.0, 10.0);
    pill.nodes();
    assert!(!shown(), "the pointer left the bar");

    let research = pill.rect(Role::Tab, RESEARCH);
    pill.point_at(research.x + 30.0, research.y + research.height / 2.0);
    pill.nodes();
    assert!(!shown(), "the current planet has its name beside it");

    pill.point_at(work.x + work.width / 2.0, work.y + work.height / 2.0);
    pill.pill.open_tabs(&pill.bridge());
    pill.nodes();
    assert!(!shown(), "the open list is in its place");
}

#[test]
fn a_crowded_bar_keeps_the_current_planet_in_view() {
    let pill = Pill::new();
    let crowded = |current: i32| Rows {
        groups: (1..=30)
            .map(|id| Group {
                id,
                name: format!("Group {id}"),
                colour: "teal".to_owned(),
                key: None,
            })
            .collect(),
        tabs: (1..=30)
            .map(|id| Tab {
                id,
                group: id,
                title: format!("Page {id}"),
                active: id == current,
                ..Tab::default()
            })
            .collect(),
        ..rows()
    };
    for current in [1, 2, 15, 29, 30] {
        pill.pill.set_rows(&pill.bridge(), crowded(current));
        let nodes = pill.nodes();
        let bar = node_in(&nodes, Role::TabList, "Tab groups").rect();
        let planet = node_in(&nodes, Role::Tab, &format!("Group {current}, 1 tab")).rect();
        assert!(
            bar.x + 12.0 <= planet.x && planet.right() <= bar.right() - 12.0,
            "group {current} at {planet:?} in {bar:?}"
        );
        assert!(bar.width < WIDTH - 20.0, "{bar:?}");
    }
}

#[test]
fn the_open_list_has_the_groups_tabs_and_a_way_to_make_one() {
    let pill = Pill::with_tabs();
    let nodes = pill.nodes();
    let buttons: Vec<_> = nodes
        .iter()
        .filter(|node| node.role == Role::Button)
        .map(|node| node.label.as_str())
        .collect();
    assert_eq!(buttons, [MERCURY, VENUS, "New tab in Research"]);
    a11y::assert_labelled(&nodes, "the open list");
    a11y::assert_bounds(&nodes, (WIDTH, HEIGHT));

    pill.click(pill.rect(Role::Button, VENUS), PointerEventButton::Left);
    pill.click(pill.rect(Role::Button, VENUS), PointerEventButton::Right);
    pill.click(pill.rect(Role::Button, VENUS), PointerEventButton::Middle);
    let new = pill.rect(Role::Button, "New tab in Research");
    pill.click(new, PointerEventButton::Left);
    assert_eq!(pill.asked(), ["tab 3", "tab menu 3", "close 3", "new tab"]);
}

#[test]
fn a_row_that_is_pointed_at_can_be_closed() {
    let pill = Pill::with_tabs();
    let row = pill.rect(Role::Button, VENUS);
    pill.point_at(row.x + 60.0, row.y + 20.0);
    let close = pill.rect(Role::Button, "Close tab");
    assert!(row.contains(&close), "{close:?} in {row:?}");
    pill.click(close, PointerEventButton::Left);
    assert_eq!(pill.asked(), ["close 3"]);
}

#[test]
fn the_arrow_keys_walk_the_list_from_the_current_tab() {
    let pill = Pill::with_tabs();
    pill.keys([Key::DownArrow, Key::Return]);
    assert_eq!(pill.asked(), ["tab 3"]);

    let pill = Pill::with_tabs();
    pill.keys([Key::UpArrow, Key::Return]);
    assert_eq!(pill.asked(), ["new tab"], "the ends of the list meet");

    let pill = Pill::with_tabs();
    pill.keys([Key::LeftArrow, Key::RightArrow]);
    assert_eq!(pill.asked(), ["step -1", "step 1"]);
}

#[test]
fn escape_closes_the_list_and_gives_the_keyboard_back() {
    let pill = Pill::with_tabs();
    pill.keys([Key::Escape]);
    assert_eq!(pill.bridge().get_panel(), PillPanel::Closed);
    assert_eq!(pill.asked(), ["dismissed"]);
    pill.keys([Key::DownArrow, Key::Return]);
    assert_eq!(pill.asked(), [""; 0], "a closed list hears no keys");
}

#[test]
fn a_click_beside_the_list_closes_it() {
    let pill = Pill::with_tabs();
    pill.click(Rect::new(20.0, 20.0, 2.0, 2.0), PointerEventButton::Left);
    assert_eq!(pill.bridge().get_panel(), PillPanel::Closed);
    assert_eq!(pill.asked(), ["dismissed"]);
}

#[test]
fn the_option_keys_show_the_list_without_taking_the_keyboard() {
    let pill = Pill::new();
    let chosen = |group| Chosen { group, tab: None };
    pill.pill.show_keys(&pill.bridge(), Some(chosen(None)));
    assert_eq!(pill.bridge().get_panel(), PillPanel::Tabs);
    pill.keys([Key::DownArrow, Key::Return]);
    assert_eq!(pill.asked(), [""; 0]);

    pill.pill.show_keys(&pill.bridge(), Some(chosen(Some(1))));
    let nodes = pill.nodes();
    node_in(&nodes, Role::Button, "Inbox, example.com");
    assert_eq!(node_in(&nodes, Role::Tab, WORK).selected, Some(true));

    pill.pill.show_keys(&pill.bridge(), None);
    assert_eq!(pill.bridge().get_panel(), PillPanel::Closed);
    assert_eq!(pill.asked(), [""; 0], "the page never lost the keyboard");
    let nodes = pill.nodes();
    assert_eq!(node_in(&nodes, Role::Tab, RESEARCH).selected, Some(true));
}

#[test]
fn a_list_that_was_open_stays_open_after_the_option_keys() {
    let pill = Pill::with_tabs();
    let bridge = pill.bridge();
    pill.pill.show_keys(&bridge, Some(Chosen::default()));
    pill.pill.show_keys(&bridge, None);
    assert_eq!(bridge.get_panel(), PillPanel::Tabs);
}

#[test]
fn a_groups_menu_renames_and_recolours_it() {
    let pill = Pill::with_menu(Menu::Group(2));
    let nodes = pill.nodes();
    assert_eq!(
        node_in(&nodes, Role::TextInput, "Group name").value,
        "Research"
    );
    let chosen: Vec<_> = nodes
        .iter()
        .filter(|node| node.checked == Some(true))
        .map(|node| node.label.as_str())
        .collect();
    assert_eq!(chosen, ["Slate"]);
    a11y::assert_labelled(&nodes, "a group's menu");
    a11y::assert_bounds(&nodes, (WIDTH, HEIGHT));

    // The name is selected, so typing replaces it.
    pill.keys(["M", "o"]);
    assert_eq!(pill.asked(), ["name M", "name Mo"]);
    pill.click(pill.rect(Role::Button, "Blue"), PointerEventButton::Left);
    let close = pill.rect(Role::Button, "Close group and 2 tabs");
    pill.click(close, PointerEventButton::Left);
    assert_eq!(pill.asked(), ["swatch 0", "CloseGroup -1"]);
}

#[test]
fn return_in_the_name_field_is_done() {
    let pill = Pill::with_menu(Menu::Group(2));
    pill.keys([Key::Return]);
    assert_eq!(pill.bridge().get_panel(), PillPanel::Closed);
    assert_eq!(pill.asked(), ["dismissed"]);
}

#[test]
fn the_arrow_keys_leave_the_name_field_for_the_menu() {
    let pill = Pill::with_menu(Menu::Group(2));
    pill.keys([Key::DownArrow, Key::Return]);
    assert_eq!(pill.asked(), ["Ungroup -1"]);

    let pill = Pill::with_menu(Menu::Group(2));
    pill.keys([Key::Escape]);
    assert_eq!(pill.bridge().get_panel(), PillPanel::Closed);
}

#[test]
fn a_tabs_menu_works_with_the_keys() {
    let pill = Pill::with_menu(Menu::Tab(3));
    pill.keys([Key::DownArrow, Key::DownArrow, Key::Return]);
    assert_eq!(pill.asked(), ["MoveToGroup 1"]);
    a11y::assert_labelled(&pill.nodes(), "a tab's menu");
}

#[test]
fn the_bar_is_small_while_the_page_is_used_and_grows_when_pointed_at() {
    let pill = Pill::new();
    let full = pill.rect(Role::TabList, "Tab groups");
    pill.bridge().set_resting(true);
    let small = pill.rect(Role::TabList, "Tab groups");
    assert!((small.height - full.height / 2.0).abs() < 0.5, "{small:?}");
    assert!(small.bottom() > full.bottom(), "it moves to the edge");

    pill.point_at(small.x + small.width / 2.0, small.y + small.height / 2.0);
    assert!(pill.rect(Role::TabList, "Tab groups").same_as(&full));
    pill.point_at(10.0, 10.0);
    assert!(pill.rect(Role::TabList, "Tab groups").same_as(&small));

    pill.pill.open_tabs(&pill.bridge());
    assert!(pill.rect(Role::TabList, "Tab groups").same_as(&full));
}
