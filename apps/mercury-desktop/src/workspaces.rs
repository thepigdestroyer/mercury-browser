// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Workspaces ("spaces") and shared Essentials pins in the desktop shell.
//!
//! Wraps `mercury-workspaces`'s pure [`WindowWorkspaces`] model on the UI thread
//! and persists its [`WorkspacesSection`] JSON atomically to `<profile>/workspaces.json`
//! (mode 0600 on Unix).

#![allow(dead_code)] // wired incrementally by the desktop shell and settings window

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mercury_settings::{WindowSnapshot, write_private_atomic};
use mercury_workspaces::{
    Essential, EssentialId, WindowWorkspaces, Workspace, WorkspaceIcon, WorkspaceId,
    WorkspacesSection, plan_window, restore_window, section_for,
};

/// File name inside the profile root.
const WORKSPACES_FILE: &str = "workspaces.json";
/// Hard ceiling on the size of `workspaces.json` read from disk.
const MAX_WORKSPACES_FILE_BYTES: u64 = 512 * 1024;

/// A UI-friendly summary of one workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkspaceSummary {
    pub(crate) id: WorkspaceId,
    pub(crate) name: String,
    pub(crate) icon: WorkspaceIcon,
    pub(crate) tab_count: usize,
    pub(crate) is_active: bool,
    pub(crate) active_tab: Option<u64>,
}

/// A UI-friendly summary of one shared Essentials pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EssentialSummary {
    pub(crate) id: EssentialId,
    pub(crate) home_url: String,
    pub(crate) title: String,
    pub(crate) tab_id: Option<u64>,
}

/// Manages the window's workspaces, shared Essentials pins, and `workspaces.json`.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorkspacesState {
    model: WindowWorkspaces,
    path: Option<PathBuf>,
}

impl WorkspacesState {
    /// Loads `workspaces.json` from `profile_root` (if present and valid), falling back to a
    /// fresh single-workspace window when missing or unreadable.
    pub(crate) fn load_or_init(profile_root: Option<&Path>) -> Self {
        let Some(root) = profile_root else {
            return Self::default();
        };
        let path = root.join(WORKSPACES_FILE);
        let model = load_model_from_file(&path).unwrap_or_default();
        Self {
            model,
            path: Some(path),
        }
    }

    /// Every workspace in interface order.
    pub(crate) fn list(&self) -> Vec<WorkspaceSummary> {
        let active = self.model.active();
        self.model
            .workspaces()
            .iter()
            .map(|workspace| summarize_workspace(workspace, active))
            .collect()
    }

    /// The id of the active workspace.
    pub(crate) fn active_id(&self) -> WorkspaceId {
        self.model.active()
    }

    /// Switches to `id`; returns `false` when no workspace has that id.
    pub(crate) fn switch_to(&mut self, id: WorkspaceId) -> bool {
        if self.model.switch(id).is_ok() {
            self.save();
            true
        } else {
            false
        }
    }

    /// Creates a workspace at the end (does not switch active) and persists `workspaces.json`.
    pub(crate) fn create(
        &mut self,
        name: &str,
        icon: WorkspaceIcon,
    ) -> Result<WorkspaceId, String> {
        let id = self
            .model
            .create(Some(name), Some(icon))
            .map_err(|error| error.to_string())?;
        self.save();
        Ok(id)
    }

    /// Renames an existing workspace and persists `workspaces.json`.
    pub(crate) fn rename(&mut self, id: WorkspaceId, name: &str) -> Result<(), String> {
        self.model
            .rename(id, name)
            .map_err(|error| error.to_string())?;
        self.save();
        Ok(())
    }

    /// Changes an existing workspace's icon and persists `workspaces.json`.
    pub(crate) fn set_icon(&mut self, id: WorkspaceId, icon: WorkspaceIcon) -> Result<(), String> {
        self.model
            .set_icon(id, icon)
            .map_err(|error| error.to_string())?;
        self.save();
        Ok(())
    }

    /// Deletes a workspace (refusing to remove the last remaining one), moves any tabs that were
    /// inside it into the surviving active workspace, and persists `workspaces.json`.
    pub(crate) fn delete(&mut self, id: WorkspaceId) -> Result<(), String> {
        let removed = self.model.remove(id).map_err(|error| error.to_string())?;
        let survivor = self.model.active();
        for &tab_id in removed.tabs() {
            let _ = self.model.assign_tab(tab_id, survivor);
        }
        self.save();
        Ok(())
    }

