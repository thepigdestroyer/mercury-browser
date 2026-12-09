// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.tabs` (EE25): the tabs model and the handlers over it.
//!
//! Behaviour per Chrome's `chrome.tabs` reference (<https://developer.chrome.com/docs/extensions/reference/api/tabs>):
//! `query` filters, `create`/`update`/`move`/`highlight`/`remove`, per-tab zoom, and the events.
//! The model is the single source of tab state: the shell tells it what happened through the
//! same operations an extension uses (`create`, `update`, `activate`, `navigate`, `remove`), and
//! the events are derived from them, so a tab change made by the user and one made by an
//! extension produce the same event.
//!
//! `url`, `pendingUrl`, `title` and `favIconUrl` are hidden from an extension without the `tabs`
//! permission (Chrome's rule; `activeTab` access is `permissions::can_access`, checked by the
//! shell before it hands a tab to this model).

use std::collections::{BTreeMap, VecDeque};

use url::Url;

use crate::match_pattern::MatchPattern;
use crate::permissions::ApiPermission;

use super::dispatch::{
    ApiResponse, ExtensionContext, field, field_int, field_str, get_int, get_object, get_opt_int,
};
use super::limits::Limits;
use super::request::{ApiError, ValidatedCall};
use super::runtime::{Message, MessageSender};
use super::schema::Value;

/// Chrome's tab status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabStatus {
    /// Still loading.
    Loading,
    /// Loaded.
    #[default]
    Complete,
    /// Discarded.
    Unloaded,
}

impl TabStatus {
    /// Chrome's name.
    pub fn name(self) -> &'static str {
        match self {
            TabStatus::Loading => "loading",
            TabStatus::Complete => "complete",
            TabStatus::Unloaded => "unloaded",
        }
    }
}

/// One tab.
#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    /// The id, unique for the browser session.
    pub id: i64,
    /// Position in its window.
    pub index: u32,
    /// The window it is in.
    pub window_id: i64,
    /// The tab that opened it.
    pub opener_tab_id: Option<i64>,
    /// The active tab of its window.
    pub active: bool,
    /// In the highlighted set.
    pub highlighted: bool,
    /// Pinned.
    pub pinned: bool,
    /// Playing sound.
    pub audible: bool,
    /// Muted.
    pub muted: bool,
    /// Discarded to save memory.
    pub discarded: bool,
    /// Tab group.
    pub group_id: Option<i64>,
    /// The committed URL, if one is loaded.
    pub url: Option<Url>,
    /// The URL being loaded.
    pub pending_url: Option<Url>,
    /// The page title.
    pub title: Option<String>,
    /// The favicon.
    pub favicon_url: Option<Url>,
    /// Load status.
    pub status: TabStatus,
    /// In a private window.
    pub incognito: bool,
    /// Frozen by the browser.
    pub frozen: bool,
    /// Needs attention.
    pub attention: bool,
    /// Zoom factor, 0.25 to 5.
    pub zoom: f64,
}

impl Default for Tab {
    fn default() -> Self {
        Tab {
            id: 0,
            index: 0,
            window_id: 0,
            opener_tab_id: None,
            active: false,
            highlighted: false,
            pinned: false,
            audible: false,
            muted: false,
            discarded: false,
            group_id: None,
            url: None,
            pending_url: None,
            title: None,
            favicon_url: None,
            status: TabStatus::Complete,
            incognito: false,
            frozen: false,
            attention: false,
            zoom: 1.0,
        }
    }
}

/// What happened to a tab, for the event log.
#[derive(Debug, Clone, PartialEq)]
pub enum TabEventKind {
    /// `onCreated`.
    Created,
    /// `onUpdated`: which properties changed.
    Updated(Vec<&'static str>),
    /// `onMoved`.
    Moved {
        /// The old position.
        from_index: u32,
        /// The new one.
        to_index: u32,
        /// The old window.
        from_window: i64,
        /// The new one.
        to_window: i64,
    },
    /// `onActivated`.
    Activated {
        /// The tab that was active before, if any.
        previous: Option<i64>,
    },
    /// `onHighlighted`.
    Highlighted,
    /// `onRemoved`.
    Removed {
        /// Its window.
        window_id: i64,
        /// Whether it was the window's active tab.
        was_active: bool,
    },
    /// `onAttached`.
    Attached,
    /// `onDetached`.
    Detached,
    /// `onZoomChange`.
    ZoomChanged {
        /// The factor before.
        old: f64,
        /// The factor after.
        new: f64,
    },
}

/// One row of the tab event log.
#[derive(Debug, Clone, PartialEq)]
pub struct TabEvent {
    /// The tab.
    pub tab_id: i64,
    /// What happened.
    pub kind: TabEventKind,
}

/// A tab query, from `tabs.query`'s `queryInfo`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueryInfo {
    /// Only the active tab.
    pub active: Option<bool>,
    /// Only audible or mute ones.
    pub audible: Option<bool>,
    /// Only tabs of the current window.
    pub current_window: Option<bool>,
    /// Only discarded ones.
    pub discarded: Option<bool>,
    /// Only frozen ones.
    pub frozen: Option<bool>,
    /// Only tabs in the group.
    pub group_id: Option<i64>,
    /// Only highlighted ones.
    pub highlighted: Option<bool>,
    /// Only the tab at this index.
    pub index: Option<i64>,
    /// Only tabs of the last focused window.
    pub last_focused_window: Option<bool>,
    /// Only muted or unmute ones.
    pub muted: Option<bool>,
    /// Only pinned or unpinned ones.
    pub pinned: Option<bool>,
    /// Only tabs in this status.
    pub status: Option<TabStatus>,
    /// Only tabs whose title matches this glob (`*` wildcard).
    pub title: Option<String>,
    /// Only tabs whose URL matches this match pattern.
    pub url: Option<MatchPattern>,
    /// Only tabs of the window.
    pub window_id: Option<i64>,
}

/// The properties `tabs.create` sets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CreateProps {
    /// The window (the current one when absent).
    pub window_id: Option<i64>,
    /// The position (the end when absent).
    pub index: Option<i64>,
    /// The URL to load.
    pub url: Option<String>,
    /// Make it active.
    pub active: Option<bool>,
    /// Pin it.
    pub pinned: Option<bool>,
    /// The opener.
    pub opener_tab_id: Option<i64>,
}

