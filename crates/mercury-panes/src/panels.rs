// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Web panels: sites hosted beside the page in the sidebar, one visible at a time.

use std::fmt;

/// How many web panels one profile keeps.
pub const MAX_PANELS: usize = 32;
/// The narrowest panel host, in logical pixels.
pub const MIN_PANEL_WIDTH: u16 = 200;
/// The widest panel host, in logical pixels.
pub const MAX_PANEL_WIDTH: u16 = 600;
/// The width a panel host starts at.
pub const DEFAULT_PANEL_WIDTH: u16 = 320;
/// The smallest panel zoom, as a percentage (matches the browser's page zoom floor).
pub const PANEL_MIN_ZOOM: u16 = 30;
/// The largest panel zoom, as a percentage.
pub const PANEL_MAX_ZOOM: u16 = 500;

/// The id of one web panel. Stable for the profile's life and never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PanelId(u64);

impl PanelId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Which side of the window the panel host is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelSide {
    Left,
    Right,
}

/// Why a panel operation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelError {
    /// The profile already keeps [`MAX_PANELS`] panels.
    TooManyPanels,
    /// A panel needs a URL; the app checks the scheme before making a web view.
    EmptyUrl,
}

impl fmt::Display for PanelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyPanels => write!(formatter, "at most {MAX_PANELS} web panels are kept"),
            Self::EmptyUrl => formatter.write_str("a web panel needs a URL"),
        }
    }
}

impl std::error::Error for PanelError {}

/// One site hosted in the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebPanel {
    id: PanelId,
    url: String,
    title: String,
    zoom_percent: u16,
    mobile_view: bool,
}

impl WebPanel {
    pub fn id(&self) -> PanelId {
        self.id
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    pub fn zoom_percent(&self) -> u16 {
        self.zoom_percent
    }

    /// Clamped to [`PANEL_MIN_ZOOM`]..=[`PANEL_MAX_ZOOM`].
    pub fn set_zoom_percent(&mut self, percent: u16) {
        self.zoom_percent = percent.clamp(PANEL_MIN_ZOOM, PANEL_MAX_ZOOM);
    }

    /// Whether the panel asks for the mobile user agent (needs the engine's per-web-view
    /// user agent before it can do anything).
    pub fn mobile_view(&self) -> bool {
        self.mobile_view
    }

    pub fn set_mobile_view(&mut self, mobile: bool) {
        self.mobile_view = mobile;
    }
}

/// The panel host: its list of panels, the active one, its side, width and visibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelSidebar {
    side: PanelSide,
    visible: bool,
    width: u16,
    panels: Vec<WebPanel>,
    active: Option<PanelId>,
    next_id: u64,
}

impl Default for PanelSidebar {
    fn default() -> Self {
        Self {
            side: PanelSide::Left,
            visible: false,
            width: DEFAULT_PANEL_WIDTH,
            panels: Vec::new(),
            active: None,
            next_id: 1,
        }
    }
}

