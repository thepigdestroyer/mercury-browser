// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! F6's host (slice B, plan B3b): input-hooks' `FocusHost` over the window's regions. The regions
//! follow the plan (the tab row only when it is shown, the dock only when it is), and focusing one
//! calls the matching public function of `MainWindow` (`main-window.slint`, slice B).

use std::cell::Cell;
use std::rc::Rc;

use mercury_ui::MainWindow;

use crate::input_hooks::{FocusHost, Region};
use crate::layout_switch::orbit_glue::Offered;

pub(crate) struct FocusSeam {
    pub(crate) window: slint::Weak<MainWindow>,
    pub(crate) offered: Rc<Cell<Offered>>,
}

impl FocusHost for FocusSeam {
    fn regions(&self) -> Vec<Region> {
        let offered = self.offered.get();
        let mut regions = vec![Region::Address];
        // The toolbar's target is the hub button: no hub, no toolbar region.
        if offered.ring {
            regions.push(Region::Toolbar);
        }
        if offered.tabs {
            regions.push(Region::Tabs);
        }
        if offered.dock {
            regions.push(Region::Dock);
        }
        regions.push(Region::Page);
        regions
    }

    fn current(&self) -> Option<Region> {
        let window = self.window.upgrade()?;
        // The direct bindings first: the toolbar's mirror is written by a `changed` handler, which
        // Slint runs after the event (so it may still hold the previous region for a moment).
        if window.get_address_focused() {
            return Some(Region::Address);
        }
        if window.get_tabs_focused() {
            return Some(Region::Tabs);
        }
        if window.get_dock_focused() {
            return Some(Region::Dock);
        }
        if window.get_page_focused() {
            return Some(Region::Page);
        }
        if window.get_toolbar_focused() {
            return Some(Region::Toolbar);
        }
        None
    }

    fn focus(&self, region: Region) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        match region {
            Region::Address => window.invoke_focus_address_bar(),
            Region::Toolbar => window.invoke_focus_toolbar(),
            Region::Tabs => window.invoke_focus_tabs(),
            Region::Dock => window.invoke_focus_dock(),
            Region::Page => window.invoke_focus_page(),
        }
    }
}

#[cfg(test)]
mod tests {
    use mercury_settings::AppearanceSettings;
    use slint::ComponentHandle;

    use super::*;

    fn window() -> MainWindow {
        crate::settings::tests::init_slint();
        MainWindow::new().expect("the main window can be created")
    }

    fn seam(window: &MainWindow, appearance: &AppearanceSettings) -> FocusSeam {
        FocusSeam {
            window: window.as_weak(),
            offered: Rc::new(Cell::new(Offered::of(appearance))),
        }
    }

    /// The event loop runs Slint's queued change handlers after every event; a test has no loop,
    /// so it runs them itself. (The hub's focus mirror is one: `main-window.slint`.)
    fn flush() {
        slint::platform::update_timers_and_animations();
    }

    /// Mercury with the hub and the dock: no tab row.
    fn appearance() -> AppearanceSettings {
        let mut appearance = AppearanceSettings {
            layout: "mercury".to_owned(),
            ..AppearanceSettings::default()
        };
        appearance.tab_groups.ring = true;
        appearance.tab_groups.dock = true;
        appearance
    }

    #[test]
    fn every_region_it_advertises_takes_the_focus() {
        let window = window();
        // What the plan shows for `appearance()`.
        window.set_hub_shown(true);
        window.set_dock_shown(true);
        window.set_web_view_visible(true);
        // The hub button is a conditional element: showing the window instantiates it.
        window.show().expect("the test backend shows the window");
        flush();
        let seam = seam(&window, &appearance());
        let regions = seam.regions();
        assert_eq!(
            regions,
            vec![Region::Address, Region::Toolbar, Region::Dock, Region::Page]
        );
        for region in regions {
            seam.focus(region);
            flush();
            assert_eq!(
                seam.current(),
                Some(region),
                "{region:?} did not take the focus"
            );
        }
    }

    #[test]
    fn the_tab_row_takes_the_focus_when_it_is_shown() {
        let window = window();
        window.set_tab_row_shown(true);
        window.set_web_view_visible(true);
        let mut appearance = appearance();
        appearance.tab_groups.ring = false;
        appearance.tab_groups.dock = false;
        let seam = seam(&window, &appearance);
        assert!(seam.regions().contains(&Region::Tabs));
        seam.focus(Region::Tabs);
        flush();
        assert_eq!(seam.current(), Some(Region::Tabs));
    }

    #[test]
    fn the_toolbar_target_is_the_hub_button_not_the_address_field() {
        let window = window();
        window.set_hub_shown(true);
        window.show().expect("the test backend shows the window");
        let seam = seam(&window, &appearance());
        seam.focus(Region::Toolbar);
        flush();
        assert!(window.get_toolbar_focused(), "the hub button has the focus");
        assert!(!window.get_address_focused(), "not the address field");
        assert_eq!(seam.current(), Some(Region::Toolbar));
    }

    #[test]
    fn no_toolbar_region_without_the_hub() {
        let window = window();
        let mut appearance = appearance();
        appearance.tab_groups.ring = false;
        let seam = seam(&window, &appearance);
        assert!(!seam.regions().contains(&Region::Toolbar));
    }
}
