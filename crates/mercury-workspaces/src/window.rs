// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! One window's workspaces (MA61): the ordered named tab sets, the active one and the shared
//! Essentials book.
//!
//! Every ordinary tab is in exactly one workspace; an Essentials pin's tab is in none (it is
//! shown in all of them). The methods here keep that true, so callers hand in tab ids and ids
//! without checking them first. A window always has at least one workspace.

use std::collections::HashSet;

use crate::essentials::{EssentialId, EssentialsBook};
use crate::workspace::{
    MAX_WORKSPACE_ID, MAX_WORKSPACES, WorkspaceError, WorkspaceIcon, WorkspaceId,
    clean_workspace_name,
};

/// One workspace of a window: its name, icon, tabs and the tab it showed last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    id: WorkspaceId,
    name: String,
    icon: WorkspaceIcon,
    tabs: Vec<u64>,
    active: Option<u64>,
}

impl Workspace {
    pub(crate) fn new(id: WorkspaceId, name: String, icon: WorkspaceIcon) -> Self {
        Self {
            id,
            name,
            icon,
            tabs: Vec::new(),
            active: None,
        }
    }

    /// The workspace's id.
    pub fn id(&self) -> WorkspaceId {
        self.id
    }

    /// The name shown.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The icon shown.
    pub fn icon(&self) -> WorkspaceIcon {
        self.icon
    }

    /// The tabs, in strip order.
    pub fn tabs(&self) -> &[u64] {
        &self.tabs
    }

    /// How many tabs there are.
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// Whether the workspace has no tab.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Whether `tab` is here.
    pub fn contains(&self, tab: u64) -> bool {
        self.tabs.contains(&tab)
    }

    /// Where `tab` is in the strip, if it is here.
    pub fn position(&self, tab: u64) -> Option<usize> {
        self.tabs.iter().position(|candidate| *candidate == tab)
    }

    /// The tab this workspace shows, if any.
    pub fn active_tab(&self) -> Option<u64> {
        self.active
    }

    /// Adds `tab` at `index` (clamped), unless it is already here.
    pub(crate) fn insert(&mut self, tab: u64, index: usize) {
        if self.contains(tab) {
            return;
        }
        let index = index.min(self.tabs.len());
        self.tabs.insert(index, tab);
        if self.active.is_none() {
            self.active = Some(tab);
        }
    }

    /// Takes `tab` out; the active tab becomes the next one, else the previous.
    fn remove(&mut self, tab: u64) -> Option<usize> {
        let index = self.position(tab)?;
        self.tabs.remove(index);
        if self.active == Some(tab) {
            self.active = self
                .tabs
                .get(index)
                .or_else(|| self.tabs.get(index.wrapping_sub(1)))
                .copied();
        }
        Some(index)
    }

    /// Shows `tab`; false when it is not here.
    pub(crate) fn set_active(&mut self, tab: u64) -> bool {
        if self.contains(tab) {
            self.active = Some(tab);
            true
        } else {
            false
        }
    }
}

/// A workspace read from a saved session, to be made again.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RestoredWorkspace {
    /// The saved id, honoured only if it is free and at most [`MAX_WORKSPACE_ID`].
    pub id_hint: Option<u64>,
    /// The saved name; empty gives the default `Workspace N`.
    pub name: Option<String>,
    /// The saved icon; `None` gives the default.
    pub icon: Option<WorkspaceIcon>,
}

/// The workspaces of one window and the Essentials shared by all of them.
#[derive(Debug, Clone)]
pub struct WindowWorkspaces {
    workspaces: Vec<Workspace>,
    active: WorkspaceId,
    next_id: u64,
    essentials: EssentialsBook,
}

impl Default for WindowWorkspaces {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowWorkspaces {
    /// A window with one empty workspace, `Workspace 1`, and no Essentials.
    pub fn new() -> Self {
        Self {
            workspaces: vec![Workspace::new(
                WorkspaceId::FIRST,
                "Workspace 1".to_owned(),
                WorkspaceIcon::default(),
            )],
            active: WorkspaceId::FIRST,
            next_id: 2,
            essentials: EssentialsBook::new(),
        }
    }