/// The properties `tabs.update` sets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateProps {
    /// A URL to load.
    pub url: Option<String>,
    /// Make it active.
    pub active: Option<bool>,
    /// Make it highlighted.
    pub highlighted: Option<bool>,
    /// Mute or unmute.
    pub muted: Option<bool>,
    /// The opener.
    pub opener_tab_id: Option<i64>,
    /// Pin or unpin.
    pub pinned: Option<bool>,
}

/// Smallest zoom factor (Chrome: 0.25).
pub const MIN_ZOOM: f64 = 0.25;
/// Largest zoom factor (Chrome: 5).
pub const MAX_ZOOM: f64 = 5.0;

/// The tabs of a browser session.
#[derive(Debug, Clone)]
pub struct TabModel {
    /// By id.
    pub tabs: BTreeMap<i64, Tab>,
    /// The tab order per window.
    pub windows: BTreeMap<i64, Vec<i64>>,
    /// The tab that hosts the calling extension context, for `getCurrent`.
    pub current_tab: Option<i64>,
    /// The window with focus.
    pub current_window: Option<i64>,
    /// The window focused last.
    pub last_focused_window: Option<i64>,
    /// The events the shell has not delivered.
    pub events: VecDeque<TabEvent>,
    /// Messages to content scripts, waiting for the shell.
    pub messages: VecDeque<Message>,
    /// The caps.
    pub limits: Limits,
    next_id: i64,
}

fn browser_url(raw: &str) -> Result<Url, ApiError> {
    let url = Url::parse(raw).map_err(|_| ApiError::BadRequest {
        message: "invalid URL",
    })?;
    if matches!(url.scheme(), "javascript" | "vbscript") {
        return Err(ApiError::BadRequest {
            message: "that URL scheme is not allowed",
        });
    }
    Ok(url)
}

