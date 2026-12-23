// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The mapping between a saved window and the workspace model.
//!
//! [`plan_window`] reads a saved window (and its [`WorkspacesSection`], when the file has one)
//! into what restore opens: the Essentials pins and, per workspace, the indices of its tabs in
//! the window's saved tab list. The application opens the tabs in that list's order and passes
//! the live ids back to [`restore_window`]. [`section_for`] writes the model back.

use std::collections::HashSet;

use mercury_settings::WindowSnapshot;

use crate::essentials::{EssentialsBook, RestoredEssential};
use crate::section::{EssentialSnapshot, WorkspaceSnapshot, WorkspacesSection};
use crate::window::{WindowWorkspaces, Workspace};
use crate::workspace::{MAX_WORKSPACE_ID, WorkspaceIcon, WorkspaceId, clean_home_url};

/// One window ready to restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedWindow {
    /// The shared pins, in display order.
    pub essentials: Vec<RestoredEssential>,
    /// The workspaces, in interface order (at least one).
    pub workspaces: Vec<PlannedWorkspace>,
    /// Index into `workspaces` of the workspace to show.
    pub active_workspace: usize,
    /// The id the next workspace gets.
    pub next_workspace_id: u64,
    /// The id the next Essentials pin gets.
    pub next_essential_id: u64,
}

/// One workspace ready to restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedWorkspace {
    /// The saved id (1 for a window saved before workspaces).
    pub id: u64,
    /// The name shown.
    pub name: String,
    /// The icon shown.
    pub icon: WorkspaceIcon,
    /// Indices into the window's saved tabs, in strip order.
    pub tabs: Vec<usize>,
    /// Index into the window's saved tabs of the tab to show, if any.
    pub active_tab: Option<usize>,
}

/// Reads a saved window into what restore opens. `section` is the window's saved workspace
/// section, or `None` for a file written before workspaces.
pub fn plan_window(window: &WindowSnapshot, section: Option<&WorkspacesSection>) -> PlannedWindow {
    let tab_count = window.tabs.len();
    let Some(section) = section else {
        return legacy_plan(window);
    };
    let section = section.sanitized(tab_count);
    if section.workspaces.is_empty() {
        return legacy_plan_with(window, &section);
    }

    let first = section.workspaces[0].id;
    let workspace_of = |index: usize| section.tab_workspaces.get(index).copied().unwrap_or(first);
    let workspaces: Vec<PlannedWorkspace> = section
        .workspaces
        .iter()
        .map(|workspace| {
            let tabs: Vec<usize> = (0..tab_count)
                .filter(|index| workspace_of(*index) == workspace.id)
                .collect();
            PlannedWorkspace {
                id: workspace.id,
                name: workspace.name.clone(),
                icon: WorkspaceIcon::from_name(&workspace.icon).unwrap_or_default(),
                active_tab: workspace
                    .active_tab
                    .filter(|index| tabs.contains(index))
                    .or_else(|| tabs.first().copied()),
                tabs,
            }
        })
        .collect();

    let active_workspace = workspaces
        .iter()
        .position(|workspace| workspace.id == section.active)
        .unwrap_or(0);
    let (highest_workspace, highest_essential) = planned_ids(&section);
    let mut planned = PlannedWindow {
        essentials: plan_essentials(&section),
        workspaces,
        active_workspace,
        next_workspace_id: next_counter(section.next_workspace_id, highest_workspace),
        next_essential_id: next_counter(section.next_essential_id, highest_essential),
    };
    // The window's selection is what restore shows, when it is in the active workspace.
    let active = &mut planned.workspaces[active_workspace];
    if active.tabs.contains(&window.active_tab) {
        active.active_tab = Some(window.active_tab);
    }
    planned
}

/// The highest saved workspace and Essentials ids of a section, as counters (0 when none).
fn planned_ids(section: &WorkspacesSection) -> (Option<u64>, Option<u64>) {
    (
        section.workspaces.iter().map(|w| w.id).max(),
        section.essentials.iter().map(|e| e.id).max(),
    )
}

/// A saved window without workspaces: one workspace holding every tab.
fn legacy_plan(window: &WindowSnapshot) -> PlannedWindow {
    let tabs: Vec<usize> = (0..window.tabs.len()).collect();
    let active_tab = (!tabs.is_empty()).then(|| window.active_tab.min(tabs.len() - 1));
    PlannedWindow {
        essentials: Vec::new(),
        workspaces: vec![PlannedWorkspace {
            id: 1,
            name: "Workspace 1".to_owned(),
            icon: WorkspaceIcon::default(),
            tabs,
            active_tab,
        }],
        active_workspace: 0,
        next_workspace_id: 1,
        next_essential_id: 1,
    }
}

