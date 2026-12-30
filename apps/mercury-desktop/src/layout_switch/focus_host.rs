// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! F6's host: the regions of the window that can take the keyboard now, and how each is focused.

use mercury_ui::{MainWindow, PillBridge, PillPanel};
use slint::ComponentHandle;

use crate::input_hooks::{FocusHost, Region};

pub(super) struct FocusSeam {
    pub(super) window: slint::Weak<MainWindow>,
}

impl FocusHost for FocusSeam {
    fn regions(&self) -> Vec<Region> {
        let mut regions = vec![Region::Address];
        if let Some(window) = self.window.upgrade() {
            if window.get_tab_row_shown() {
                regions.push(Region::Tabs);
            }
            if window.get_pill_shown() {
                regions.push(Region::Pill);
            }
        }
        regions.push(Region::Page);
        regions
    }

    fn current(&self) -> Option<Region> {
        let window = self.window.upgrade()?;
        if window.get_address_focused() {
            Some(Region::Address)
        } else if window.get_tabs_focused() {
            Some(Region::Tabs)
        } else if window.global::<PillBridge>().get_panel() != PillPanel::Closed {
            Some(Region::Pill)
        } else if window.get_page_focused() {
            Some(Region::Page)
        } else {
            None
        }
    }

    fn focus(&self, region: Region) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let panel = if region == Region::Pill {
            PillPanel::Tabs
        } else {
            PillPanel::Closed
        };
        window.global::<PillBridge>().set_panel(panel);
        match region {
            Region::Address => window.invoke_focus_address_bar(),
            Region::Tabs => window.invoke_focus_tabs(),
            // The open list takes the keyboard itself.
            Region::Pill => {}
            Region::Page => window.invoke_focus_page(),
        }
    }
}
