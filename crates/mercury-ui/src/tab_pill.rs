// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The rows of the tab pill (`ui/groups/pill.slint`): a planet for each tab group, the current
//! group's tabs, and the menus of a group and of a tab.

mod planets;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mercury_appearance::group_colour::PRESETS;
use slint::{Color, Image, Model, ModelRc, VecModel};

use crate::{PillAction, PillBridge, PillCommand, PillPanel, PillPlanet, PillSwatch, PillTab};
use planets::{Pictures, Place};

/// The id of the planet that stands for the tabs that are in no group.
pub const LOOSE: i32 = -1;
const LOOSE_NAME: &str = "Tabs";
const LOOSE_COLOUR: &str = "slate";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub id: i32,
    pub name: String,
    /// By its stored name: a preset's id or `#rrggbb`.
    pub colour: String,
    /// The letter that goes to the group while ⌥ is held.
    pub key: Option<char>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    pub id: i32,
    /// [`LOOSE`] for a tab that is in no group.
    pub group: i32,
    pub title: String,
    pub host: String,
    pub favicon: Option<Image>,
    pub active: bool,
    pub loading: bool,
    pub audible: bool,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    pub groups: Vec<Group>,
    pub tabs: Vec<Tab>,
    pub dark: bool,
    /// Device pixels per logical pixel.
    pub scale: f32,
}

/// What a menu is about: a group (or the [`LOOSE`] tabs), or a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Group(i32),
    Tab(i32),
}

/// What the groups' keys have chosen so far while ⌥ is held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    pub group: Option<i32>,
    /// The digit of a tab in the group, from 1.
    pub tab: Option<u8>,
}

impl Rows {
    /// The group of the current tab.
    pub fn current(&self) -> i32 {
        self.tabs
            .iter()
            .find(|tab| tab.active)
            .map_or(LOOSE, |tab| tab.group)
    }

    fn tabs_of(&self, group: i32) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(move |tab| tab.group == group)
    }

    /// The groups in their order, then the loose tabs if there are any.
    fn planet_ids(&self) -> Vec<i32> {
        let mut ids: Vec<i32> = self.groups.iter().map(|group| group.id).collect();
        if ids.is_empty() || self.tabs_of(LOOSE).next().is_some() {
            ids.push(LOOSE);
        }
        ids
    }

    fn name_and_colour(&self, id: i32) -> Option<(&str, &str)> {
        if id == LOOSE {
            return Some((LOOSE_NAME, LOOSE_COLOUR));
        }
        self.groups
            .iter()
            .find(|group| group.id == id)
            .map(|group| (group.name.as_str(), group.colour.as_str()))
    }

    fn planets(&self, shown: i32, keys: bool, pictures: &Pictures) -> Vec<PillPlanet> {
        self.planet_ids()
            .into_iter()
            .filter_map(|id| {
                let (name, colour) = self.name_and_colour(id)?;
                let audible = self.tabs_of(id).any(|tab| tab.audible && !tab.muted);
                let mut label = format!("{name}, {}", count(self.tabs_of(id).count()));
                if audible {
                    label.push_str(", playing sound");
                }
                Some(PillPlanet {
                    id,
                    name: name.into(),
                    picture: pictures.get(colour, self.dark, Place::Bar, self.scale),
                    small_picture: pictures.get(colour, self.dark, Place::SmallBar, self.scale),
                    size: planets::size(colour),
                    active: id == shown,
                    audible,
                    key: self
                        .key(id)
                        .filter(|_| keys)
                        .map(String::from)
                        .unwrap_or_default()
                        .into(),
                    label: label.into(),
                })
            })
            .collect()
    }

    fn key(&self, id: i32) -> Option<char> {
        self.groups.iter().find(|group| group.id == id)?.key
    }

    fn swatches(&self, group: i32, pictures: &Pictures) -> Vec<PillSwatch> {
        let chosen = self.name_and_colour(group).map(|(_, colour)| colour);
        (0..)
            .zip(&PRESETS)
            .map(|(id, preset)| PillSwatch {
                id,
                name: preset.name.into(),
                picture: pictures.get(preset.id, self.dark, Place::Swatch, self.scale),
                chosen: chosen == Some(preset.id),
            })
            .collect()
    }

    /// The heading and the lines of a menu, or `None` when what it was about is gone.
    fn menu(&self, menu: Menu, pictures: &Pictures) -> Option<(String, Vec<PillAction>)> {
        let line = |command, label: &str| PillAction {
            command,
            target: LOOSE,
            label: label.into(),
            ..PillAction::default()
        };
        match menu {
            Menu::Group(id) => {
                let (name, _) = self.name_and_colour(id)?;
                let tabs = self.tabs_of(id).count();
                if id == LOOSE {
                    let label = "Put these tabs in a new group";
                    return (tabs > 0)
                        .then(|| (name.to_owned(), vec![line(PillCommand::NewGroup, label)]));
                }
                let close = PillAction {
                    danger: true,
                    ..line(
                        PillCommand::CloseGroup,
                        &format!("Close group and {}", count(tabs)),
                    )
                };
                let actions = vec![line(PillCommand::Ungroup, "Ungroup tabs"), close];
                Some((name.to_owned(), actions))
            }
            Menu::Tab(id) => {
                let tab = self.tabs.iter().find(|tab| tab.id == id)?;
                let mut actions = vec![line(PillCommand::NewGroup, "New group with this tab")];
                for group in self.groups.iter().filter(|group| group.id != tab.group) {
                    actions.push(PillAction {
                        target: group.id,
                        picture: pictures.get(&group.colour, self.dark, Place::Line, self.scale),
                        ..line(PillCommand::MoveToGroup, &format!("Move to {}", group.name))
                    });
                }
                if let Some(group) = self.groups.iter().find(|group| group.id == tab.group) {
                    let label = format!("Remove from {}", group.name);
                    actions.push(line(PillCommand::LeaveGroup, &label));
                }
                actions.push(PillAction {
                    separator_before: true,
                    ..line(PillCommand::Duplicate, "Duplicate tab")
                });
                actions.push(line(PillCommand::CloseTab, "Close tab"));
                Some((title(tab).to_owned(), actions))
            }
        }
    }
}

