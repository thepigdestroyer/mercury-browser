// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What the main window shows: [`plan`] turns the stored settings and the window's session values
//! into a [`ChromePlan`]: the layout, and whether the tab row and the tab pill show.

mod plan;

pub use plan::plan;

use crate::WindowLayout;

/// The two layouts (`appearance.layout`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// The toolbar on top and the tab pill over the page, no tab strip.
    #[default]
    Mercury,
    /// The tab strip and the toolbar, with group labels.
    Classic,
}

impl Layout {
    /// The layout a stored id names; anything unknown is [`Layout::Mercury`].
    pub fn from_id(id: &str) -> Layout {
        match id {
            "classic" => Layout::Classic,
            _ => Layout::Mercury,
        }
    }

    /// The id stored in `settings.json`.
    pub fn id(self) -> &'static str {
        match self {
            Layout::Mercury => "mercury",
            Layout::Classic => "classic",
        }
    }

    /// The Slint enum of `MainWindow.layout`.
    pub fn to_slint(self) -> WindowLayout {
        match self {
            Layout::Mercury => WindowLayout::Mercury,
            Layout::Classic => WindowLayout::Classic,
        }
    }
}

/// The platform, for the integrated title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Other,
}

/// The window's own values from `session.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowChrome {
    /// `WindowSnapshot.dock_shrunk`: `None` follows `appearance.tab_groups.dock_starts`.
    pub pill_small: Option<bool>,
}

/// What a window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromePlan {
    pub layout: Layout,
    /// The strip row above the toolbar (Classic, or Mercury without the pill).
    pub show_tab_row: bool,
    pub show_pill: bool,
    /// The pill stays small until it is pointed at.
    pub pill_small: bool,
    /// The traffic lights sit inside the first chrome row.
    pub integrated_title_bar: bool,
}

impl ChromePlan {
    /// The window without the tab-group interface: Classic, with the tab row.
    pub fn todays_window() -> ChromePlan {
        ChromePlan {
            layout: Layout::Classic,
            show_tab_row: true,
            show_pill: false,
            pill_small: false,
            integrated_title_bar: false,
        }
    }
}
