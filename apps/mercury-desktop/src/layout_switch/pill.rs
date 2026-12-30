// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The tab pill's driver: it makes the pill's rows from the tabs and answers its clicks and keys.
//! The bar itself is `ui/groups/pill.slint`, its rows and pictures are `mercury_ui::tab_pill`.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::SystemTime;

use mercury_appearance::group_colour::PRESETS;
use mercury_option_keys::{CardChange, CardView};
use mercury_ui::tab_pill::{Chosen, Group, LOOSE, Menu, Rows, Tab, TabPill};
use mercury_ui::{ChromePalette, MainWindow, PillBridge, PillCommand, PillPanel};
use slint::ComponentHandle;
use talaria_core::{BrowserController, GroupColour, GroupId, GroupKey, TabId};

use crate::callback_scope::InSlintCallback;
use crate::input_hooks::CardHost;
use crate::tab_strip::{id_for_ui, id_from_ui};

pub(crate) struct PillDriver {
    pill: TabPill,
    controller: Rc<RefCell<BrowserController>>,
    web_view_focused: Rc<Cell<bool>>,
    /// The user wants the bar small (View menu).
    kept_small: Cell<bool>,
    /// The page is being read or typed in.
    page_in_use: Cell<bool>,
    loading: Cell<bool>,
}

impl PillDriver {
    pub(crate) fn install(
        window: &MainWindow,
        controller: Rc<RefCell<BrowserController>>,
        web_view_focused: Rc<Cell<bool>>,
    ) -> Rc<PillDriver> {
        let bridge = window.global::<PillBridge>();
        let driver = Rc::new(PillDriver {
            pill: TabPill::install(&bridge),
            controller,
            web_view_focused,
            kept_small: Cell::new(false),
            page_in_use: Cell::new(false),
            loading: Cell::new(false),
        });
        let answer = |what: fn(&PillDriver, &MainWindow, i32)| {
            let (window, driver) = (window.as_weak(), Rc::downgrade(&driver));
            move |id: i32| {
                let _slint = InSlintCallback::enter();
                if let (Some(window), Some(driver)) = (window.upgrade(), driver.upgrade()) {
                    what(&driver, &window, id);
                }
            }
        };
        bridge.on_planet_activated(answer(PillDriver::activate_planet));
        bridge.on_planet_menu(answer(PillDriver::open_planet_menu));
        bridge.on_planet_step(answer(PillDriver::step));
        bridge.on_tab_activated(answer(PillDriver::activate_tab));
        bridge.on_tab_closed(answer(PillDriver::close_tab));
        bridge.on_tab_menu(answer(PillDriver::open_tab_menu));
        bridge.on_swatch_chosen(answer(PillDriver::recolour));
        bridge.on_new_tab({
            let (window, driver) = (window.as_weak(), Rc::downgrade(&driver));
            move || {
                let _slint = InSlintCallback::enter();
                if let (Some(window), Some(driver)) = (window.upgrade(), driver.upgrade()) {
                    driver.new_tab(&window);
                }
            }
        });
        bridge.on_action({
            let (window, driver) = (window.as_weak(), Rc::downgrade(&driver));
            move |command, target| {
                let _slint = InSlintCallback::enter();
                if let (Some(window), Some(driver)) = (window.upgrade(), driver.upgrade()) {
                    driver.act(&window, command, target);
                }
            }
        });
        bridge.on_renamed({
            let (window, driver) = (window.as_weak(), Rc::downgrade(&driver));
            move |name| {
                let _slint = InSlintCallback::enter();
                if let (Some(window), Some(driver)) = (window.upgrade(), driver.upgrade()) {
                    driver.rename(&window, name.trim());
                }
            }
        });
        bridge.on_dismissed({
            let window = window.as_weak();
            move || {
                let _slint = InSlintCallback::enter();
                // A new tab has already sent the keyboard to the address field.
                if let Some(window) = window.upgrade()
                    && !window.get_address_focused()
                {
                    window.invoke_focus_page();
                }
            }
        });
        bridge.on_look_changed({
            let window = window.as_weak();
            move || {
                let _slint = InSlintCallback::enter();
                if let Some(window) = window.upgrade() {
                    super::refresh(&window);
                }
            }
        });
        driver
    }

