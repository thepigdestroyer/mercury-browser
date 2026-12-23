// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Essentials (MA18): the pinned sites a window shows in every workspace.
//!
//! A pin has a home URL (where clicking it goes), a title and at most one tab. The pin's tab
//! belongs to no workspace: it is shared by all of them, so the window refuses to put it in one.

use std::collections::HashSet;

use mercury_settings::MAX_TITLE_BYTES;

use crate::workspace::{MAX_WORKSPACE_ID, WorkspaceError, clean_home_url, clean_text};

/// The most Essentials pins one window holds (the session file's limit too).
pub const MAX_ESSENTIALS: usize = 32;

/// Names an Essentials pin for the life of a profile: ids are never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EssentialId(u64);

impl EssentialId {
    /// The id with `value` (the number stored in the session file).
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The number stored in the session file.
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// One pinned site shared by every workspace of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Essential {
    id: EssentialId,
    home_url: String,
    title: String,
    tab: Option<u64>,
}

impl Essential {
    /// The pin's id.
    pub fn id(&self) -> EssentialId {
        self.id
    }

    /// Where the pin goes when clicked.
    pub fn home_url(&self) -> &str {
        &self.home_url
    }

    /// The name shown.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The live tab of the pin, if it is open.
    pub fn tab(&self) -> Option<u64> {
        self.tab
    }
}

/// An Essentials pin read from a saved session, to be made again.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RestoredEssential {
    /// The saved id, honoured only if it is free and at most [`MAX_WORKSPACE_ID`].
    pub id_hint: Option<u64>,
    /// The saved home URL; an unusable one is refused.
    pub home_url: String,
    /// The saved title; empty gives the URL's host.
    pub title: String,
}

/// A window's Essentials pins, in display order.
#[derive(Debug, Clone)]
pub struct EssentialsBook {
    items: Vec<Essential>,
    next_id: u64,
    /// Tabs that belong to a workspace; a pin may not hold one. The window keeps it current
    /// before handing out [`essentials_mut`](crate::WindowWorkspaces::essentials_mut).
    reserved: HashSet<u64>,
}

impl Default for EssentialsBook {
    fn default() -> Self {
        Self::new()
    }
}