    /// The workspaces, in interface order.
    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    /// How many workspaces there are (at least one).
    pub fn len(&self) -> usize {
        self.workspaces.len()
    }

    /// Never true: a window keeps at least one workspace. Kept for clippy's pair with `len`.
    pub fn is_empty(&self) -> bool {
        self.workspaces.is_empty()
    }

    /// The workspace with `id`, if any.
    pub fn get(&self, id: WorkspaceId) -> Option<&Workspace> {
        self.workspaces.iter().find(|workspace| workspace.id == id)
    }

    /// The id of the active workspace.
    pub fn active(&self) -> WorkspaceId {
        self.active
    }

    /// The active workspace.
    pub fn active_workspace(&self) -> &Workspace {
        self.get(self.active).unwrap_or_else(|| &self.workspaces[0])
    }

    /// The Essentials shared by every workspace.
    pub fn essentials(&self) -> &EssentialsBook {
        &self.essentials
    }

    /// The Essentials, to add or edit a pin. A pin cannot take a tab that is in a workspace.
    pub fn essentials_mut(&mut self) -> &mut EssentialsBook {
        let tabs: Vec<u64> = self
            .workspaces
            .iter()
            .flat_map(|workspace| workspace.tabs.iter().copied())
            .collect();
        self.essentials.reserve_tabs(tabs);
        &mut self.essentials
    }

    fn position(&self, id: WorkspaceId) -> Option<usize> {
        self.workspaces
            .iter()
            .position(|workspace| workspace.id == id)
    }

    /// Adds a workspace at the end (it does not become active). The default name is the
    /// smallest free `Workspace N`; the default icon is `Circle`.
    pub fn create(
        &mut self,
        name: Option<&str>,
        icon: Option<WorkspaceIcon>,
    ) -> Result<WorkspaceId, WorkspaceError> {
        self.push(name.and_then(clean_workspace_name), icon, None)
    }

    /// Like [`create`](Self::create) for a workspace read from a file: the id hint if it is
    /// free and in range.
    pub fn restore(&mut self, spec: RestoredWorkspace) -> Result<WorkspaceId, WorkspaceError> {
        self.push(
            spec.name.as_deref().and_then(clean_workspace_name),
            spec.icon,
            spec.id_hint,
        )
    }

    fn push(
        &mut self,
        name: Option<String>,
        icon: Option<WorkspaceIcon>,
        id_hint: Option<u64>,
    ) -> Result<WorkspaceId, WorkspaceError> {
        if self.workspaces.len() >= MAX_WORKSPACES {
            return Err(WorkspaceError::TooManyWorkspaces);
        }
        // Ids start at 1 (0 is no workspace), stay within Slint's `int`, and are never shared.
        let hint = id_hint
            .and_then(WorkspaceId::new)
            .filter(|id| self.get(*id).is_none());
        let id = match hint {
            Some(id) => id,
            None => self.free_id().ok_or(WorkspaceError::IdsExhausted)?,
        };
        let name = name.unwrap_or_else(|| self.default_name());
        let icon = icon.unwrap_or_default();
        self.workspaces.push(Workspace::new(id, name, icon));
        // A hint below the counter (an id that was freed) leaves it alone; one above raises it.
        self.next_id = self
            .next_id
            .max(id.value().saturating_add(1))
            .min(MAX_WORKSPACE_ID);
        self.debug_check();
        Ok(id)
    }

    /// `Workspace N` for the smallest positive N that no workspace has as its exact name.
    fn default_name(&self) -> String {
        let taken: HashSet<&str> = self.workspaces.iter().map(|w| w.name.as_str()).collect();
        let mut number = 1usize;
        loop {
            let candidate = format!("Workspace {number}");
            if !taken.contains(candidate.as_str()) {
                return candidate;
            }
            number += 1;
        }
    }