    pub(crate) fn sync(&self, window: &MainWindow, controller: &BrowserController) {
        let bridge = window.global::<PillBridge>();
        let before = self.pill.current();
        self.pill.set_rows(&bridge, rows(window, controller));
        let loading = window.get_is_loading();
        let was_loading = self.loading.replace(loading);
        if self.pill.current() != before || (loading && !was_loading) {
            self.set_page_in_use(window, false);
        }
    }

    pub(crate) fn kept_small(&self) -> bool {
        self.kept_small.get()
    }

    pub(crate) fn keep_small(&self, window: &MainWindow, small: bool) {
        self.kept_small.set(small);
        self.show_size(window);
    }

    /// The bar keeps out of the way of a page that is scrolled down or typed in.
    pub(crate) fn set_page_in_use(&self, window: &MainWindow, in_use: bool) {
        if self.page_in_use.replace(in_use) != in_use {
            self.show_size(window);
        }
    }

    fn show_size(&self, window: &MainWindow) {
        window
            .global::<PillBridge>()
            .set_resting(self.kept_small.get() || self.page_in_use.get());
    }

    /// Opens the current group's list, or closes whatever is open.
    pub(crate) fn toggle_panel(&self, window: &MainWindow) {
        let bridge = window.global::<PillBridge>();
        if bridge.get_panel() == PillPanel::Closed {
            self.pill.open_tabs(&bridge);
        } else {
            self.pill.close(&bridge);
        }
    }

    /// ⌥ is held and the groups' keys have chosen what `view` says, or it is let go.
    fn show_keys(&self, window: &MainWindow, view: CardView) {
        let chosen = view.visible.then(|| Chosen {
            group: view.selected_group.and_then(|id| i32::try_from(id).ok()),
            tab: view.selected_tab,
        });
        self.pill.show_keys(&window.global::<PillBridge>(), chosen);
    }

    fn sync_ui(&self, window: &MainWindow) {
        crate::ui_sync::sync_ui(window, &self.controller.borrow());
    }

    fn activate_planet(&self, window: &MainWindow, id: i32) {
        let bridge = window.global::<PillBridge>();
        if id != self.pill.current() {
            self.select_planet(window, id);
            self.pill.open_tabs(&bridge);
        } else if bridge.get_panel() == PillPanel::Tabs {
            self.pill.close(&bridge);
        } else {
            self.pill.open_tabs(&bridge);
        }
    }

    fn step(&self, window: &MainWindow, by: i32) {
        self.select_planet(window, self.pill.neighbour(by));
    }

    fn select_planet(&self, window: &MainWindow, id: i32) {
        let selected = {
            let mut controller = self.controller.borrow_mut();
            match group_id(id) {
                Some(group) => controller.select_group(group),
                None => last_loose_tab(&controller).is_some_and(|tab| controller.select_tab(tab)),
            }
        };
        if selected {
            self.sync_ui(window);
        }
    }

    fn open_planet_menu(&self, window: &MainWindow, id: i32) {
        self.pill
            .open_menu(&window.global::<PillBridge>(), Menu::Group(id));
    }

    fn open_tab_menu(&self, window: &MainWindow, id: i32) {
        self.pill
            .open_menu(&window.global::<PillBridge>(), Menu::Tab(id));
    }

    fn activate_tab(&self, window: &MainWindow, id: i32) {
        let selected =
            id_from_ui(id).is_some_and(|tab| self.controller.borrow_mut().select_tab(tab));
        self.pill.close(&window.global::<PillBridge>());
        if selected {
            self.sync_ui(window);
        }
    }

    fn close_tab(&self, window: &MainWindow, id: i32) {
        let Some(tab) = id_from_ui(id) else {
            return;
        };
        if crate::tab_strip::step_off_pinned_tab(
            window,
            &self.controller,
            &self.web_view_focused,
            tab,
        ) {
            return;
        }
        let outcome = self.controller.borrow_mut().close_tab(tab);
        crate::tab_close::finish_closing_tab(window, &self.controller.borrow(), outcome);
    }

