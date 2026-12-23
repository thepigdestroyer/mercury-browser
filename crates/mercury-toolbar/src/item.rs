// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The toolbar's item kinds and their stored ids.

/// One kind of control the toolbar can hold.
///
/// The variants are a closed set in this version, but the *stored* ids are open strings: a
/// settings file from a later Mercury may name an item this version does not know, and
/// [`from_id`](Self::from_id) returns `None` for it instead of failing the load.
///
/// The address field is not an item: it sits between the two regions and is never hidden or
/// moved. Neither are the site-security indicator and the page-state indicators (pop-up
/// blocked, camera in use); they belong to the address field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolbarItem {
    /// Go back in this tab's history.
    Back,
    /// Go forward in this tab's history.
    Forward,
    /// Reload the page; shows stop while loading when a stop control exists.
    Reload,
    /// Open the home page.
    Home,
    /// Open a new tab.
    NewTab,
    /// Search the open tabs.
    TabSearch,
    /// The overview of every open tab.
    TabOverview,
    /// Toggle the sidebar; inert until the sidebar stage.
    SidebarToggle,
    /// Open the bookmarks panel.
    Bookmarks,
    /// Open the history panel.
    History,
    /// Open the downloads panel.
    Downloads,
    /// Find in the page.
    Find,
    /// The page zoom, shown only when it is not the default.
    Zoom,
    /// Share or copy the current page's link.
    Share,
    /// Open Settings.
    Settings,
    /// A fixed spacer.
    Space,
    /// A spacer that takes the free width.
    FlexibleSpace,
    /// Open the browser menu. Required: it cannot be removed.
    BrowserMenu,
}

impl ToolbarItem {
    /// Every item, in registry order.
    pub const ALL: [ToolbarItem; 18] = [
        Self::Back,
        Self::Forward,
        Self::Reload,
        Self::Home,
        Self::NewTab,
        Self::TabSearch,
        Self::TabOverview,
        Self::SidebarToggle,
        Self::Bookmarks,
        Self::History,
        Self::Downloads,
        Self::Find,
        Self::Zoom,
        Self::Share,
        Self::Settings,
        Self::Space,
        Self::FlexibleSpace,
        Self::BrowserMenu,
    ];

    /// The id saved in `settings.json`, such as `"new_tab"`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Back => "back",
            Self::Forward => "forward",
            Self::Reload => "reload",
            Self::Home => "home",
            Self::NewTab => "new_tab",
            Self::TabSearch => "tab_search",
            Self::TabOverview => "tab_overview",
            Self::SidebarToggle => "sidebar_toggle",
            Self::Bookmarks => "bookmarks",
            Self::History => "history",
            Self::Downloads => "downloads",
            Self::Find => "find",
            Self::Zoom => "zoom",
            Self::Share => "share",
            Self::Settings => "settings",
            Self::Space => "space",
            Self::FlexibleSpace => "flexible_space",
            Self::BrowserMenu => "browser_menu",
        }
    }

    /// The item an id names, or `None` for an id this version does not know.
    ///
    /// The comparison is exact: ids are lower-case ASCII with underscores.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.id() == id)
    }

    /// Whether the user may take it off the toolbar.
    ///
    /// Only the browser menu is required; it can be moved but not removed.
    pub fn removable(self) -> bool {
        self != Self::BrowserMenu
    }

    /// Whether it draws nothing itself and only takes space.
    pub fn is_spacer(self) -> bool {
        matches!(self, Self::Space | Self::FlexibleSpace)
    }
}