fn count(tabs: usize) -> String {
    match tabs {
        1 => "1 tab".to_owned(),
        tabs => format!("{tabs} tabs"),
    }
}

fn title(tab: &Tab) -> &str {
    match (tab.title.trim(), tab.host.as_str()) {
        ("", "") => "New tab",
        ("", host) => host,
        (title, _) => title,
    }
}

fn row(tab: &Tab) -> PillTab {
    let title = title(tab);
    let host = tab.host.strip_prefix("www.").unwrap_or(&tab.host);
    let mut label = title.to_owned();
    if !host.is_empty() && host != title {
        label = format!("{label}, {host}");
    }
    for (is, what) in [
        (tab.loading, "loading"),
        (tab.muted, "muted"),
        (tab.audible && !tab.muted, "playing sound"),
    ] {
        if is {
            label = format!("{label}, {what}");
        }
    }
    let named_by = if host.is_empty() { title } else { host };
    PillTab {
        id: tab.id,
        title: title.into(),
        host: host.into(),
        favicon: tab.favicon.clone().unwrap_or_default(),
        letter: named_by
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default()
            .into(),
        shade: shade(named_by),
        active: tab.active,
        loading: tab.loading,
        audible: tab.audible,
        muted: tab.muted,
        key: slint::SharedString::default(),
        label: label.into(),
    }
}

/// A site's own colour behind its letter. White is easy to read on each of them.
fn shade(name: &str) -> Color {
    const SHADES: [u32; 8] = [
        0x1f_4e9c, 0x0d_4a73, 0x7a_3b9c, 0x9c_3b5b, 0x8a_4b14, 0x2f_6b3a, 0x0f_6a6a, 0x5b_5f6b,
    ];
    let sum = name.bytes().fold(7u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(byte.into())
    });
    Color::from_argb_encoded(0xff00_0000 | SHADES[sum as usize % SHADES.len()])
}

