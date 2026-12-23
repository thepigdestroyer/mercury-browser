// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The workspace part of one saved window: the workspaces, the shared Essentials, which
//! workspace each tab belongs to, the active ones and the id counters.
//!
//! Nothing here reads a file: the application stores a [`WorkspacesSection`] beside a window of
//! the session (one defaulted field, once the window lanes are free) and hands it to
//! [`plan_window`](crate::plan_window) on restore. [`WorkspacesSection::sanitized`] is the read
//! side: whatever is on disk is bounded and every reference is checked against the tab list the
//! session kept.

use std::collections::HashSet;

use mercury_settings::MAX_TITLE_BYTES;
use serde::{Deserialize, Serialize};

use crate::essentials::MAX_ESSENTIALS;
use crate::workspace::{
    MAX_WORKSPACE_ID, MAX_WORKSPACE_NAME_BYTES, MAX_WORKSPACES, clean_home_url, clean_text,
};

/// The longest workspace icon name kept, in bytes.
pub const MAX_WORKSPACE_ICON_BYTES: usize = 16;

/// The workspace part of one saved window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspacesSection {
    /// The workspaces, in interface order. Empty in a file written before workspaces.
    pub workspaces: Vec<WorkspaceSnapshot>,
    /// The shared Essentials pins, shown in every workspace.
    pub essentials: Vec<EssentialSnapshot>,
    /// The workspace id of each tab of the window, in strip order: entry i is the workspace of
    /// tab i. Empty or shorter than the tab list means the rest are in the first workspace.
    pub tab_workspaces: Vec<u64>,
    /// The id of the workspace that was active (0 names none).
    pub active: u64,
    /// The id the next workspace gets.
    pub next_workspace_id: u64,
    /// The id the next Essentials pin gets.
    pub next_essential_id: u64,
}

/// One workspace of a window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSnapshot {
    /// The workspace's id, unique in its window. A hint when restoring.
    pub id: u64,
    /// The name shown.
    pub name: String,
    /// A lower-case icon name; empty for the default.
    pub icon: String,
    /// The index, in the window's tab list, of the tab it showed; none when it had none.
    pub active_tab: Option<usize>,
}

/// One shared Essentials pin.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EssentialSnapshot {
    /// The pin's id, unique in its window. A hint when restoring.
    pub id: u64,
    /// Where the pin goes when clicked.
    pub home_url: String,
    /// The name shown.
    pub title: String,
}

impl WorkspacesSection {
    /// True when nothing is set, so the integration field is not written.
    pub fn is_empty(&self) -> bool {
        self.workspaces.is_empty()
            && self.essentials.is_empty()
            && self.tab_workspaces.is_empty()
            && self.active == 0
            && self.next_workspace_id == 0
            && self.next_essential_id == 0
    }

    /// The section as it may be restored, against a window of `tab_count` tabs: bounded
    /// lists, settled names and icons, every tab and active tab in a kept workspace, valid
    /// Essentials URLs and counters above every id. Idempotent.
    pub fn sanitized(&self, tab_count: usize) -> Self {
        let workspaces = self.settled_workspaces();
        let ids: HashSet<u64> = workspaces.iter().map(|workspace| workspace.id).collect();
        let first = workspaces.first().map_or(0, |workspace| workspace.id);

        let mut tab_workspaces = self.tab_workspaces.clone();
        tab_workspaces.truncate(tab_count);
        for entry in &mut tab_workspaces {
            // 0 is the explicit "no workspace" (a shared pin's tab, for example): it stays.
            if *entry != 0 && !ids.contains(entry) {
                *entry = first;
            }
        }
        let workspace_of_tab = |index: usize| tab_workspaces.get(index).copied().unwrap_or(first);

        let mut workspaces = workspaces;
        for workspace in &mut workspaces {
            workspace.active_tab = workspace
                .active_tab
                .filter(|&index| index < tab_count && workspace_of_tab(index) == workspace.id);
            if workspace.active_tab.is_none() {
                workspace.active_tab =
                    (0..tab_count).find(|index| workspace_of_tab(*index) == workspace.id);
            }
        }
        let active = if ids.contains(&self.active) {
            self.active
        } else {
            first
        };
        if workspaces.is_empty() {
            tab_workspaces.clear();
        }

        Self {
            workspaces,
            essentials: self.settled_essentials(),
            tab_workspaces,
            active,
            next_workspace_id: self.next_workspace_id,
            next_essential_id: self.next_essential_id,
        }
        .with_raised_counters()
    }

