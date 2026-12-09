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
        let mut regions = vec![Region::Address, Region::Toolbar];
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
        if window.get_address_focused() {
            return Some(Region::Address);
        }
        if window.get_page_focused() {
            return Some(Region::Page);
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