fn glob_match(pattern: &str, text: &str) -> bool {
    // `*` matches any run; everything else is literal.
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    if let Some(first) = parts.first()
        && !rest.starts_with(first)
    {
        return false;
    }
    rest = &rest[parts.first().map_or(0, |p| p.len())..];
    for (i, part) in parts.iter().enumerate().skip(1) {
        if part.is_empty() {
            continue;
        }
        if i + 1 == parts.len() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

impl TabModel {
    /// An empty model.
    pub fn new(limits: Limits) -> TabModel {
        TabModel {
            tabs: BTreeMap::new(),
            windows: BTreeMap::new(),
            current_tab: None,
            current_window: None,
            last_focused_window: None,
            events: VecDeque::new(),
            messages: VecDeque::new(),
            limits,
            next_id: 1,
        }
    }

    /// Records an event for the shell.
    pub fn record_event(&mut self, tab_id: i64, kind: TabEventKind) {
        if self.events.len() >= self.limits.max_tabs.saturating_mul(4).max(1_000) {
            self.events.pop_front();
        }
        self.events.push_back(TabEvent { tab_id, kind });
    }

    /// Drains the event log.
    pub fn take_events(&mut self) -> Vec<TabEvent> {
        self.events.drain(..).collect()
    }

    /// Adds a window with no tabs (the windows model owns the window itself).
    pub fn add_window(&mut self, window_id: i64) {
        self.windows.entry(window_id).or_default();
    }

    /// The tabs of a window, in order.
    pub fn window_tabs(&self, window_id: i64) -> Vec<&Tab> {
        self.windows
            .get(&window_id)
            .map(|ids| ids.iter().filter_map(|id| self.tabs.get(id)).collect())
            .unwrap_or_default()
    }

    fn reindex(&mut self, window_id: i64) {
        if let Some(ids) = self.windows.get(&window_id) {
            for (index, id) in ids.iter().enumerate() {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.index = index as u32;
                }
            }
        }
    }

    /// Creates a tab.
    pub fn create(&mut self, props: &CreateProps) -> Result<Tab, ApiError> {
        if self.tabs.len() >= self.limits.max_tabs {
            return Err(ApiError::TooMany {
                what: "tabs",
                limit: self.limits.max_tabs,
            });
        }
        let window_id = props
            .window_id
            .or(self.current_window)
            .or_else(|| self.windows.keys().next().copied())
            .ok_or(ApiError::NotFound { what: "window" })?;
        if !self.windows.contains_key(&window_id) {
            return Err(ApiError::NotFound { what: "window" });
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let order = self.windows.entry(window_id).or_default();
        let index = match props.index {
            Some(i) if i >= 0 => (i as usize).min(order.len()),
            _ => order.len(),
        };
        order.insert(index, id);
        let active = props.active.unwrap_or(order.len() == 1);
        let mut tab = Tab {
            id,
            window_id,
            active,
            highlighted: active,
            pinned: props.pinned.unwrap_or(false),
            opener_tab_id: props.opener_tab_id,
            ..Tab::default()
        };
        if let Some(url) = &props.url {
            let parsed = browser_url(url)?;
            tab.pending_url = Some(parsed);
            tab.status = TabStatus::Loading;
        }
        if active {
            for other in self.tabs.values_mut().filter(|t| t.window_id == window_id) {
                other.active = false;
                other.highlighted = false;
            }
        }
        self.tabs.insert(id, tab.clone());
        self.reindex(window_id);
        self.current_window = Some(window_id);
        self.record_event(id, TabEventKind::Created);
        self.tabs
            .get(&id)
            .cloned()
            .ok_or(ApiError::NotFound { what: "tab" })
    }

    /// One tab.
    pub fn get(&self, id: i64) -> Result<&Tab, ApiError> {
        self.tabs.get(&id).ok_or(ApiError::NotFound { what: "tab" })
    }

    /// The tabs matching a query.
    pub fn query(&self, info: &QueryInfo) -> Vec<&Tab> {
        self.tabs
            .values()
            .filter(|tab| {
                info.active.is_none_or(|v| tab.active == v)
                    && info.audible.is_none_or(|v| tab.audible == v)
                    && info.discarded.is_none_or(|v| tab.discarded == v)
                    && info.frozen.is_none_or(|v| tab.frozen == v)
                    && info.highlighted.is_none_or(|v| tab.highlighted == v)
                    && info.muted.is_none_or(|v| tab.muted == v)
                    && info.pinned.is_none_or(|v| tab.pinned == v)
                    && info.window_id.is_none_or(|v| tab.window_id == v)
                    && info.group_id.is_none_or(|v| tab.group_id == Some(v))
                    && info.index.is_none_or(|v| i64::from(tab.index) == v)
                    && info.status.is_none_or(|v| tab.status == v)
                    && info
                        .current_window
                        .is_none_or(|v| (self.current_window == Some(tab.window_id)) == v)
                    && info
                        .last_focused_window
                        .is_none_or(|v| (self.last_focused_window == Some(tab.window_id)) == v)
                    && info.url.as_ref().is_none_or(|pattern| {
                        tab.url.as_ref().is_some_and(|url| pattern.matches(url))
                    })
                    && info.title.as_ref().is_none_or(|pattern| {
                        tab.title
                            .as_deref()
                            .is_some_and(|title| glob_match(pattern, title))
                    })
            })
            .collect()
    }

    /// Updates a tab.
    pub fn update(&mut self, id: i64, props: &UpdateProps) -> Result<Tab, ApiError> {
        let mut changed: Vec<&'static str> = Vec::new();
        if let Some(url) = &props.url {
            let parsed = browser_url(url)?;
            if let Some(tab) = self.tabs.get_mut(&id) {
                tab.pending_url = Some(parsed);
                tab.status = TabStatus::Loading;
            } else {
                return Err(ApiError::NotFound { what: "tab" });
            }
            changed.push("url");
        }
        let tab = self
            .tabs
            .get_mut(&id)
            .ok_or(ApiError::NotFound { what: "tab" })?;
        if let Some(muted) = props.muted
            && tab.muted != muted
        {
            tab.muted = muted;
            changed.push("mutedInfo");
        }
        if let Some(pinned) = props.pinned
            && tab.pinned != pinned
        {
            tab.pinned = pinned;
            changed.push("pinned");
        }
        if let Some(opener) = props.opener_tab_id
            && tab.opener_tab_id != Some(opener)
        {
            tab.opener_tab_id = Some(opener);
            changed.push("openerTabId");
        }
        if let Some(highlighted) = props.highlighted
            && tab.highlighted != highlighted
        {
            tab.highlighted = highlighted;
            changed.push("highlighted");
        }
        let activate = props.active == Some(true) && !tab.active;
        if activate {
            changed.push("active");
        }
        if activate {
            self.activate(id)?;
        }
        if !changed.is_empty() {
            self.record_event(id, TabEventKind::Updated(changed));
        }
        self.tabs
            .get(&id)
            .cloned()
            .ok_or(ApiError::NotFound { what: "tab" })
    }

    /// Makes a tab the active one of its window.
    pub fn activate(&mut self, id: i64) -> Result<(), ApiError> {
        let tab = self
            .tabs
            .get(&id)
            .ok_or(ApiError::NotFound { what: "tab" })?;
        let window = tab.window_id;
        let previous = self
            .tabs
            .values()
            .find(|t| t.window_id == window && t.active)
            .map(|t| t.id);
        for other in self.tabs.values_mut().filter(|t| t.window_id == window) {
            other.active = other.id == id;
        }
        self.current_tab = Some(id);
        self.record_event(id, TabEventKind::Activated { previous });
        Ok(())
    }

    /// Records that a tab navigated.
    pub fn navigate(&mut self, id: i64, url: Url, title: Option<String>) -> Result<(), ApiError> {
        let tab = self
            .tabs
            .get_mut(&id)
            .ok_or(ApiError::NotFound { what: "tab" })?;
        tab.url = Some(url);
        tab.pending_url = None;
        tab.status = TabStatus::Complete;
        tab.title = title;
        self.record_event(id, TabEventKind::Updated(vec!["url", "status"]));
        Ok(())
    }

    /// Sets a tab's title.
    pub fn set_title(&mut self, id: i64, title: String) -> Result<(), ApiError> {
        let tab = self
            .tabs
            .get_mut(&id)
            .ok_or(ApiError::NotFound { what: "tab" })?;
        let title = truncate_bytes(&title, self.limits.max_tab_title_bytes);
        tab.title = Some(title);
        self.record_event(id, TabEventKind::Updated(vec!["title"]));
        Ok(())
    }

    /// Removes tabs, returning how many were removed.
    pub fn remove(&mut self, ids: &[i64]) -> usize {
        let mut removed = 0;
        for id in ids {
            if let Some(tab) = self.tabs.remove(id) {
                if let Some(order) = self.windows.get_mut(&tab.window_id) {
                    order.retain(|t| t != id);
                }
                self.reindex(tab.window_id);
                self.record_event(
                    *id,
                    TabEventKind::Removed {
                        window_id: tab.window_id,
                        was_active: tab.active,
                    },
                );
                if tab.active
                    && let Some(next) = self
                        .windows
                        .get(&tab.window_id)
                        .and_then(|ids| ids.first().copied())
                {
                    let _ = self.activate(next);
                }
                if self.current_tab == Some(*id) {
                    self.current_tab = None;
                }
                removed += 1;
            }
        }
        removed
    }

    /// Moves tabs to `index` (Chrome: the position is adjusted when a tab moves down).
    pub fn move_tabs(
        &mut self,
        ids: &[i64],
        window_id: Option<i64>,
        index: i64,
    ) -> Result<(), ApiError> {
        if index < 0 {
            return Err(ApiError::BadRequest {
                message: "index must not be negative",
            });
        }
        for id in ids {
            let tab = self
                .tabs
                .get(id)
                .cloned()
                .ok_or(ApiError::NotFound { what: "tab" })?;
            let target_window = window_id.unwrap_or(tab.window_id);
            if !self.windows.contains_key(&target_window) {
                return Err(ApiError::NotFound { what: "window" });
            }
            let from_index = tab.index;
            let from_window = tab.window_id;
            if let Some(order) = self.windows.get_mut(&from_window) {
                order.retain(|t| t != id);
            }
            self.reindex(from_window);
            let order = self.windows.entry(target_window).or_default();
            let at = (index as usize).min(order.len());
            order.insert(at, *id);
            if let Some(t) = self.tabs.get_mut(id) {
                t.window_id = target_window;
            }
            self.reindex(target_window);
            let to_index = self.tabs.get(id).map(|t| t.index).unwrap_or(0);
            self.record_event(
                *id,
                TabEventKind::Moved {
                    from_index,
                    to_index,
                    from_window,
                    to_window: target_window,
                },
            );
        }
        Ok(())
    }

    /// Duplicates a tab at the next index.
    pub fn duplicate(&mut self, id: i64) -> Result<Tab, ApiError> {
        let source = self.get(id)?.clone();
        let props = CreateProps {
            window_id: Some(source.window_id),
            index: Some(i64::from(source.index) + 1),
            url: source.url.as_ref().map(Url::to_string),
            active: Some(true),
            pinned: Some(source.pinned),
            opener_tab_id: Some(id),
        };
        self.create(&props)
    }

    /// Discards tabs (or all tabs but the active one when `ids` is `None`).
    pub fn discard(&mut self, ids: Option<&[i64]>) -> usize {
        let targets: Vec<i64> = match ids {
            Some(ids) => ids.to_vec(),
            None => self
                .tabs
                .values()
                .filter(|t| !t.active && !t.discarded)
                .map(|t| t.id)
                .collect(),
        };
        let mut count = 0;
        for id in targets {
            if let Some(tab) = self.tabs.get_mut(&id)
                && !tab.discarded
            {
                tab.discarded = true;
                tab.status = TabStatus::Unloaded;
                self.record_event(id, TabEventKind::Updated(vec!["discarded", "status"]));
                count += 1;
            }
        }
        count
    }

    /// Highlights tabs in one window.
    pub fn highlight(&mut self, window_id: Option<i64>, ids: &[i64]) -> Result<(), ApiError> {
        let window = match window_id {
            Some(w) => w,
            None => ids
                .first()
                .and_then(|id| self.tabs.get(id))
                .map(|t| t.window_id)
                .ok_or(ApiError::NotFound { what: "tab" })?,
        };
        for id in ids {
            let tab = self
                .tabs
                .get(id)
                .ok_or(ApiError::NotFound { what: "tab" })?;
            if tab.window_id != window {
                return Err(ApiError::BadRequest {
                    message: "all tabs must be in one window",
                });
            }
        }
        for tab in self.tabs.values_mut().filter(|t| t.window_id == window) {
            tab.highlighted = ids.contains(&tab.id);
        }
        if let Some(id) = ids.first() {
            self.record_event(*id, TabEventKind::Highlighted);
        }
        Ok(())
    }

    /// The zoom factor of a tab.
    pub fn get_zoom(&self, id: i64) -> Result<f64, ApiError> {
        Ok(self.get(id)?.zoom)
    }

    /// Sets the zoom factor, 0.25 to 5.
    pub fn set_zoom(&mut self, id: i64, zoom: f64) -> Result<f64, ApiError> {
        if !(MIN_ZOOM..=MAX_ZOOM).contains(&zoom) || !zoom.is_finite() {
            return Err(ApiError::BadRequest {
                message: "zoom must be between 0.25 and 5",
            });
        }
        let tab = self
            .tabs
            .get_mut(&id)
            .ok_or(ApiError::NotFound { what: "tab" })?;
        let old = tab.zoom;
        tab.zoom = zoom;
        self.record_event(id, TabEventKind::ZoomChanged { old, new: zoom });
        Ok(zoom)
    }
}

fn truncate_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

/// Whether the extension may read a tab's URL and title: it holds `tabs` (Chrome also allows a
/// host permission or `activeTab`; the shell checks those through `permissions::can_access`).
pub fn can_read_url(ctx: &ExtensionContext) -> bool {
    ctx.declares_permission(&ApiPermission::Tabs)
}

/// A tab as Chrome's `Tab` object, with the URL fields only when allowed.
pub fn tab_to_value(tab: &Tab, can_read_url: bool) -> Value {
    let mut o = BTreeMap::new();
    o.insert("id".to_owned(), Value::Int(tab.id));
    o.insert("index".to_owned(), Value::Int(i64::from(tab.index)));
    o.insert("windowId".to_owned(), Value::Int(tab.window_id));
    if let Some(opener) = tab.opener_tab_id {
        o.insert("openerTabId".to_owned(), Value::Int(opener));
    }
    o.insert("active".to_owned(), Value::Bool(tab.active));
    o.insert("highlighted".to_owned(), Value::Bool(tab.highlighted));
    o.insert("pinned".to_owned(), Value::Bool(tab.pinned));
    o.insert("audible".to_owned(), Value::Bool(tab.audible));
    o.insert("muted".to_owned(), Value::Bool(tab.muted));
    o.insert("discarded".to_owned(), Value::Bool(tab.discarded));
    if let Some(group) = tab.group_id {
        o.insert("groupId".to_owned(), Value::Int(group));
    }
    if can_read_url {
        if let Some(url) = &tab.url {
            o.insert("url".to_owned(), Value::Str(url.to_string()));
        }
        if let Some(url) = &tab.pending_url {
            o.insert("pendingUrl".to_owned(), Value::Str(url.to_string()));
        }
        if let Some(title) = &tab.title {
            o.insert("title".to_owned(), Value::Str(title.clone()));
        }
        if let Some(favicon) = &tab.favicon_url {
            o.insert("favIconUrl".to_owned(), Value::Str(favicon.to_string()));
        }
    }
    o.insert(
        "status".to_owned(),
        Value::Str(tab.status.name().to_owned()),
    );
    o.insert("incognito".to_owned(), Value::Bool(tab.incognito));
    o.insert("frozen".to_owned(), Value::Bool(tab.frozen));
    o.insert("attention".to_owned(), Value::Bool(tab.attention));
    Value::Object(o)
}

fn query_info(object: &BTreeMap<String, Value>) -> Result<QueryInfo, ApiError> {
    let url = match field_str(object, "url")? {
        None => None,
        Some(raw) => Some(MatchPattern::parse(&raw).map_err(|_| ApiError::BadRequest {
            message: "invalid URL match pattern",
        })?),
    };
    let status = match field_str(object, "status")? {
        None => None,
        Some(s) => Some(match s.as_str() {
            "loading" => TabStatus::Loading,
            "complete" => TabStatus::Complete,
            "unloaded" => TabStatus::Unloaded,
            _ => {
                return Err(ApiError::BadRequest {
                    message: "invalid tab status",
                });
            }
        }),
    };
    Ok(QueryInfo {
        active: bool_of(field(object, "active")),
        audible: bool_of(field(object, "audible")),
        current_window: bool_of(field(object, "currentWindow")),
        discarded: bool_of(field(object, "discarded")),
        frozen: bool_of(field(object, "frozen")),
        group_id: field_int(object, "groupId")?,
        highlighted: bool_of(field(object, "highlighted")),
        index: field_int(object, "index")?,
        last_focused_window: bool_of(field(object, "lastFocusedWindow")),
        muted: bool_of(field(object, "muted")),
        pinned: bool_of(field(object, "pinned")),
        status,
        title: field_str(object, "title")?,
        url,
        window_id: field_int(object, "windowId")?,
    })
}

fn create_props(object: &BTreeMap<String, Value>) -> Result<CreateProps, ApiError> {
    Ok(CreateProps {
        window_id: field_int(object, "windowId")?,
        index: field_int(object, "index")?,
        url: field_str(object, "url")?,
        active: bool_of(field(object, "active")),
        pinned: bool_of(field(object, "pinned")),
        opener_tab_id: field_int(object, "openerTabId")?,
    })
}

fn update_props(object: &BTreeMap<String, Value>) -> Result<UpdateProps, ApiError> {
    Ok(UpdateProps {
        url: field_str(object, "url")?,
        active: bool_of(field(object, "active")),
        highlighted: bool_of(field(object, "highlighted")),
        muted: bool_of(field(object, "muted")),
        opener_tab_id: field_int(object, "openerTabId")?,
        pinned: bool_of(field(object, "pinned")),
    })
}

/// Handles one validated `tabs` call.
pub fn dispatch_tabs(
    state: &mut TabModel,
    ctx: &ExtensionContext,
    now: i64,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_tabs_inner(state, ctx, now, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_tabs_inner(
    state: &mut TabModel,
    ctx: &ExtensionContext,
    now: i64,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    if call.event().is_some() {
        return Ok(ApiResponse::EventAdded(true));
    }
    let readable = can_read_url(ctx);
    let current = state.current_tab;
    let response = match call.member {
        "get" => {
            let id = get_int(&call.args, 0, "tabId")?;
            ApiResponse::Ok(tab_to_value(state.get(id)?, readable))
        }
        "query" => {
            let info = get_object(&call.args, 0, "queryInfo")?;
            let query = query_info(&info)?;
            ApiResponse::Ok(Value::List(
                state
                    .query(&query)
                    .into_iter()
                    .map(|t| tab_to_value(t, readable))
                    .collect(),
            ))
        }
        "create" => {
            let props = get_object(&call.args, 0, "createProperties")?;
            let props = create_props(&props)?;
            ApiResponse::Ok(tab_to_value(&state.create(&props)?, readable))
        }
        "update" => {
            let id = get_opt_int(&call.args, 0, "tabId")?
                .or(current)
                .ok_or(ApiError::NotFound { what: "tab" })?;
            let props = get_object(&call.args, 1, "updateProperties")?;
            let props = update_props(&props)?;
            ApiResponse::Ok(tab_to_value(&state.update(id, &props)?, readable))
        }
        "remove" => {
            let ids: Vec<i64> = match call.args.first() {
                Some(Value::Int(i)) => vec![*i],
                Some(Value::List(items)) => items
                    .iter()
                    .map(|v| match v {
                        Value::Int(i) => Ok(*i),
                        _ => Err(ApiError::BadRequest {
                            message: "tab ids must be integers",
                        }),
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "tab ids are required",
                    });
                }
            };
            state.remove(&ids);
            ApiResponse::Ok(Value::Null)
        }
        "reload" => {
            let id = get_opt_int(&call.args, 0, "tabId")?
                .or(current)
                .ok_or(ApiError::NotFound { what: "tab" })?;
            let tab = state
                .tabs
                .get_mut(&id)
                .ok_or(ApiError::NotFound { what: "tab" })?;
            tab.status = TabStatus::Loading;
            state.record_event(id, TabEventKind::Updated(vec!["status"]));
            ApiResponse::Ok(Value::Null)
        }
        "duplicate" => {
            let id = get_int(&call.args, 0, "tabId")?;
            ApiResponse::Ok(tab_to_value(&state.duplicate(id)?, readable))
        }
        "move" => {
            let ids = match call.args.first() {
                Some(Value::Int(i)) => vec![*i],
                Some(Value::List(items)) => items
                    .iter()
                    .filter_map(|v| match v {
                        Value::Int(i) => Some(*i),
                        _ => None,
                    })
                    .collect(),
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "tab ids are required",
                    });
                }
            };
            let props = get_object(&call.args, 1, "moveProperties")?;
            let index = field_int(&props, "index")?.ok_or(ApiError::BadRequest {
                message: "index is required",
            })?;
            let window = field_int(&props, "windowId")?;
            state.move_tabs(&ids, window, index)?;
            ApiResponse::Ok(Value::Null)
        }
        "discard" => {
            let ids = match call.args.first() {
                Some(Value::Null) | None => None,
                Some(Value::Int(i)) => Some(vec![*i]),
                Some(Value::List(items)) => Some(
                    items
                        .iter()
                        .filter_map(|v| match v {
                            Value::Int(i) => Some(*i),
                            _ => None,
                        })
                        .collect(),
                ),
                _ => None,
            };
            state.discard(ids.as_deref());
            ApiResponse::Ok(Value::Null)
        }
        "highlight" => {
            let info = get_object(&call.args, 0, "highlightInfo")?;
            let window = field_int(&info, "windowId")?;
            let ids = match info.get("tabs") {
                Some(Value::Int(i)) => vec![*i],
                Some(Value::List(items)) => items
                    .iter()
                    .filter_map(|v| match v {
                        Value::Int(i) => Some(*i),
                        _ => None,
                    })
                    .collect(),
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "tabs are required",
                    });
                }
            };
            state.highlight(window, &ids)?;
            ApiResponse::Ok(Value::Null)
        }
        "getCurrent" => {
            let tab = match current {
                Some(id) => state.get(id)?,
                None => {
                    return Err(ApiError::NotFound {
                        what: "current tab",
                    });
                }
            };
            ApiResponse::Ok(tab_to_value(tab, readable))
        }
        "getZoom" => {
            let id = get_opt_int(&call.args, 0, "tabId")?
                .or(current)
                .ok_or(ApiError::NotFound { what: "tab" })?;
            ApiResponse::Ok(Value::Double(state.get_zoom(id)?))
        }
        "setZoom" => {
            let id = get_opt_int(&call.args, 0, "tabId")?
                .or(current)
                .ok_or(ApiError::NotFound { what: "tab" })?;
            let zoom = match call.args.get(1) {
                Some(Value::Double(d)) => *d,
                Some(Value::Int(i)) => *i as f64,
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "zoomFactor is required",
                    });
                }
            };
            ApiResponse::Ok(Value::Double(state.set_zoom(id, zoom)?))
        }
        "sendMessage" => {
            let id = get_int(&call.args, 0, "tabId")?;
            let payload = call.args.get(1).cloned().ok_or(ApiError::BadRequest {
                message: "message is required",
            })?;
            let options = match call.args.get(2) {
                Some(Value::Object(o)) => o.clone(),
                _ => BTreeMap::new(),
            };
            let frame = field_int(&options, "frameId")?;
            let document = field_str(&options, "documentId")?;
            let tab = state.get(id)?;
            let mut sender = MessageSender::from_extension(ctx);
            sender.tab = Some(tab.id);
            sender.frame_id = frame;
            sender.document_id = document;
            state.messages.push_back(super::runtime::Message {
                from: sender,
                to: None,
                port: None,
                payload,
                at: now,
            });
            ApiResponse::Ok(Value::Null)
        }
        "captureVisibleTab" => {
            return Err(ApiError::Unsupported {
                namespace: "tabs",
                member: "captureVisibleTab",
            });
        }
        "executeScript" => {
            return Err(ApiError::Unsupported {
                namespace: "tabs",
                member: "executeScript",
            });
        }
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "tabs",
                member: call.member,
            });
        }
    };
    Ok(response)
}