    /// The bounded, de-duplicated workspace list: names and icons settled. Ids are workspace
    /// ids (`1..=MAX_WORKSPACE_ID`), and duplicates are dropped before the list is cut.
    fn settled_workspaces(&self) -> Vec<WorkspaceSnapshot> {
        let mut workspaces = self.workspaces.clone();
        let mut ids = HashSet::new();
        workspaces.retain(|workspace| {
            (1..=MAX_WORKSPACE_ID).contains(&workspace.id) && ids.insert(workspace.id)
        });
        workspaces.truncate(MAX_WORKSPACES);
        for (position, workspace) in workspaces.iter_mut().enumerate() {
            workspace.name = settled_workspace_name(&workspace.name, position);
            workspace.icon = settled_icon(&workspace.icon);
        }
        workspaces
    }

    /// The bounded, de-duplicated Essentials list: unusable URLs dropped, titles settled.
    fn settled_essentials(&self) -> Vec<EssentialSnapshot> {
        let mut essentials = Vec::new();
        let mut ids = HashSet::new();
        for essential in &self.essentials {
            if essentials.len() >= MAX_ESSENTIALS {
                break;
            }
            if essential.id == 0 || !ids.insert(essential.id) {
                continue;
            }
            let Ok(home_url) = clean_home_url(&essential.home_url) else {
                continue;
            };
            let title = clean_text(&essential.title, MAX_TITLE_BYTES)
                .unwrap_or_else(|| crate::essentials::default_title(&home_url));
            essentials.push(EssentialSnapshot {
                id: essential.id,
                home_url,
                title,
            });
        }
        essentials
    }

    /// The counters above every kept id, at or below [`MAX_WORKSPACE_ID`].
    fn with_raised_counters(mut self) -> Self {
        if !self.workspaces.is_empty() {
            let above = self
                .workspaces
                .iter()
                .map(|workspace| workspace.id)
                .max()
                .map_or(0, |highest| highest.saturating_add(1));
            self.next_workspace_id = self.next_workspace_id.max(above);
        }
        if !self.essentials.is_empty() {
            let above = self
                .essentials
                .iter()
                .map(|essential| essential.id)
                .max()
                .map_or(0, |highest| highest.saturating_add(1));
            self.next_essential_id = self.next_essential_id.max(above);
        }
        self.next_workspace_id = self.next_workspace_id.min(MAX_WORKSPACE_ID);
        self.next_essential_id = self.next_essential_id.min(MAX_WORKSPACE_ID);
        self
    }
}

/// A workspace name as stored, or `Workspace N` (`N` being `position` + 1) when nothing is
/// left.
fn settled_workspace_name(raw: &str, position: usize) -> String {
    clean_text(raw, MAX_WORKSPACE_NAME_BYTES)
        .unwrap_or_else(|| format!("Workspace {}", position + 1))
}

/// An icon name: 1-16 lower-case ASCII letters or `-` (upper case lowered); empty otherwise.
fn settled_icon(raw: &str) -> String {
    if raw.len() > MAX_WORKSPACE_ICON_BYTES {
        return String::new();
    }
    let lowered = raw.to_ascii_lowercase();
    let is_name = !lowered.is_empty()
        && lowered
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'-');
    if is_name { lowered } else { String::new() }
}