impl EssentialsBook {
    /// An empty book; the first pin gets id 1.
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            next_id: 1,
            reserved: HashSet::new(),
        }
    }

    /// The pins, in display order.
    pub fn items(&self) -> &[Essential] {
        &self.items
    }

    /// How many pins there are.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there is no pin.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The pin with `id`, if any.
    pub fn get(&self, id: EssentialId) -> Option<&Essential> {
        self.items.iter().find(|item| item.id == id)
    }

    fn position(&self, id: EssentialId) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }

    /// Adds a pin at the end. The title is cleaned; an empty one becomes the URL's host.
    pub fn add(&mut self, home_url: &str, title: &str) -> Result<EssentialId, WorkspaceError> {
        self.push(home_url, title, None)
    }

    /// Like [`add`](Self::add) for a pin read from a file: the id hint if it is free and in
    /// range.
    pub fn restore(&mut self, spec: RestoredEssential) -> Result<EssentialId, WorkspaceError> {
        self.push(&spec.home_url, &spec.title, spec.id_hint)
    }

    fn push(
        &mut self,
        home_url: &str,
        title: &str,
        id_hint: Option<u64>,
    ) -> Result<EssentialId, WorkspaceError> {
        if self.items.len() >= MAX_ESSENTIALS {
            return Err(WorkspaceError::TooManyEssentials);
        }
        let home_url = clean_home_url(home_url)?;
        // Ids start at 1 (0 is no pin), stay within Slint's `int`, and are never shared.
        let hint = id_hint.filter(|hint| {
            (1..=MAX_WORKSPACE_ID).contains(hint) && self.get(EssentialId(*hint)).is_none()
        });
        let id = match hint {
            Some(hint) => hint,
            None if self.next_id <= MAX_WORKSPACE_ID => self.next_id,
            None => return Err(WorkspaceError::IdsExhausted),
        };
        let title = clean_text(title, MAX_TITLE_BYTES).unwrap_or_else(|| default_title(&home_url));
        self.items.push(Essential {
            id: EssentialId(id),
            home_url,
            title,
            tab: None,
        });
        // A hint below the counter (an id that was freed) leaves it alone; one above raises it.
        self.next_id = self.next_id.max(id + 1);
        Ok(EssentialId(id))
    }

    /// Takes a pin out; its tab is freed.
    pub fn remove(&mut self, id: EssentialId) -> Option<Essential> {
        let index = self.position(id)?;
        Some(self.items.remove(index))
    }

    /// Changes where the pin goes. The title stays; a bad URL changes nothing.
    pub fn edit_home_url(&mut self, id: EssentialId, home_url: &str) -> Result<(), WorkspaceError> {
        let index = self.position(id).ok_or(WorkspaceError::EssentialNotFound)?;
        self.items[index].home_url = clean_home_url(home_url)?;
        Ok(())
    }

    /// Changes the name shown; an empty one becomes the URL's host.
    pub fn rename(&mut self, id: EssentialId, title: &str) -> Result<(), WorkspaceError> {
        let index = self.position(id).ok_or(WorkspaceError::EssentialNotFound)?;
        let home_url = self.items[index].home_url.clone();
        self.items[index].title =
            clean_text(title, MAX_TITLE_BYTES).unwrap_or_else(|| default_title(&home_url));
        Ok(())
    }

    /// Gives the pin `tab`; a pin that had it loses it. A tab that is in a workspace is refused.
    pub fn attach_tab(&mut self, id: EssentialId, tab: u64) -> Result<(), WorkspaceError> {
        if self.position(id).is_none() {
            return Err(WorkspaceError::EssentialNotFound);
        }
        if self.reserved.contains(&tab) {
            return Err(WorkspaceError::TabInWorkspace);
        }
        for item in &mut self.items {
            if item.tab == Some(tab) {
                item.tab = None;
            }
        }
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.tab = Some(tab);
        }
        Ok(())
    }

    /// Takes the pin's tab away, if it has one.
    pub fn detach_tab(&mut self, id: EssentialId) -> Option<u64> {
        let item = self.items.iter_mut().find(|item| item.id == id)?;
        item.tab.take()
    }

    /// The pin whose tab is `tab`, if any.
    pub fn essential_of_tab(&self, tab: u64) -> Option<EssentialId> {
        self.items
            .iter()
            .find(|item| item.tab == Some(tab))
            .map(|item| item.id)
    }

    /// Puts the pins in the order of `order`; pins it does not name keep their relative order
    /// after the named ones; unknown ids are ignored.
    pub fn reorder_to_match(&mut self, order: &[EssentialId]) {
        let mut rest = std::mem::take(&mut self.items);
        let mut named = Vec::with_capacity(rest.len());
        for id in order {
            if let Some(index) = rest.iter().position(|item| item.id == *id) {
                named.push(rest.remove(index));
            }
        }
        named.extend(rest);
        self.items = named;
    }

    /// The id the next pin without a hint gets (at least 1).
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Makes sure the next id is at least `floor`, but never above [`MAX_WORKSPACE_ID`].
    pub fn raise_next_id(&mut self, floor: u64) {
        self.next_id = self.next_id.max(floor.min(MAX_WORKSPACE_ID));
    }

    /// Replaces the tabs a pin may not hold (the tabs of the window's workspaces).
    pub(crate) fn reserve_tabs(&mut self, tabs: impl IntoIterator<Item = u64>) {
        self.reserved = tabs.into_iter().collect();
    }
}

/// A pin's default title: the URL's host, or the URL itself when it has none (`file:`).
pub(crate) fn default_title(home_url: &str) -> String {
    url::Url::parse(home_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| home_url.to_owned())
}