impl PanelSidebar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn side(&self) -> PanelSide {
        self.side
    }

    pub fn set_side(&mut self, side: PanelSide) {
        self.side = side;
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub fn toggle_visible(&mut self) {
        self.visible = !self.visible;
    }

    /// The host width of this window, shared by every panel (one sidebar is visible
    /// at a time; the session stores the width per window, spec §7 and D5).
    pub fn width(&self) -> u16 {
        self.width
    }

    /// Clamped to [`MIN_PANEL_WIDTH`]..=[`MAX_PANEL_WIDTH`]; one width for the host,
    /// not per panel.
    pub fn set_width(&mut self, width: u16) {
        self.width = width.clamp(MIN_PANEL_WIDTH, MAX_PANEL_WIDTH);
    }

    pub fn panels(&self) -> impl Iterator<Item = &WebPanel> {
        self.panels.iter()
    }

    pub fn len(&self) -> usize {
        self.panels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.panels.is_empty()
    }

    pub fn panel(&self, id: PanelId) -> Option<&WebPanel> {
        self.panels.iter().find(|panel| panel.id == id)
    }

    pub fn panel_mut(&mut self, id: PanelId) -> Option<&mut WebPanel> {
        self.panels.iter_mut().find(|panel| panel.id == id)
    }

    pub fn active(&self) -> Option<PanelId> {
        self.active
    }

    pub fn active_panel(&self) -> Option<&WebPanel> {
        self.active.and_then(|id| self.panel(id))
    }

    /// Adds a panel, or activates the one already showing `url`; the new panel becomes
    /// active and the host visible. Adding a panel is a request to show it, so the
    /// newest panel wins over the previous active one (plan task 8 expected the first
    /// to stay active; task 15's "add a panel, the sidebar shows it" needs this one).
    pub fn add(
        &mut self,
        url: impl Into<String>,
        title: impl Into<String>,
    ) -> Result<PanelId, PanelError> {
        let url = url.into();
        let url = url.trim();
        if url.is_empty() {
            return Err(PanelError::EmptyUrl);
        }
        let url = url.to_owned();
        if let Some(existing) = self
            .panels
            .iter()
            .find(|panel| panel.url == url)
            .map(|panel| panel.id)
        {
            self.activate(existing);
            return Ok(existing);
        }
        if self.panels.len() >= MAX_PANELS {
            return Err(PanelError::TooManyPanels);
        }
        let id = PanelId::new(self.next_id);
        self.next_id += 1;
        self.panels.push(WebPanel {
            id,
            url,
            title: title.into(),
            zoom_percent: 100,
            mobile_view: false,
        });
        self.active = Some(id);
        self.visible = true;
        Ok(id)
    }

    /// Removes a panel; when it was active, the next one (or the previous) becomes
    /// active, and the host hides when none is left.
    pub fn remove(&mut self, id: PanelId) -> Option<WebPanel> {
        let index = self.panels.iter().position(|panel| panel.id == id)?;
        let removed = self.panels.remove(index);
        if self.active == Some(id) {
            self.active = self
                .panels
                .get(index)
                .or_else(|| {
                    index
                        .checked_sub(1)
                        .and_then(|index| self.panels.get(index))
                })
                .map(|panel| panel.id);
        }
        if self.active.is_none() {
            self.visible = false;
        }
        Some(removed)
    }

    /// Shows a panel and its host; `false` if no such panel.
    pub fn activate(&mut self, id: PanelId) -> bool {
        if self.panel(id).is_none() {
            return false;
        }
        self.active = Some(id);
        self.visible = true;
        true
    }

    /// Moves a panel to `index` (clamped to the end); `false` if no such panel.
    pub fn move_to(&mut self, id: PanelId, index: usize) -> bool {
        let Some(from) = self.panels.iter().position(|panel| panel.id == id) else {
            return false;
        };
        let moved = self.panels.remove(from);
        let index = index.min(self.panels.len());
        self.panels.insert(index, moved);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_is_added_in_order_and_the_newest_is_active() {
        let mut sidebar = PanelSidebar::new();
        let first = sidebar.add("https://a.example", "A").expect("a panel");
        let second = sidebar.add("https://b.example", "B").expect("a panel");
        assert_eq!(
            sidebar.panels().map(WebPanel::url).collect::<Vec<_>>(),
            ["https://a.example", "https://b.example"]
        );
        assert_eq!(sidebar.active(), Some(second));
        assert_ne!(first, second);
    }

    #[test]
    fn adding_the_same_url_activates_the_panel_it_already_has() {
        let mut sidebar = PanelSidebar::new();
        let first = sidebar.add("https://a.example", "A").expect("a panel");
        let again = sidebar
            .add("https://a.example", "A again")
            .expect("the same panel");
        assert_eq!(again, first);
        assert_eq!(sidebar.panels().count(), 1);
    }

    #[test]
    fn the_width_is_one_per_window_not_per_panel() {
        let mut sidebar = PanelSidebar::new();
        let first = sidebar.add("https://a.example", "A").expect("a panel");
        let second = sidebar.add("https://b.example", "B").expect("a panel");
        sidebar.set_width(400);
        sidebar.activate(first);
        assert_eq!(sidebar.width(), 400);
        sidebar.activate(second);
        assert_eq!(sidebar.width(), 400);
    }

    #[test]
    fn a_url_is_trimmed_before_it_is_stored_and_compared() {
        let mut sidebar = PanelSidebar::new();
        let first = sidebar.add("  https://a.example  ", "A").expect("a panel");
        let again = sidebar
            .add("https://a.example", "A again")
            .expect("the same panel");
        assert_eq!(again, first);
        assert_eq!(sidebar.panels().count(), 1);
        assert_eq!(
            sidebar.panel(first).map(WebPanel::url),
            Some("https://a.example")
        );
    }

    #[test]
    fn an_empty_url_is_refused() {
        let mut sidebar = PanelSidebar::new();
        assert_eq!(sidebar.add("  ", "A"), Err(PanelError::EmptyUrl));
        assert!(sidebar.panels().next().is_none());
    }

    #[test]
    fn the_panel_limit_is_enforced() {
        let mut sidebar = PanelSidebar::new();
        for index in 0..MAX_PANELS {
            sidebar
                .add(format!("https://{index}.example"), "A")
                .expect("a panel");
        }
        assert_eq!(
            sidebar.add("https://one-more.example", "A"),
            Err(PanelError::TooManyPanels)
        );
    }

    #[test]
    fn removing_the_active_panel_activates_the_next_then_the_previous() {
        let mut sidebar = PanelSidebar::new();
        let first = sidebar.add("https://a.example", "A").expect("a panel");
        let second = sidebar.add("https://b.example", "B").expect("a panel");
        let third = sidebar.add("https://c.example", "C").expect("a panel");
        sidebar.activate(second);
        sidebar.remove(second);
        assert_eq!(sidebar.active(), Some(third));
        sidebar.remove(third);
        assert_eq!(sidebar.active(), Some(first));
    }

    #[test]
    fn removing_the_last_panel_leaves_none_active() {
        let mut sidebar = PanelSidebar::new();
        let only = sidebar.add("https://a.example", "A").expect("a panel");
        sidebar.remove(only);
        assert_eq!(sidebar.active(), None);
        assert!(!sidebar.is_visible());
    }

    #[test]
    fn activating_a_panel_shows_the_sidebar() {
        let mut sidebar = PanelSidebar::new();
        let panel = sidebar.add("https://a.example", "A").expect("a panel");
        sidebar.set_visible(false);
        assert!(sidebar.activate(panel));
        assert!(sidebar.is_visible());
        assert!(!sidebar.activate(PanelId::new(99)));
    }

    #[test]
    fn the_width_and_zoom_are_clamped() {
        let mut sidebar = PanelSidebar::new();
        sidebar.set_width(0);
        assert_eq!(sidebar.width(), MIN_PANEL_WIDTH);
        sidebar.set_width(u16::MAX);
        assert_eq!(sidebar.width(), MAX_PANEL_WIDTH);
        let panel = sidebar.add("https://a.example", "A").expect("a panel");
        let panel = sidebar.panel_mut(panel).expect("the panel");
        panel.set_zoom_percent(0);
        assert_eq!(panel.zoom_percent(), PANEL_MIN_ZOOM);
        panel.set_zoom_percent(u16::MAX);
        assert_eq!(panel.zoom_percent(), PANEL_MAX_ZOOM);
        panel.set_mobile_view(true);
        assert!(panel.mobile_view());
    }

    #[test]
    fn panels_move_and_toggle() {
        let mut sidebar = PanelSidebar::new();
        let first = sidebar.add("https://a.example", "A").expect("a panel");
        let second = sidebar.add("https://b.example", "B").expect("a panel");
        assert!(sidebar.move_to(second, 0));
        assert_eq!(
            sidebar.panels().map(WebPanel::url).collect::<Vec<_>>(),
            ["https://b.example", "https://a.example"]
        );
        assert!(sidebar.move_to(first, 0));
        sidebar.set_side(PanelSide::Right);
        assert_eq!(sidebar.side(), PanelSide::Right);
        sidebar.toggle_visible();
        assert!(!sidebar.is_visible());
        assert!(!sidebar.move_to(PanelId::new(99), 0));
    }
}