/// A section with no workspace left: the legacy single workspace, but its Essentials and
/// counters are kept.
fn legacy_plan_with(window: &WindowSnapshot, section: &WorkspacesSection) -> PlannedWindow {
    let mut planned = legacy_plan(window);
    let (highest_workspace, highest_essential) = planned_ids(section);
    planned.essentials = plan_essentials(section);
    planned.next_workspace_id = next_counter(section.next_workspace_id, highest_workspace);
    planned.next_essential_id = next_counter(section.next_essential_id, highest_essential);
    planned
}

/// The Essentials of a section, with their saved hints.
fn plan_essentials(section: &WorkspacesSection) -> Vec<RestoredEssential> {
    section
        .essentials
        .iter()
        .filter_map(|essential| {
            let home_url = clean_home_url(&essential.home_url).ok()?;
            Some(RestoredEssential {
                id_hint: (essential.id != 0).then_some(essential.id),
                home_url,
                title: essential.title.clone(),
            })
        })
        .collect()
}

/// A saved counter raised above `highest`, at least 1 and at most [`MAX_WORKSPACE_ID`].
fn next_counter(saved: u64, highest: Option<u64>) -> u64 {
    let above = highest.map_or(0, |id| id.saturating_add(1));
    saved.max(above).clamp(1, MAX_WORKSPACE_ID)
}

/// The section to save for a window whose tabs, in strip order, are `tabs`.
pub fn section_for(model: &WindowWorkspaces, tabs: &[u64]) -> WorkspacesSection {
    WorkspacesSection {
        workspaces: model
            .workspaces()
            .iter()
            .map(|workspace| WorkspaceSnapshot {
                id: workspace.id().value(),
                name: workspace.name().to_owned(),
                icon: workspace.icon().name().to_owned(),
                active_tab: workspace
                    .active_tab()
                    .and_then(|tab| tabs.iter().position(|candidate| *candidate == tab)),
            })
            .collect(),
        essentials: model
            .essentials()
            .items()
            .iter()
            .map(|pin| EssentialSnapshot {
                id: pin.id().value(),
                home_url: pin.home_url().to_owned(),
                title: pin.title().to_owned(),
            })
            .collect(),
        tab_workspaces: tabs
            .iter()
            .map(|tab| model.workspace_of_tab(*tab).map_or(0, WorkspaceId::value))
            .collect(),
        active: model.active().value(),
        next_workspace_id: model.next_id().min(MAX_WORKSPACE_ID),
        next_essential_id: model.essentials().next_id().min(MAX_WORKSPACE_ID),
    }
}

/// Rebuilds the live model after restore: `opened[i]` is the live id of saved tab i (`None`
/// when it did not open), `opened_essentials[j]` the live id of pin j.
pub fn restore_window(
    plan: &PlannedWindow,
    opened: &[Option<u64>],
    opened_essentials: &[Option<u64>],
) -> WindowWorkspaces {
    let mut essentials = EssentialsBook::new();
    for (spec, tab) in plan.essentials.iter().zip(opened_essentials) {
        if let Ok(id) = essentials.restore(spec.clone())
            && let Some(tab) = *tab
        {
            let _ = essentials.attach_tab(id, tab);
        }
    }
    essentials.raise_next_id(plan.next_essential_id);

    let mut used = HashSet::new();
    let mut assigned = HashSet::new();
    let mut workspaces = Vec::new();
    for planned in &plan.workspaces {
        let id = match WorkspaceId::new(planned.id) {
            Some(id) if !used.contains(&id.value()) => id,
            _ => {
                let Some(id) = free_workspace_id(&used) else {
                    continue;
                };
                id
            }
        };
        used.insert(id.value());
        let mut workspace = Workspace::new(id, planned.name.clone(), planned.icon);
        for index in &planned.tabs {
            let Some(Some(tab)) = opened.get(*index) else {
                continue;
            };
            // A live id is one tab: never in two workspaces, and never a pin's shared tab.
            if essentials.essential_of_tab(*tab).is_some() || !assigned.insert(*tab) {
                continue;
            }
            workspace.insert(*tab, usize::MAX);
        }
        if let Some(active) = planned
            .active_tab
            .and_then(|index| opened.get(index).copied().flatten())
        {
            workspace.set_active(active);
        }
        workspaces.push(workspace);
    }
    let active = workspaces
        .get(
            plan.active_workspace
                .min(workspaces.len().saturating_sub(1)),
        )
        .map_or(WorkspaceId::FIRST, Workspace::id);
    let above = used
        .iter()
        .copied()
        .max()
        .map_or(1, |highest| highest.saturating_add(1));
    WindowWorkspaces::assemble(
        workspaces,
        active,
        plan.next_workspace_id.max(above).clamp(1, MAX_WORKSPACE_ID),
        essentials,
    )
    .unwrap_or_default()
}

/// The first workspace id no workspace has; `None` only when every id is taken.
fn free_workspace_id(used: &HashSet<u64>) -> Option<WorkspaceId> {
    (1..=MAX_WORKSPACE_ID)
        .find(|id| !used.contains(id))
        .and_then(WorkspaceId::new)
}