    /// Takes a workspace out and makes its neighbour active. The last workspace cannot go; the
    /// removed one carries its tabs, for the caller to close or move.
    pub fn remove(&mut self, id: WorkspaceId) -> Result<Workspace, WorkspaceError> {
        let position = self.position(id).ok_or(WorkspaceError::NotFound)?;
        if self.workspaces.len() == 1 {
            return Err(WorkspaceError::LastWorkspace);
        }
        let removed = self.workspaces.remove(position);
        if self.active == id {
            let neighbour = position.min(self.workspaces.len() - 1);
            self.active = self.workspaces[neighbour].id;
        }
        self.debug_check();
        Ok(removed)
    }

    /// Renames a workspace; a name that cleans to nothing is refused.
    pub fn rename(&mut self, id: WorkspaceId, name: &str) -> Result<(), WorkspaceError> {
        let position = self.position(id).ok_or(WorkspaceError::NotFound)?;
        self.workspaces[position].name =
            clean_workspace_name(name).ok_or(WorkspaceError::EmptyName)?;
        Ok(())
    }

    /// Changes a workspace's icon.
    pub fn set_icon(&mut self, id: WorkspaceId, icon: WorkspaceIcon) -> Result<(), WorkspaceError> {
        let position = self.position(id).ok_or(WorkspaceError::NotFound)?;
        self.workspaces[position].icon = icon;
        Ok(())
    }

    /// Shows a workspace. Its own active tab is kept.
    pub fn switch(&mut self, id: WorkspaceId) -> Result<(), WorkspaceError> {
        self.position(id).ok_or(WorkspaceError::NotFound)?;
        self.active = id;
        Ok(())
    }

    /// Puts the workspaces in the order of `order`; workspaces it does not name keep their
    /// relative order after the named ones; unknown ids are ignored.
    pub fn reorder_to_match(&mut self, order: &[WorkspaceId]) {
        let mut rest = std::mem::take(&mut self.workspaces);
        let mut named = Vec::with_capacity(rest.len());
        for id in order {
            if let Some(index) = rest.iter().position(|workspace| workspace.id == *id) {
                named.push(rest.remove(index));
            }
        }
        named.extend(rest);
        self.workspaces = named;
    }

    /// Puts a tab at the end of a workspace, moving it from wherever it was.
    pub fn assign_tab(&mut self, tab: u64, workspace: WorkspaceId) -> Result<(), WorkspaceError> {
        self.insert_tab(tab, workspace, usize::MAX)
    }

    /// Puts a tab at `index` (clamped) of a workspace, moving it from wherever it was. A tab of
    /// an Essentials pin is refused: it is shared by every workspace.
    pub fn insert_tab(
        &mut self,
        tab: u64,
        workspace: WorkspaceId,
        index: usize,
    ) -> Result<(), WorkspaceError> {
        let target = self.position(workspace).ok_or(WorkspaceError::NotFound)?;
        if self.essentials.essential_of_tab(tab).is_some() {
            return Err(WorkspaceError::TabAlreadyPinned);
        }
        if let Some(holder) = self.workspace_index_of_tab(tab) {
            self.workspaces[holder].remove(tab);
        }
        self.workspaces[target].insert(tab, index);
        self.debug_check();
        Ok(())
    }

    /// Takes a closed tab out of its workspace and out of an Essentials pin; returns the
    /// workspace it was in, if any.
    pub fn remove_tab(&mut self, tab: u64) -> Option<WorkspaceId> {
        let pin = self
            .essentials
            .items()
            .iter()
            .find(|pin| pin.tab() == Some(tab))
            .map(|pin| pin.id());
        if let Some(pin) = pin {
            self.essentials.detach_tab(pin);
        }
        let holder = self.workspace_index_of_tab(tab)?;
        let id = self.workspaces[holder].id;
        self.workspaces[holder].remove(tab);
        self.debug_check();
        Some(id)
    }

    /// The workspace holding `tab`, if any.
    pub fn workspace_of_tab(&self, tab: u64) -> Option<WorkspaceId> {
        self.workspace_index_of_tab(tab)
            .map(|index| self.workspaces[index].id)
    }