    /// Assigns `tab_id` to `workspace`, moving it from any previous workspace.
    pub(crate) fn assign_tab(&mut self, tab_id: u64, workspace: WorkspaceId) {
        if let Err(error) = self.model.assign_tab(tab_id, workspace) {
            log::debug!(
                "workspaces: assign_tab({tab_id}, {}) refused: {error}",
                workspace.value()
            );
        }
    }

    /// Removes a closed tab from whichever workspace or Essentials pin held it.
    pub(crate) fn forget_tab(&mut self, tab_id: u64) {
        let _ = self.model.remove_tab(tab_id);
    }

    /// Whether `tab_id` should be shown in the active workspace's tab strip.
    ///
    /// Essentials pin tabs are visible in every workspace; tabs assigned to a workspace are
    /// visible only when that workspace is active; tabs not yet assigned to any workspace stay
    /// visible so untracked tabs are never hidden.
    pub(crate) fn tab_visible_in_active(&self, tab_id: u64) -> bool {
        if self.model.essential_of_tab(tab_id).is_some() {
            return true;
        }
        match self.model.workspace_of_tab(tab_id) {
            Some(workspace_id) => workspace_id == self.model.active(),
            None => true,
        }
    }

    /// Pins a site to the shared Essentials bar and persists `workspaces.json`.
    pub(crate) fn pin_essential(&mut self, url: &str, title: &str) -> Result<(), String> {
        self.model
            .essentials_mut()
            .add(url, title)
            .map_err(|error| error.to_string())?;
        self.save();
        Ok(())
    }

    /// Removes a shared Essentials pin by id and persists `workspaces.json`.
    pub(crate) fn unpin_essential(&mut self, id: EssentialId) -> bool {
        if self.model.essentials_mut().remove(id).is_some() {
            self.save();
            true
        } else {
            false
        }
    }

    /// Every shared Essentials pin in display order.
    pub(crate) fn essentials(&self) -> Vec<EssentialSummary> {
        self.model
            .essentials()
            .items()
            .iter()
            .map(summarize_essential)
            .collect()
    }

    /// Atomically writes [`WorkspacesSection`] JSON to `workspaces.json` (mode 0600 on Unix).
    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let tabs: Vec<u64> = self.model.tab_ids().collect();
        let section = section_for(&self.model, &tabs);
        let bytes = match serde_json::to_vec_pretty(&section) {
            Ok(bytes) => bytes,
            Err(error) => {
                log::warn!("workspaces: could not encode workspaces section: {error}");
                return;
            }
        };
        if let Err(error) = write_private_atomic(path, &bytes) {
            log::warn!("workspaces: could not save {}: {error}", path.display());
        }
    }
}

fn summarize_workspace(workspace: &Workspace, active: WorkspaceId) -> WorkspaceSummary {
    WorkspaceSummary {
        id: workspace.id(),
        name: workspace.name().to_owned(),
        icon: workspace.icon(),
        tab_count: workspace.len(),
        is_active: workspace.id() == active,
        active_tab: workspace.active_tab(),
    }
}

fn summarize_essential(essential: &Essential) -> EssentialSummary {
    EssentialSummary {
        id: essential.id(),
        home_url: essential.home_url().to_owned(),
        title: essential.title().to_owned(),
        tab_id: essential.tab(),
    }
}

fn load_model_from_file(path: &Path) -> Option<WindowWorkspaces> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => {
            log::warn!("workspaces: could not read {}: {error}", path.display());
            return None;
        }
    };
    if metadata.len() > MAX_WORKSPACES_FILE_BYTES {
        log::warn!(
            "workspaces: {} exceeds {} bytes; using defaults",
            path.display(),
            MAX_WORKSPACES_FILE_BYTES
        );
        return None;
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("workspaces: could not read {}: {error}", path.display());
            return None;
        }
    };
    let section: WorkspacesSection = match serde_json::from_slice(&bytes) {
        Ok(section) => section,
        Err(error) => {
            log::warn!(
                "workspaces: {} is not valid JSON ({error}); using defaults",
                path.display()
            );
            return None;
        }
    };
    let empty_window = WindowSnapshot::default();
    let plan = plan_window(&empty_window, Some(&section));
    let opened_essentials = vec![None; plan.essentials.len()];
    Some(restore_window(&plan, &[], &opened_essentials))
}