    fn new_tab(&self, window: &MainWindow) {
        {
            let mut controller = self.controller.borrow_mut();
            let group = group_id(self.pill.current());
            let opened = controller.open_tab();
            if let Some(group) = group {
                let index = controller.group_tabs(group).len();
                // A group that has gone in the meantime leaves the tab loose.
                let _ = controller.move_tab_to_group(opened, Some(group), index);
            }
        }
        self.pill.close(&window.global::<PillBridge>());
        self.sync_ui(window);
        window.invoke_focus_address_bar();
    }

    fn rename(&self, window: &MainWindow, name: &str) {
        let Some(Menu::Group(id)) = self.pill.menu() else {
            return;
        };
        // An emptied field gives the group its old name back.
        let before = self.pill.name_before();
        let name = if name.is_empty() {
            before.as_str()
        } else {
            name
        };
        let renamed = group_id(id).is_some_and(|group| {
            self.controller
                .borrow_mut()
                .rename_group(group, name)
                .is_ok()
        });
        if renamed {
            self.sync_ui(window);
        }
    }

    fn recolour(&self, window: &MainWindow, swatch: i32) {
        let Some(Menu::Group(id)) = self.pill.menu() else {
            return;
        };
        let colour = usize::try_from(swatch)
            .ok()
            .and_then(|swatch| PRESETS.get(swatch))
            .and_then(|preset| GroupColour::parse(preset.id));
        let (Some(group), Some(colour)) = (group_id(id), colour) else {
            return;
        };
        if self
            .controller
            .borrow_mut()
            .recolour_group(group, colour)
            .is_ok()
        {
            self.sync_ui(window);
        }
    }

    fn act(&self, window: &MainWindow, command: PillCommand, target: i32) {
        let Some(menu) = self.pill.menu() else {
            return;
        };
        match (command, menu) {
            (PillCommand::NewGroup, menu) => self.new_group(window, menu),
            (PillCommand::MoveToGroup, Menu::Tab(tab)) => {
                self.move_tab(window, tab, group_id(target));
            }
            (PillCommand::LeaveGroup, Menu::Tab(tab)) => self.move_tab(window, tab, None),
            (PillCommand::Duplicate, Menu::Tab(tab)) => {
                self.pill.close(&window.global::<PillBridge>());
                let selected =
                    id_from_ui(tab).is_some_and(|tab| self.controller.borrow_mut().select_tab(tab));
                if selected {
                    crate::session::duplicate_tab(window, &self.controller);
                }
            }
            (PillCommand::CloseTab, Menu::Tab(tab)) => {
                self.pill.open_tabs(&window.global::<PillBridge>());
                self.close_tab(window, tab);
            }
            (PillCommand::Ungroup, Menu::Group(id)) => self.ungroup(window, id),
            (PillCommand::CloseGroup, Menu::Group(id)) => self.close_group(window, id),
            _ => {}
        }
    }

    /// Puts the menu's tab, or all loose tabs, in a new group and asks for its name.
    fn new_group(&self, window: &MainWindow, menu: Menu) {
        let made = {
            let mut controller = self.controller.borrow_mut();
            let tabs: Vec<TabId> = match menu {
                Menu::Tab(id) => id_from_ui(id).into_iter().collect(),
                Menu::Group(LOOSE) => controller.loose_tabs(),
                Menu::Group(_) => return,
            };
            controller.create_group(&tabs, None, None, SystemTime::now())
        };
        let Some(id) = made.ok().and_then(planet_id) else {
            return;
        };
        self.sync_ui(window);
        self.pill
            .open_menu(&window.global::<PillBridge>(), Menu::Group(id));
    }

    fn move_tab(&self, window: &MainWindow, tab: i32, group: Option<GroupId>) {
        let Some(tab) = id_from_ui(tab) else {
            return;
        };
        let moved = {
            let mut controller = self.controller.borrow_mut();
            match group {
                Some(group) => {
                    let index = controller.group_tabs(group).len();
                    controller
                        .move_tab_to_group(tab, Some(group), index)
                        .is_ok()
                }
                None => controller.ungroup_tab(tab).is_ok(),
            }
        };
        self.pill.open_tabs(&window.global::<PillBridge>());
        if moved {
            self.sync_ui(window);
        }
    }