fn bool_of(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(b)) => Some(*b),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::dispatch::{ApiHost, InstallType, dispatch};
    use crate::api::registry::ApiRegistry;
    use crate::api::request::{ApiRequest, EventOp, validate};
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};

    fn ctx_with(permissions: &str) -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            format!(
                r#"{{"manifest_version":3,"name":"T","version":"1","permissions":[{permissions}]}}"#
            )
            .as_bytes(),
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn ctx() -> ExtensionContext {
        ctx_with("\"tabs\"")
    }

    fn model() -> TabModel {
        let mut m = TabModel::new(Limits::default());
        m.add_window(1);
        m.current_window = Some(1);
        m
    }

    fn call(
        m: &mut TabModel,
        ctx: &ExtensionContext,
        member: &str,
        args: Vec<Value>,
    ) -> ApiResponse {
        let request = ApiRequest::call("tabs", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_tabs(m, ctx, 0, &validated)
    }

    fn object(pairs: &[(&str, Value)]) -> Value {
        Value::Object(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        )
    }

    fn tab_value(response: &ApiResponse) -> &BTreeMap<String, Value> {
        match response {
            ApiResponse::Ok(Value::Object(o)) => o,
            other => panic!("expected a tab object, got {other:?}"),
        }
    }

    #[test]
    fn create_adds_a_tab_at_the_end() {
        let mut m = model();
        let t = m.create(&CreateProps::default()).unwrap();
        assert_eq!(t.index, 0);
        assert!(t.active);
        let second = m.create(&CreateProps::default()).unwrap();
        assert_eq!(second.index, 1);
        assert!(!second.active);
        assert_eq!(m.window_tabs(1).len(), 2);
    }

    #[test]
    fn create_at_an_index_inserts_there() {
        let mut m = model();
        m.create(&CreateProps::default()).unwrap();
        m.create(&CreateProps::default()).unwrap();
        let props = CreateProps {
            index: Some(0),
            ..CreateProps::default()
        };
        let t = m.create(&props).unwrap();
        assert_eq!(t.index, 0);
        assert_eq!(m.window_tabs(1).len(), 3);
    }

    #[test]
    fn create_with_a_url_is_pending_until_it_navigates() {
        let mut m = model();
        let props = CreateProps {
            url: Some("https://example.com/".into()),
            ..CreateProps::default()
        };
        let t = m.create(&props).unwrap();
        assert_eq!(t.status, TabStatus::Loading);
        assert!(t.url.is_none());
        assert!(t.pending_url.is_some());
        m.navigate(
            t.id,
            Url::parse("https://example.com/").unwrap(),
            Some("Example".into()),
        )
        .unwrap();
        let t = m.get(t.id).unwrap();
        assert_eq!(t.status, TabStatus::Complete);
        assert_eq!(t.title.as_deref(), Some("Example"));
    }

    #[test]
    fn create_refuses_a_javascript_url() {
        let mut m = model();
        let props = CreateProps {
            url: Some("javascript:alert(1)".into()),
            ..CreateProps::default()
        };
        assert!(m.create(&props).is_err());
    }

    #[test]
    fn the_tab_cap_is_enforced() {
        let mut m = model();
        m.limits.max_tabs = 1;
        m.create(&CreateProps::default()).unwrap();
        assert!(matches!(
            m.create(&CreateProps::default()),
            Err(ApiError::TooMany { .. })
        ));
    }

    #[test]
    fn query_filters_on_every_field() {
        let mut m = model();
        m.add_window(2);
        let a = m
            .create(&CreateProps {
                active: Some(true),
                ..CreateProps::default()
            })
            .unwrap();
        m.navigate(
            a.id,
            Url::parse("https://a.example/x").unwrap(),
            Some("Alpha".into()),
        )
        .unwrap();
        let b = m
            .create(&CreateProps {
                pinned: Some(true),
                window_id: Some(2),
                active: Some(true),
                ..CreateProps::default()
            })
            .unwrap();
        m.navigate(
            b.id,
            Url::parse("https://b.example/y").unwrap(),
            Some("Beta".into()),
        )
        .unwrap();
        assert_eq!(
            m.query(&QueryInfo {
                active: Some(true),
                ..QueryInfo::default()
            })
            .len(),
            2
        );
        assert_eq!(
            m.query(&QueryInfo {
                pinned: Some(true),
                ..QueryInfo::default()
            })
            .len(),
            1
        );
        assert_eq!(
            m.query(&QueryInfo {
                window_id: Some(2),
                ..QueryInfo::default()
            })
            .len(),
            1
        );
        assert_eq!(
            m.query(&QueryInfo {
                title: Some("Al*".into()),
                ..QueryInfo::default()
            })
            .len(),
            1
        );
        let pattern = MatchPattern::parse("https://a.example/*").unwrap();
        assert_eq!(
            m.query(&QueryInfo {
                url: Some(pattern),
                ..QueryInfo::default()
            })
            .len(),
            1
        );
        assert_eq!(
            m.query(&QueryInfo {
                index: Some(0),
                ..QueryInfo::default()
            })
            .len(),
            2
        );
        assert_eq!(
            m.query(&QueryInfo {
                current_window: Some(true),
                ..QueryInfo::default()
            })
            .len(),
            1
        );
    }

    #[test]
    fn query_never_matches_a_missing_field() {
        let mut m = model();
        m.create(&CreateProps::default()).unwrap();
        let pattern = MatchPattern::parse("https://a.example/*").unwrap();
        assert!(
            m.query(&QueryInfo {
                url: Some(pattern),
                ..QueryInfo::default()
            })
            .is_empty()
        );
    }

    #[test]
    fn update_sets_active_muted_pinned_and_url() {
        let mut m = model();
        let a = m.create(&CreateProps::default()).unwrap();
        let b = m.create(&CreateProps::default()).unwrap();
        let props = UpdateProps {
            active: Some(true),
            muted: Some(true),
            pinned: Some(true),
            url: Some("https://example.com/".into()),
            ..UpdateProps::default()
        };
        let updated = m.update(b.id, &props).unwrap();
        assert!(updated.active);
        assert!(updated.muted);
        assert!(updated.pinned);
        assert!(!m.get(a.id).unwrap().active);
        let events = m.take_events();
        assert!(
            events
                .iter()
                .any(|e| matches!(&e.kind, TabEventKind::Activated { .. }))
        );
        assert!(events.iter().any(
            |e| matches!(&e.kind, TabEventKind::Updated(fields) if fields.contains(&"mutedInfo"))
        ));
    }

    #[test]
    fn update_of_an_unknown_tab_is_refused() {
        let mut m = model();
        assert!(matches!(
            m.update(99, &UpdateProps::default()),
            Err(ApiError::NotFound { .. })
        ));
    }

    #[test]
    fn remove_reindexes_and_activates_the_next() {
        let mut m = model();
        let a = m.create(&CreateProps::default()).unwrap();
        let b = m.create(&CreateProps::default()).unwrap();
        let c = m.create(&CreateProps::default()).unwrap();
        m.activate(b.id).unwrap();
        assert_eq!(m.remove(&[b.id]), 1);
        assert_eq!(m.window_tabs(1).len(), 2);
        assert_eq!(m.get(a.id).unwrap().index, 0);
        assert_eq!(m.get(c.id).unwrap().index, 1);
        assert!(m.get(a.id).unwrap().active);
    }

    #[test]
    fn remove_of_an_unknown_tab_counts_zero() {
        let mut m = model();
        assert_eq!(m.remove(&[42]), 0);
    }

    #[test]
    fn move_reorders_and_moves_between_windows() {
        let mut m = model();
        m.add_window(2);
        let a = m.create(&CreateProps::default()).unwrap();
        let b = m.create(&CreateProps::default()).unwrap();
        m.move_tabs(&[b.id], None, 0).unwrap();
        assert_eq!(
            m.window_tabs(1).iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![b.id, a.id]
        );
        m.move_tabs(&[b.id], Some(2), 0).unwrap();
        assert_eq!(m.window_tabs(2).len(), 1);
        assert_eq!(m.get(b.id).unwrap().window_id, 2);
    }

    #[test]
    fn move_refuses_a_negative_index() {
        let mut m = model();
        let a = m.create(&CreateProps::default()).unwrap();
        assert!(m.move_tabs(&[a.id], None, -1).is_err());
    }

    #[test]
    fn duplicate_copies_the_tab_next_to_it() {
        let mut m = model();
        let a = m
            .create(&CreateProps {
                url: Some("https://a.example/".into()),
                pinned: Some(true),
                ..CreateProps::default()
            })
            .unwrap();
        let copy = m.duplicate(a.id).unwrap();
        assert!(copy.pinned);
        assert_eq!(copy.opener_tab_id, Some(a.id));
        assert_eq!(copy.index, 1);
    }

    #[test]
    fn discard_marks_tabs_unloaded() {
        let mut m = model();
        let a = m.create(&CreateProps::default()).unwrap();
        let b = m.create(&CreateProps::default()).unwrap();
        assert_eq!(m.discard(Some(&[a.id])), 1);
        assert!(m.get(a.id).unwrap().discarded);
        assert_eq!(m.get(a.id).unwrap().status, TabStatus::Unloaded);
        assert_eq!(m.discard(None), 1);
        assert!(m.get(b.id).unwrap().discarded);
        assert_eq!(m.discard(None), 0);
    }

    #[test]
    fn highlight_only_touches_one_window() {
        let mut m = model();
        m.add_window(2);
        let a = m.create(&CreateProps::default()).unwrap();
        let b = m.create(&CreateProps::default()).unwrap();
        m.highlight(Some(1), &[a.id]).unwrap();
        assert!(m.get(a.id).unwrap().highlighted);
        assert!(!m.get(b.id).unwrap().highlighted);
        assert!(m.highlight(Some(2), &[a.id]).is_err());
    }

    #[test]
    fn zoom_is_kept_per_tab_and_bounded() {
        let mut m = model();
        let a = m.create(&CreateProps::default()).unwrap();
        assert_eq!(m.get_zoom(a.id).unwrap(), 1.0);
        m.set_zoom(a.id, 2.5).unwrap();
        assert_eq!(m.get_zoom(a.id).unwrap(), 2.5);
        assert!(m.set_zoom(a.id, 0.24).is_err());
        assert!(m.set_zoom(a.id, 5.1).is_err());
        assert!(m.set_zoom(a.id, f64::NAN).is_err());
    }

    #[test]
    fn the_title_is_capped() {
        let mut m = model();
        m.limits.max_tab_title_bytes = 4;
        let a = m.create(&CreateProps::default()).unwrap();
        m.set_title(a.id, "abcdefgh".into()).unwrap();
        assert_eq!(m.get(a.id).unwrap().title.as_deref(), Some("abcd"));
    }

    #[test]
    fn events_are_bounded() {
        let mut m = model();
        m.limits.max_tabs = 1;
        m.create(&CreateProps::default()).unwrap();
        for _ in 0..2_000 {
            m.record_event(1, TabEventKind::Created);
        }
        assert_eq!(m.take_events().len(), 1_000);
    }

    #[test]
    fn the_url_fields_are_hidden_without_the_tabs_permission() {
        let mut m = model();
        let a = m.create(&CreateProps::default()).unwrap();
        m.navigate(
            a.id,
            Url::parse("https://a.example/").unwrap(),
            Some("A".into()),
        )
        .unwrap();
        let without = ctx_with("");
        let response = call(&mut m, &without, "get", vec![Value::Int(a.id)]);
        let o = tab_value(&response);
        assert!(!o.contains_key("url"));
        assert!(!o.contains_key("title"));
        let with = ctx();
        let response = call(&mut m, &with, "get", vec![Value::Int(a.id)]);
        let o = tab_value(&response);
        assert!(o.contains_key("url"));
        assert!(o.contains_key("title"));
    }

    #[test]
    fn the_query_handler_returns_a_list() {
        let mut m = model();
        m.create(&CreateProps::default()).unwrap();
        let response = call(
            &mut m,
            &ctx(),
            "query",
            vec![object(&[("active", Value::Bool(true))])],
        );
        let ApiResponse::Ok(Value::List(items)) = response else {
            panic!("list")
        };
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn an_invalid_query_pattern_is_refused() {
        let mut m = model();
        let response = call(
            &mut m,
            &ctx(),
            "query",
            vec![object(&[("url", Value::Str("nope".into()))])],
        );
        assert!(response.is_error());
    }

    #[test]
    fn the_create_update_remove_handlers_change_the_model() {
        let mut m = model();
        let response = call(
            &mut m,
            &ctx(),
            "create",
            vec![object(&[("url", Value::Str("https://a.example/".into()))])],
        );
        let o = tab_value(&response);
        let id = match o.get("id") {
            Some(Value::Int(i)) => *i,
            _ => panic!("id"),
        };
        let response = call(
            &mut m,
            &ctx(),
            "update",
            vec![Value::Int(id), object(&[("pinned", Value::Bool(true))])],
        );
        let o = tab_value(&response);
        assert_eq!(o.get("pinned"), Some(&Value::Bool(true)));
        let response = call(&mut m, &ctx(), "remove", vec![Value::Int(id)]);
        assert_eq!(response, ApiResponse::Ok(Value::Null));
        assert!(m.tabs.is_empty());
    }

    #[test]
    fn get_current_and_zoom_use_the_current_tab() {
        let mut m = model();
        let a = m.create(&CreateProps::default()).unwrap();
        m.current_tab = Some(a.id);
        assert!(!call(&mut m, &ctx(), "getCurrent", Vec::new()).is_error());
        assert_eq!(
            call(&mut m, &ctx(), "getZoom", vec![Value::Null]),
            ApiResponse::Ok(Value::Double(1.0))
        );
        assert_eq!(
            call(
                &mut m,
                &ctx(),
                "setZoom",
                vec![Value::Null, Value::Double(2.0)]
            ),
            ApiResponse::Ok(Value::Double(2.0))
        );
    }

    #[test]
    fn send_message_queues_a_message_for_the_tab() {
        let mut m = model();
        let a = m.create(&CreateProps::default()).unwrap();
        let response = call(
            &mut m,
            &ctx(),
            "sendMessage",
            vec![
                Value::Int(a.id),
                Value::Str("hi".into()),
                object(&[("frameId", Value::Int(3))]),
            ],
        );
        assert_eq!(response, ApiResponse::Ok(Value::Null));
        assert_eq!(m.messages.len(), 1);
        let message = m.messages.front().unwrap();
        assert_eq!(message.from.tab, Some(a.id));
        assert_eq!(message.from.frame_id, Some(3));
    }

    #[test]
    fn capture_and_execute_script_are_unsupported_here() {
        let mut m = model();
        assert!(call(&mut m, &ctx(), "captureVisibleTab", vec![]).is_error());
        assert!(
            call(
                &mut m,
                &ctx(),
                "executeScript",
                vec![Value::Null, object(&[])]
            )
            .is_error()
        );
    }

    #[test]
    fn the_dispatch_router_reaches_tabs() {
        struct Host {
            tabs: TabModel,
            ctx: ExtensionContext,
        }
        impl ApiHost for Host {
            fn tabs(&mut self) -> Option<&mut TabModel> {
                Some(&mut self.tabs)
            }
            fn extension(&self) -> &ExtensionContext {
                &self.ctx
            }
            fn now(&self) -> i64 {
                0
            }
        }
        let mut host = Host {
            tabs: model(),
            ctx: ctx(),
        };
        let response = dispatch(
            &mut host,
            &ApiRegistry::new(),
            &ApiRequest::call("tabs", "create", vec![object(&[])]),
        );
        assert!(!response.is_error());
    }

    #[test]
    fn an_event_call_is_accepted() {
        let mut m = model();
        let request = ApiRequest::event(
            "tabs",
            "onCreated",
            EventOp::AddListener,
            crate::api::request::CallbackId(1),
        );
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        assert_eq!(
            dispatch_tabs(&mut m, &ctx(), 0, &validated),
            ApiResponse::EventAdded(true)
        );
    }
}