thread_local! {
    static STATE: RefCell<WorkspacesState> = RefCell::new(WorkspacesState::default());
}

/// Installs the process-wide workspaces state on the UI thread, loading
/// `<profile_root>/workspaces.json` when present.
pub(crate) fn install(profile_root: Option<&Path>) {
    let loaded = WorkspacesState::load_or_init(profile_root);
    STATE.with(|state| *state.borrow_mut() = loaded);
}

/// Every workspace in interface order.
pub(crate) fn list() -> Vec<WorkspaceSummary> {
    STATE.with(|state| state.borrow().list())
}

/// The active workspace id.
pub(crate) fn active_id() -> WorkspaceId {
    STATE.with(|state| state.borrow().active_id())
}

/// Switches the active workspace to `id`; returns `true` when `id` exists.
pub(crate) fn switch_to(id: WorkspaceId) -> bool {
    STATE.with(|state| state.borrow_mut().switch_to(id))
}

/// Creates a new workspace and persists `workspaces.json`.
pub(crate) fn create(name: &str, icon: WorkspaceIcon) -> Result<WorkspaceId, String> {
    STATE.with(|state| state.borrow_mut().create(name, icon))
}

/// Renames an existing workspace and persists `workspaces.json`.
pub(crate) fn rename(id: WorkspaceId, name: &str) -> Result<(), String> {
    STATE.with(|state| state.borrow_mut().rename(id, name))
}

/// Changes a workspace's icon and persists `workspaces.json`.
pub(crate) fn set_icon(id: WorkspaceId, icon: WorkspaceIcon) -> Result<(), String> {
    STATE.with(|state| state.borrow_mut().set_icon(id, icon))
}

/// Deletes a workspace (refusing to remove the last one) and persists `workspaces.json`.
pub(crate) fn delete(id: WorkspaceId) -> Result<(), String> {
    STATE.with(|state| state.borrow_mut().delete(id))
}

/// Assigns `tab_id` to `workspace`.
pub(crate) fn assign_tab(tab_id: u64, workspace: WorkspaceId) {
    STATE.with(|state| state.borrow_mut().assign_tab(tab_id, workspace));
}

/// Removes a closed tab from its workspace or Essentials pin.
pub(crate) fn forget_tab(tab_id: u64) {
    STATE.with(|state| state.borrow_mut().forget_tab(tab_id));
}

/// Whether `tab_id` should be shown while the current workspace is active.
pub(crate) fn tab_visible_in_active(tab_id: u64) -> bool {
    STATE.with(|state| state.borrow().tab_visible_in_active(tab_id))
}

/// Pins a URL to the shared Essentials bar and persists `workspaces.json`.
pub(crate) fn pin_essential(url: &str, title: &str) -> Result<(), String> {
    STATE.with(|state| state.borrow_mut().pin_essential(url, title))
}

/// Unpins a shared Essentials pin by id and persists `workspaces.json`.
pub(crate) fn unpin_essential(id: EssentialId) -> bool {
    STATE.with(|state| state.borrow_mut().unpin_essential(id))
}