/// Makes `model` hold `rows` and touches only what differs, so that the bar's animations run on.
fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
    for (index, row) in rows.into_iter().enumerate() {
        match model.row_data(index) {
            Some(old) if old == row => {}
            Some(_) => model.set_row_data(index, row),
            None => model.push(row),
        }
    }
}

fn position(found: Option<usize>) -> i32 {
    found
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

#[derive(Default)]
pub struct TabPill {
    rows: RefCell<Rows>,
    menu: Cell<Option<Menu>>,
    /// What the open menu was called when it opened.
    name_before: RefCell<String>,
    keys: Cell<Option<Chosen>>,
    /// The keys opened the panel, so it closes with them.
    opened_by_keys: Cell<bool>,
    pictures: Pictures,
    planets: Rc<VecModel<PillPlanet>>,
    tabs: Rc<VecModel<PillTab>>,
    actions: Rc<VecModel<PillAction>>,
    swatches: Rc<VecModel<PillSwatch>>,
}

impl TabPill {
    pub fn install(bridge: &PillBridge<'_>) -> TabPill {
        let pill = TabPill::default();
        bridge.set_planets(ModelRc::from(Rc::clone(&pill.planets)));
        bridge.set_tabs(ModelRc::from(Rc::clone(&pill.tabs)));
        bridge.set_actions(ModelRc::from(Rc::clone(&pill.actions)));
        bridge.set_swatches(ModelRc::from(Rc::clone(&pill.swatches)));
        let keys = if cfg!(target_os = "macos") {
            "⌘T"
        } else {
            "Ctrl+T"
        };
        bridge.set_new_tab_keys(keys.into());
        pill
    }

    pub fn set_rows(&self, bridge: &PillBridge<'_>, rows: Rows) {
        if *self.rows.borrow() == rows {
            return;
        }
        *self.rows.borrow_mut() = rows;
        self.show(bridge);
        self.refresh_menu(bridge);
    }

    /// Shows the groups' keys and what they have chosen, or puts them away.
    pub fn show_keys(&self, bridge: &PillBridge<'_>, chosen: Option<Chosen>) {
        if self.keys.replace(chosen) == chosen {
            return;
        }
        bridge.set_peeking(chosen.is_some());
        if chosen.is_none() {
            if self.opened_by_keys.take() {
                bridge.set_panel(PillPanel::Closed);
            }
        } else if bridge.get_panel() == PillPanel::Closed {
            self.opened_by_keys.set(true);
            bridge.set_panel(PillPanel::Tabs);
        }
        self.show(bridge);
    }

    /// The bar and the list of tabs: the current group's, or the one that the keys have chosen.
    fn show(&self, bridge: &PillBridge<'_>) {
        let rows = self.rows.borrow();
        let keys = self.keys.get();
        let shown = keys
            .and_then(|chosen| chosen.group)
            .unwrap_or_else(|| rows.current());
        let planets = rows.planets(shown, keys.is_some(), &self.pictures);
        let tabs: Vec<PillTab> = (1..)
            .zip(rows.tabs_of(shown))
            .map(|(digit, tab)| {
                let mut row = row(tab);
                if keys.is_some() && digit <= 9 {
                    row.key = digit.to_string().into();
                }
                row
            })
            .collect();
        let new_tab = match rows.name_and_colour(shown) {
            Some((name, _)) if shown != LOOSE => format!("New tab in {name}"),
            _ => "New tab".to_owned(),
        };
        let chosen_tab = keys.and_then(|chosen| chosen.tab);
        bridge.set_active_planet(position(planets.iter().position(|planet| planet.active)));
        bridge.set_active_tab(position(tabs.iter().position(|tab| tab.active)));
        bridge.set_chosen_tab(chosen_tab.map_or(-1, |digit| i32::from(digit) - 1));
        bridge.set_new_tab_label(new_tab.into());
        update(&self.planets, planets);
        update(&self.tabs, tabs);
    }

    /// The group of the current tab, or [`LOOSE`].
    pub fn current(&self) -> i32 {
        self.rows.borrow().current()
    }

    /// The planet `by` places after the current one. The ends meet.
    pub fn neighbour(&self, by: i32) -> i32 {
        let rows = self.rows.borrow();
        let (ids, current) = (rows.planet_ids(), rows.current());
        let at = position(ids.iter().position(|id| *id == current)).max(0);
        let count = i32::try_from(ids.len()).unwrap_or(i32::MAX);
        usize::try_from((at + by).rem_euclid(count))
            .ok()
            .and_then(|index| ids.get(index).copied())
            .unwrap_or(current)
    }

    /// The name that the group of the open menu had when the menu opened.
    pub fn name_before(&self) -> String {
        self.name_before.borrow().clone()
    }

    /// What the open menu is about.
    pub fn menu(&self) -> Option<Menu> {
        self.menu.get()
    }

    pub fn open_tabs(&self, bridge: &PillBridge<'_>) {
        self.menu.set(None);
        bridge.set_panel(PillPanel::Tabs);
    }

    pub fn open_menu(&self, bridge: &PillBridge<'_>, menu: Menu) {
        self.menu.set(Some(menu));
        self.refresh_menu(bridge);
        *self.name_before.borrow_mut() = bridge.get_menu_name().into();
        if self.menu.get().is_some() {
            bridge.set_panel(match menu {
                Menu::Group(id) if id != LOOSE => PillPanel::Group,
                _ => PillPanel::Tab,
            });
        }
    }

    pub fn close(&self, bridge: &PillBridge<'_>) {
        self.menu.set(None);
        bridge.set_panel(PillPanel::Closed);
    }

    fn refresh_menu(&self, bridge: &PillBridge<'_>) {
        let Some(menu) = self.menu.get() else {
            return;
        };
        let rows = self.rows.borrow();
        let Some((name, actions)) = rows.menu(menu, &self.pictures) else {
            drop(rows);
            self.close(bridge);
            return;
        };
        bridge.set_menu_name(name.into());
        update(&self.actions, actions);
        let swatches = match menu {
            Menu::Group(id) if id != LOOSE => rows.swatches(id, &self.pictures),
            _ => Vec::new(),
        };
        update(&self.swatches, swatches);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: i32, group: i32, title: &str, host: &str) -> Tab {
        Tab {
            id,
            group,
            title: title.into(),
            host: host.into(),
            ..Tab::default()
        }
    }

    fn group(id: i32, name: &str, colour: &str) -> Group {
        Group {
            id,
            name: name.into(),
            colour: colour.into(),
            key: name.chars().next(),
        }
    }

    fn planets(rows: &Rows) -> Vec<PillPlanet> {
        rows.planets(rows.current(), false, &Pictures::default())
    }

    fn rows() -> Rows {
        let mut tabs = vec![
            tab(1, 10, "Inbox", "mail.example.com"),
            tab(2, 20, "Mercury (planet) - Wikipedia", "en.wikipedia.org"),
            tab(3, 20, "BepiColombo - ESA", "www.esa.int"),
            tab(4, LOOSE, "", ""),
        ];
        tabs[1].active = true;
        Rows {
            groups: vec![group(10, "Work", "brown"), group(20, "Research", "slate")],
            tabs,
            dark: false,
            scale: 2.0,
        }
    }

    fn labels(rows: &Rows, menu: Menu) -> Vec<String> {
        let (_, actions) = rows.menu(menu, &Pictures::default()).expect("a menu");
        actions
            .iter()
            .map(|action| action.label.to_string())
            .collect()
    }

    #[test]
    fn the_groups_come_first_and_the_loose_tabs_last() {
        let planets = planets(&rows());
        let shown: Vec<_> = planets
            .iter()
            .map(|planet| (planet.id, planet.name.as_str(), planet.active))
            .collect();
        assert_eq!(
            shown,
            [
                (10, "Work", false),
                (20, "Research", true),
                (LOOSE, "Tabs", false)
            ]
        );
        assert_eq!(planets[1].label, "Research, 2 tabs");
        assert_eq!(planets[2].label, "Tabs, 1 tab");
    }

    #[test]
    fn the_loose_tabs_have_a_planet_only_when_there_are_some_or_nothing_else() {
        let mut rows = rows();
        rows.tabs.pop();
        assert_eq!(rows.planet_ids(), [10, 20]);
        assert_eq!(Rows::default().planet_ids(), [LOOSE]);
    }

    #[test]
    fn a_group_that_plays_sound_says_so_unless_it_is_muted() {
        let mut rows = rows();
        rows.tabs[0].audible = true;
        assert!(planets(&rows)[0].audible);
        rows.tabs[0].muted = true;
        assert!(!planets(&rows)[0].audible);
    }

    #[test]
    fn the_keys_show_on_the_groups_and_the_chosen_one_is_in_front() {
        let shown: Vec<_> = rows()
            .planets(10, true, &Pictures::default())
            .into_iter()
            .map(|planet| (planet.key.to_string(), planet.active))
            .collect();
        let want = [("W", true), ("R", false), ("", false)];
        assert_eq!(shown, want.map(|(key, active)| (key.to_owned(), active)));
        assert!(planets(&rows()).iter().all(|planet| planet.key.is_empty()));
    }

    #[test]
    fn a_tab_is_named_by_its_title_and_its_site() {
        let shown = row(&rows().tabs[2]);
        assert_eq!(shown.title, "BepiColombo - ESA");
        assert_eq!(shown.host, "esa.int");
        assert_eq!(shown.letter, "E");
        assert_eq!(shown.label, "BepiColombo - ESA, esa.int");
        let blank = row(&rows().tabs[3]);
        assert_eq!(
            (blank.title.as_str(), blank.letter.as_str()),
            ("New tab", "N")
        );
        let untitled = row(&tab(5, LOOSE, " ", "www.example.com"));
        assert_eq!(untitled.title, "www.example.com");
    }

    #[test]
    fn a_tabs_menu_offers_the_other_groups_and_a_way_out_of_its_own() {
        assert_eq!(
            labels(&rows(), Menu::Tab(2)),
            [
                "New group with this tab",
                "Move to Work",
                "Remove from Research",
                "Duplicate tab",
                "Close tab"
            ]
        );
        assert_eq!(
            labels(&rows(), Menu::Tab(4)),
            [
                "New group with this tab",
                "Move to Work",
                "Move to Research",
                "Duplicate tab",
                "Close tab"
            ]
        );
    }

    #[test]
    fn a_groups_menu_says_how_much_it_closes() {
        assert_eq!(
            labels(&rows(), Menu::Group(20)),
            ["Ungroup tabs", "Close group and 2 tabs"]
        );
        assert_eq!(
            labels(&rows(), Menu::Group(LOOSE)),
            ["Put these tabs in a new group"]
        );
    }

    #[test]
    fn a_menu_goes_with_what_it_was_about() {
        let pictures = Pictures::default();
        assert!(rows().menu(Menu::Tab(99), &pictures).is_none());
        assert!(rows().menu(Menu::Group(99), &pictures).is_none());
    }

    #[test]
    fn the_groups_own_planet_is_the_chosen_one() {
        let swatches = rows().swatches(20, &Pictures::default());
        let chosen: Vec<_> = swatches.iter().filter(|swatch| swatch.chosen).collect();
        assert_eq!(swatches.len(), PRESETS.len());
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].name, "Slate");
    }

    #[test]
    fn stepping_past_an_end_comes_back_at_the_other() {
        let pill = TabPill::default();
        *pill.rows.borrow_mut() = rows();
        assert_eq!(pill.neighbour(1), LOOSE);
        assert_eq!(pill.neighbour(2), 10);
        assert_eq!(pill.neighbour(-1), 10);
        assert_eq!(pill.neighbour(-2), LOOSE);
    }

    #[test]
    fn an_update_touches_only_what_differs() {
        let model = VecModel::from(vec![1, 2, 3]);
        update(&model, vec![1, 5]);
        assert_eq!(model.iter().collect::<Vec<_>>(), [1, 5]);
        update(&model, vec![1, 5, 8, 9]);
        assert_eq!(model.iter().collect::<Vec<_>>(), [1, 5, 8, 9]);
    }
}
