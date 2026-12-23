// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Workspaces ("spaces") inside one window: named tab sets, the Essentials pins shared by all of
//! them, and the pure mapping between that model and the saved session.
//!
//! A window (W3-4) holds one or more workspaces (MA61). Each workspace has a name, an icon and
//! its own tabs, and exactly one is active. Essentials (MA18) are pinned sites shown in every
//! workspace; their tabs belong to no workspace. The model here is pure: no engine, no Slint,
//! no clock, no file. It keeps its own invariants, so the application can hand it tabs and ids
//! without checking them first.
//!
//! The saved form is the workspace section of a window ([`WorkspacesSection`], carried beside
//! the session until the window lanes add the field): [`plan_window`] reads a saved window into
//! what restore opens, and [`section_for`] writes the model back.
//!
//! Tab ids are the browser core's `TabId` values (`u64`), so this crate needs no dependency on
//! the core.

#![warn(missing_docs)]

mod essentials;
mod section;
mod session;
mod window;
mod workspace;

pub use essentials::{Essential, EssentialId, EssentialsBook, MAX_ESSENTIALS, RestoredEssential};
pub use section::{
    EssentialSnapshot, MAX_WORKSPACE_ICON_BYTES, WorkspaceSnapshot, WorkspacesSection,
};
pub use session::{PlannedWindow, PlannedWorkspace, plan_window, restore_window, section_for};
pub use window::{RestoredWorkspace, WindowWorkspaces, Workspace};
pub use workspace::{
    MAX_WORKSPACE_ID, MAX_WORKSPACE_NAME_BYTES, MAX_WORKSPACES, WorkspaceError, WorkspaceIcon,
    WorkspaceId, clean_home_url, clean_workspace_name,
};