/// Every shared Essentials pin in display order.
pub(crate) fn essentials() -> Vec<EssentialSummary> {
    STATE.with(|state| state.borrow().essentials())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_state_has_one_active_workspace() {
        install(None);
        let items = list();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "Workspace 1");
        assert_eq!(items[0].icon, WorkspaceIcon::Circle);
        assert!(items[0].is_active);
        assert_eq!(active_id(), items[0].id);
        assert!(essentials().is_empty());
    }

    #[test]
    fn crud_and_switching_maintain_invariants() {
        install(None);
        let first = active_id();

        // Deleting the last workspace is refused.
        assert!(delete(first).is_err());

        let work = create("Work", WorkspaceIcon::Briefcase).expect("create Work");
        let play = create("Play", WorkspaceIcon::Gamepad).expect("create Play");
        assert_eq!(list().len(), 3);
        assert_eq!(active_id(), first, "creating does not switch active");

        // Switch to Work and verify summaries.
        assert!(switch_to(work));
        assert_eq!(active_id(), work);
        assert!(!switch_to(WorkspaceId::new(999).expect("valid id")));
        assert_eq!(active_id(), work);

        // Rename and icon update.
        rename(work, "Office").expect("rename");
        assert!(rename(work, "   ").is_err());
        set_icon(work, WorkspaceIcon::Code).expect("set icon");
        let office = list().into_iter().find(|w| w.id == work).expect("Office");
        assert_eq!(office.name, "Office");
        assert_eq!(office.icon, WorkspaceIcon::Code);
        assert!(office.is_active);

        // Deleting the active workspace switches to its neighbour and preserves tabs.
        assign_tab(42, work);
        delete(work).expect("delete Office");
        assert_eq!(active_id(), play);
        assert!(tab_visible_in_active(42));
        assert_eq!(list().len(), 2);
    }

    #[test]
    fn tab_visibility_filters_by_active_workspace() {
        install(None);
        let ws1 = active_id();
        let ws2 = create("Research", WorkspaceIcon::Book).expect("create Research");

        assign_tab(100, ws1);
        assign_tab(200, ws2);

        // In ws1: tab 100 visible, tab 200 hidden, untracked tab 300 visible.
        assert!(tab_visible_in_active(100));
        assert!(!tab_visible_in_active(200));
        assert!(tab_visible_in_active(300));

        // Switch to ws2: tab 200 visible, tab 100 hidden.
        assert!(switch_to(ws2));
        assert!(!tab_visible_in_active(100));
        assert!(tab_visible_in_active(200));
        assert!(tab_visible_in_active(300));

        // Reassign tab 100 to ws2.
        assign_tab(100, ws2);
        assert!(tab_visible_in_active(100));

        // Forgetting tab 200 drops its workspace membership.
        forget_tab(200);
        let ws2_summary = list().into_iter().find(|w| w.id == ws2).expect("ws2");
        assert_eq!(ws2_summary.tab_count, 1);
    }

    #[test]
    fn essentials_pin_validate_and_persist_across_restarts() {
        let dir = tempfile::tempdir().expect("tempdir");
        install(Some(dir.path()));

        // Invalid URLs are refused.
        assert!(pin_essential("", "Empty").is_err());
        assert!(pin_essential("javascript:alert(1)", "Bad").is_err());

        // Valid URLs strip credentials and fall back to host when title is empty.
        pin_essential("https://user:pass@mail.example.com/inbox", "Mail").expect("pin Mail");
        pin_essential("https://docs.example.org/notes", "").expect("pin Docs");

        let pins = essentials();
        assert_eq!(pins.len(), 2);
        assert_eq!(pins[0].home_url, "https://mail.example.com/inbox");
        assert_eq!(pins[0].title, "Mail");
        assert_eq!(pins[1].home_url, "https://docs.example.org/notes");
        assert_eq!(pins[1].title, "docs.example.org");

        // Also create a second workspace and make it active, then reload from disk.
        let dev = create("Dev", WorkspaceIcon::Code).expect("create Dev");
        assert!(switch_to(dev));

        let saved_path = dir.path().join(WORKSPACES_FILE);
        assert!(saved_path.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&saved_path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Reinstall from disk and verify workspaces, active id, and essentials all survive.
        install(Some(dir.path()));
        assert_eq!(active_id(), dev);
        let restored_ws = list();
        assert_eq!(restored_ws.len(), 2);
        assert_eq!(restored_ws[1].name, "Dev");
        assert_eq!(restored_ws[1].icon, WorkspaceIcon::Code);
        assert!(restored_ws[1].is_active);

        let restored_pins = essentials();
        assert_eq!(restored_pins.len(), 2);
        assert_eq!(restored_pins[0].title, "Mail");
        assert_eq!(restored_pins[1].title, "docs.example.org");

        // Unpinning removes the pin and persists the change.
        assert!(unpin_essential(restored_pins[0].id));
        install(Some(dir.path()));
        assert_eq!(essentials().len(), 1);
        assert_eq!(essentials()[0].title, "docs.example.org");
    }

    #[test]
    fn corrupt_workspaces_file_falls_back_cleanly() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join(WORKSPACES_FILE), b"{ corrupt").expect("write");

        install(Some(dir.path()));
        let items = list();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "Workspace 1");
    }
}