    fn ungroup(&self, window: &MainWindow, id: i32) {
        let Some(group) = group_id(id) else {
            return;
        };
        {
            let mut controller = self.controller.borrow_mut();
            for tab in controller.group_tabs(group) {
                let _ = controller.ungroup_tab(tab);
            }
        }
        self.pill.open_tabs(&window.global::<PillBridge>());
        self.sync_ui(window);
    }

    fn close_group(&self, window: &MainWindow, id: i32) {
        let Some(group) = group_id(id) else {
            return;
        };
        let closed = self.controller.borrow_mut().close_group(group);
        self.pill.close(&window.global::<PillBridge>());
        if closed.is_ok() {
            self.sync_ui(window);
        }
    }
}

/// Shows the groups' keys on the pill while ⌥ is held.
pub(super) struct KeysOnPill {
    pub(super) window: slint::Weak<MainWindow>,
    pub(super) driver: Weak<PillDriver>,
}

impl CardHost for KeysOnPill {
    fn card_changed(&self, _change: CardChange, view: CardView) {
        if let (Some(window), Some(driver)) = (self.window.upgrade(), self.driver.upgrade()) {
            driver.show_keys(&window, view);
        }
    }
}

fn group_id(planet: i32) -> Option<GroupId> {
    u64::try_from(planet).ok().map(GroupId::new)
}

fn planet_id(group: GroupId) -> Option<i32> {
    i32::try_from(group.value()).ok()
}

/// The planet a tab belongs to. A pinned tab is in no group.
fn planet_of(controller: &BrowserController, tab: &talaria_core::Tab) -> i32 {
    if tab.is_pinned() {
        return LOOSE;
    }
    controller
        .group_of(tab.id())
        .and_then(planet_id)
        .unwrap_or(LOOSE)
}

/// The tab outside every group that was shown last.
fn last_loose_tab(controller: &BrowserController) -> Option<TabId> {
    controller
        .tabs()
        .filter(|tab| planet_of(controller, tab) == LOOSE)
        .max_by_key(|tab| tab.last_active_at())
        .map(talaria_core::Tab::id)
}

fn rows(window: &MainWindow, controller: &BrowserController) -> Rows {
    let active = controller.active_tab_id();
    let groups = controller
        .groups()
        .iter()
        .filter_map(|group| {
            Some(Group {
                id: planet_id(group.id)?,
                name: group.name.clone(),
                colour: group.colour.to_name(),
                key: group.key.map(GroupKey::letter),
            })
        })
        .collect();
    let tabs = controller
        .tabs()
        .map(|tab| {
            let state = tab.state();
            let status = controller.tab_status(tab.id()).unwrap_or_default();
            Tab {
                id: id_for_ui(tab.id()),
                group: planet_of(controller, tab),
                title: crate::pdf::tab_title(tab.id(), state.page_title()),
                host: host_of(state.url()),
                favicon: state
                    .page_icon()
                    .map(crate::ui_sync::slint_image_from_page_icon),
                active: tab.id() == active,
                loading: status.loading,
                audible: status.audible,
                muted: status.muted,
            }
        })
        .collect();
    Rows {
        groups,
        tabs,
        dark: window.global::<ChromePalette>().get_dark(),
        scale: window.window().scale_factor(),
    }
}

/// Mercury's own pages have no site to name.
fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use mercury_ui::{MainWindow, PillBridge};
    use slint::ComponentHandle as _;
    use talaria_core::BrowserController;

    use super::PillDriver;

    #[test]
    fn a_new_page_brings_the_bar_back() {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let controller = Rc::new(RefCell::new(BrowserController::default()));
        let driver =
            PillDriver::install(&window, Rc::clone(&controller), Rc::new(Cell::new(false)));
        let small = || window.global::<PillBridge>().get_resting();
        let sync = |loading| {
            window.set_is_loading(loading);
            driver.sync(&window, &controller.borrow());
        };
        sync(false);
        driver.set_page_in_use(&window, true);
        sync(false);
        assert!(small(), "the page is still in use");

        sync(true);
        assert!(!small(), "another page is on its way");

        driver.set_page_in_use(&window, true);
        sync(true);
        sync(false);
        assert!(
            small(),
            "the page was in use before it had loaded completely"
        );

        driver.keep_small(&window, true);
        sync(true);
        assert!(small(), "the user chose the small bar");
    }
}