    fn workspace_index_of_tab(&self, tab: u64) -> Option<usize> {
        self.workspaces
            .iter()
            .position(|workspace| workspace.contains(tab))
    }

    /// Every tab held by a workspace, workspace by workspace (an Essentials pin's tab is not
    /// here: see [`essentials`](Self::essentials)).
    pub fn tab_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.workspaces
            .iter()
            .flat_map(|workspace| workspace.tabs.iter().copied())
    }

    /// Shows `tab` in its workspace and makes that workspace active; false when the tab is in
    /// no workspace.
    pub fn select_tab(&mut self, tab: u64) -> bool {
        let Some(index) = self.workspace_index_of_tab(tab) else {
            return false;
        };
        self.workspaces[index].set_active(tab);
        self.active = self.workspaces[index].id;
        true
    }

    /// The id the next workspace without a hint gets: a free id in `1..=MAX_WORKSPACE_ID`.
    pub fn next_id(&self) -> u64 {
        self.free_id().map_or(MAX_WORKSPACE_ID, WorkspaceId::value)
    }

    /// Makes sure the next id is at least `floor`, but never above [`MAX_WORKSPACE_ID`].
    pub fn raise_next_id(&mut self, floor: u64) {
        self.next_id = self.next_id.max(floor).clamp(1, MAX_WORKSPACE_ID);
    }

    /// The first id no workspace has, from the counter on and wrapping to 1 after
    /// [`MAX_WORKSPACE_ID`]. `None` only when every id is taken.
    fn free_id(&self) -> Option<WorkspaceId> {
        let start = self.next_id.clamp(1, MAX_WORKSPACE_ID);
        (start..=MAX_WORKSPACE_ID)
            .chain(1..start)
            .find(|id| {
                !self
                    .workspaces
                    .iter()
                    .any(|workspace| workspace.id.value() == *id)
            })
            .and_then(WorkspaceId::new)
    }

    /// Builds a set from parts the mapping has already checked: at least one workspace with
    /// unique ids, each tab in at most one workspace and no Essentials tab in one. `None` when
    /// the parts are not a valid set (the caller falls back to a fresh window).
    pub(crate) fn assemble(
        workspaces: Vec<Workspace>,
        active: WorkspaceId,
        next_id: u64,
        essentials: EssentialsBook,
    ) -> Option<Self> {
        let set = Self {
            workspaces,
            active,
            next_id: next_id.clamp(1, MAX_WORKSPACE_ID),
            essentials,
        };
        if !set.is_valid() {
            return None;
        }
        Some(set)
    }

    /// The pin of an Essentials tab, for the caller that opens one.
    pub fn essential_of_tab(&self, tab: u64) -> Option<EssentialId> {
        self.essentials.essential_of_tab(tab)
    }

    /// The invariants every public method keeps. A real check (not a debug assertion), so the
    /// parts handed to [`assemble`] are refused in release builds too.
    fn is_valid(&self) -> bool {
        if self.workspaces.is_empty()
            || self.get(self.active).is_none()
            || !(1..=MAX_WORKSPACE_ID).contains(&self.next_id)
        {
            return false;
        }
        let mut workspace_ids = HashSet::new();
        let mut tab_ids = HashSet::new();
        for workspace in &self.workspaces {
            if !workspace_ids.insert(workspace.id) {
                return false;
            }
            for tab in &workspace.tabs {
                if !tab_ids.insert(*tab) {
                    return false;
                }
                if self.essentials.essential_of_tab(*tab).is_some() {
                    return false;
                }
            }
            if let Some(active) = workspace.active
                && !workspace.tabs.contains(&active)
            {
                return false;
            }
        }
        true
    }

    /// Panics in debug builds when an invariant is broken; see [`is_valid`](Self::is_valid).
    fn debug_check(&self) {
        debug_assert!(self.is_valid(), "the workspace set keeps its invariants");
    }
}
