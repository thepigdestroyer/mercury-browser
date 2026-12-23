// SPDX-License-Identifier: MPL-2.0
use std::time::SystemTime;

use crate::page_request::PageRequests;
use crate::site_security::TabSiteSecurity;
use crate::{BrowserCommand, BrowserEvent, BrowserState, GroupId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabId(u64);

impl TabId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Whether a newly opened tab is selected or opened behind the active tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabActivation {
    Foreground,
    Background,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum InitialUrl {
    /// The tab's web view has not been created; it will start at this URL, or blank.
    Pending(Option<String>),
    Taken,
}

#[derive(Debug)]
pub struct Tab {
    id: TabId,
    state: BrowserState,
    initial_url: InitialUrl,
    engine_ready: bool,
    /// A restored tab whose page is not created until the tab is first selected.
    load_deferred: bool,
    opened_by_page: bool,
    // dialogs
    page_requests: PageRequests,
    // site security
    site_security: TabSiteSecurity,
    // tabs-plus
    pinned: bool,
    // groups-core
    group: Option<GroupId>,
    unread: bool,
    crashed: bool,
    /// The controller's activation count when the tab was last the active tab (0: never).
    last_shown: u64,
    // tab-organise-1
    /// The user unloaded the tab: no web view until it is selected again.
    unloaded: bool,
    /// When the tab last became active (or was restored); `None` until the window stamps it.
    last_active_at: Option<SystemTime>,
    /// The tab that opened it (a link's opener, or the tab that was active for a new tab).
    opener: Option<TabId>,
}

impl Tab {
    pub fn new(id: TabId, state: BrowserState) -> Self {
        Self {
            id,
            state,
            initial_url: InitialUrl::Pending(None),
            engine_ready: false,
            load_deferred: false,
            opened_by_page: false,
            page_requests: PageRequests::default(),
            site_security: TabSiteSecurity::default(),
            pinned: false,
            group: None,
            unread: false,
            crashed: false,
            last_shown: 0,
            unloaded: false,
            last_active_at: None,
            opener: None,
        }
    }

    pub(crate) fn opened_by_page(id: TabId, state: BrowserState) -> Self {
        Self {
            opened_by_page: true,
            ..Self::new(id, state)
        }
    }

    /// True for a tab a page opened (`window.open`, `target=_blank`).
    pub const fn is_opened_by_page(&self) -> bool {
        self.opened_by_page
    }

    pub const fn id(&self) -> TabId {
        self.id
    }

    pub const fn state(&self) -> &BrowserState {
        &self.state
    }

    /// True once the engine has reported the tab's first address or history change, which
    /// means its browsing context exists and commands for it can be dispatched. A tab whose
    /// web view is about to be (re)created with a pending initial URL is never ready.
    pub const fn is_engine_ready(&self) -> bool {
        self.engine_ready && !matches!(self.initial_url, InitialUrl::Pending(Some(_)))
    }

    pub(crate) fn state_mut(&mut self) -> &mut BrowserState {
        &mut self.state
    }

    pub(crate) fn mark_engine_ready(&mut self) {
        self.engine_ready = true;
    }

    /// Replaces the initial URL; returns false once the URL has been taken.
    pub(crate) fn set_initial_url(&mut self, url: String) -> bool {
        match &mut self.initial_url {
            InitialUrl::Pending(initial_url) => {
                *initial_url = Some(url);
                true
            }
            InitialUrl::Taken => false,
        }
    }

    /// Makes `url` the pending initial URL even if the previous one was taken, so the engine
    /// replaces the tab's web view with a new one.
    pub(crate) fn replace_initial_url(&mut self, url: String) {
        self.initial_url = InitialUrl::Pending(Some(url));
        // dialogs: the web view that asked is about to be replaced.
        self.page_requests.forget_all();
    }

    /// The initial URL waiting for the engine, if any (`site-settings-ui`: per-site rules for a
    /// tab whose page does not exist yet).
    pub(crate) const fn pending_initial_url(&self) -> Option<&String> {
        match &self.initial_url {
            InitialUrl::Pending(Some(url)) => Some(url),
            InitialUrl::Pending(None) | InitialUrl::Taken => None,
        }
    }

    /// Hands the initial URL to the engine, which creates a fresh web view for it; that web
    /// view has reported nothing yet, so the tab is no longer engine-ready.
    pub(crate) fn take_initial_url(&mut self) -> Option<String> {
        let initial_url = match std::mem::replace(&mut self.initial_url, InitialUrl::Taken) {
            InitialUrl::Pending(initial_url) => initial_url,
            InitialUrl::Taken => None,
        }?;
        self.engine_ready = false;
        // dialogs: requests belonged to the web view being replaced.
        self.page_requests.forget_all();
        // media session
        self.state.forget_media();
        Some(initial_url)
    }

    // dialogs
    /// The tab's web view is about to be replaced; requests still arriving come from the old one.
    pub(crate) const fn is_awaiting_replacement(&self) -> bool {
        matches!(self.initial_url, InitialUrl::Pending(Some(_)))
    }

    pub(crate) const fn page_requests(&self) -> &PageRequests {
        &self.page_requests
    }

    pub(crate) fn page_requests_mut(&mut self) -> &mut PageRequests {
        &mut self.page_requests
    }

    // site security
    pub(crate) const fn site_security(&self) -> &TabSiteSecurity {
        &self.site_security
    }

    pub(crate) fn site_security_mut(&mut self) -> &mut TabSiteSecurity {
        &mut self.site_security
    }

    // tabs-plus
    /// True for a pinned tab. Pinned tabs always come first in the strip.
    pub const fn is_pinned(&self) -> bool {
        self.pinned
    }

    pub(crate) fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
    }

    // groups-core
    /// The group the tab belongs to. Pinned tabs never have one.
    pub const fn group(&self) -> Option<GroupId> {
        self.group
    }

    /// Something happened to the tab in the background since the user last saw it: its page
    /// finished loading, or its title or icon changed. Cleared when the tab becomes the active tab.
    pub const fn is_unread(&self) -> bool {
        self.unread
    }

    /// The tab's page crashed and has not started a new document since.
    pub const fn has_crashed(&self) -> bool {
        self.crashed
    }

    /// The controller's activation count when the tab was last the active tab; 0 if it never
    /// was. A larger number is more recent.
    pub(crate) const fn last_shown(&self) -> u64 {
        self.last_shown
    }

    // tab-organise-1
    /// When the tab last became active, as the activation count; 0 if it never was.
    pub const fn activation_count(&self) -> u64 {
        self.last_shown
    }

    pub(crate) fn set_group(&mut self, group: Option<GroupId>) {
        self.group = group;
    }

    // tab-organise-1
    /// True for a tab the user unloaded: its web view is gone, its address, title, icon, zoom,
    /// group and pinned state stay, and selecting it loads the page again.
    pub const fn is_unloaded(&self) -> bool {
        self.unloaded
    }

    /// Drops the tab's page but keeps everything the strip shows; the engine closes the web
    /// view the way it does for a restored tab that was never selected. The media state goes
    /// with the page: an unloaded tab is not playing, so it is no longer exempt from auto-close.
    pub(crate) fn mark_unloaded(&mut self) {
        self.unloaded = true;
        self.load_deferred = true;
        self.engine_ready = false;
        self.state.forget_media();
    }

    /// The tab is selected again: its page is created at its address.
    pub(crate) fn mark_reloaded(&mut self) {
        self.unloaded = false;
        self.load_deferred = false;
    }

    /// When the tab last became active, if the window ever stamped it.
    pub const fn last_active_at(&self) -> Option<SystemTime> {
        self.last_active_at
    }

    pub(crate) fn set_last_active(&mut self, now: SystemTime) {
        self.last_active_at = Some(now);
    }

    /// The tab that opened this one, if it is still known.
    pub const fn opener(&self) -> Option<TabId> {
        self.opener
    }

    pub(crate) fn set_opener(&mut self, opener: Option<TabId>) {
        self.opener = opener;
    }

    pub(crate) fn set_unread(&mut self, unread: bool) {
        self.unread = unread;
    }

    pub(crate) fn set_crashed(&mut self, crashed: bool) {
        self.crashed = crashed;
    }

    pub(crate) fn set_last_shown(&mut self, last_shown: u64) {
        self.last_shown = last_shown;
    }

    /// Whether the tab was restored and its page has not been created yet.
    pub(crate) const fn is_load_deferred(&self) -> bool {
        self.load_deferred
    }

    pub(crate) fn defer_load(&mut self) {
        self.load_deferred = true;
    }

    /// The engine is about to create the tab's page; from now on it loads like any other tab.
    pub(crate) fn end_load_deferral(&mut self) {
        self.load_deferred = false;
    }
}

/// A tab to put back from a saved session or the list of closed tabs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredTab {
    /// The address to load; `None` for a new-tab page.
    pub url: Option<String>,
    /// Shown in the tab strip until the page reports its own title.
    pub title: String,
    pub zoom_percent: u16,
    // tabs-plus
    /// Opens pinned, inside the pinned group.
    pub pinned: bool,
    // tab-organise-1
    /// When the tab last was active in the run it was saved from, if known: the auto-close
    /// sweep ages a restored tab from it, never from "now". `None` for a fresh tab.
    pub last_active: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabCommand {
    tab_id: TabId,
    command: BrowserCommand,
}

impl TabCommand {
    pub const fn new(tab_id: TabId, command: BrowserCommand) -> Self {
        Self { tab_id, command }
    }

    pub const fn tab_id(&self) -> TabId {
        self.tab_id
    }

    pub fn into_command(self) -> BrowserCommand {
        self.command
    }

    pub const fn command(&self) -> &BrowserCommand {
        &self.command
    }

    pub(crate) fn command_mut(&mut self) -> &mut BrowserCommand {
        &mut self.command
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabEvent {
    tab_id: TabId,
    event: BrowserEvent,
}

impl TabEvent {
    pub const fn new(tab_id: TabId, event: BrowserEvent) -> Self {
        Self { tab_id, event }
    }

    pub const fn tab_id(&self) -> TabId {
        self.tab_id
    }

    pub fn into_event(self) -> BrowserEvent {
        self.event
    }
}
