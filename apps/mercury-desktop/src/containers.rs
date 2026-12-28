// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Container tabs in the desktop shell: the profile's container book, the per-tab
//! container assignments, storage partition keys, and atomic persistence in
//! `<profile>/containers.json`.
//!
//! The pure model lives in `mercury-containers`. This module holds the UI-thread
//! state, seeds the default Personal / Work / Shopping / Banking containers on
//! first run (or if a saved file is empty), and maps each tab to its engine
//! storage partition key (`None` for the default container).

#![allow(dead_code)] // wired incrementally by the desktop shell and settings window

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mercury_appearance::group_colour;
use mercury_containers::{
    Container, ContainerBook, ContainerColor, ContainerIcon, ContainerId, ContainerKind, Style,
    TabContainers,
};
use mercury_settings::write_private_atomic;
use serde_json::{Value, json};

/// File name inside the profile root.
const CONTAINERS_FILE: &str = "containers.json";
/// File format version written by this build.
const FORMAT_VERSION: u64 = 1;
/// Hard ceiling on the size of `containers.json` read from disk.
const MAX_CONTAINERS_FILE_BYTES: u64 = 256 * 1024;

/// A UI-friendly snapshot of one container and how many tabs are explicitly assigned to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContainerSummary {
    pub(crate) id: ContainerId,
    pub(crate) name: String,
    pub(crate) kind: ContainerKind,
    pub(crate) color: ContainerColor,
    pub(crate) icon: ContainerIcon,
    pub(crate) is_default: bool,
    pub(crate) is_temporary: bool,
    pub(crate) storage_key: Option<String>,
    pub(crate) tab_count: usize,
}

/// Manages the profile's containers, per-tab container assignments, and `containers.json`.
#[derive(Clone, Debug)]
pub(crate) struct ContainersState {
    book: ContainerBook,
    tabs: TabContainers<u64>,
    path: Option<PathBuf>,
    /// False when the file on disk was written by a newer Mercury format version; in that case
    /// edits stay in memory so the newer file is never overwritten.
    writable: bool,
}

impl Default for ContainersState {
    fn default() -> Self {
        Self {
            book: ContainerBook::with_defaults(),
            tabs: TabContainers::new(ContainerId::DEFAULT),
            path: None,
            writable: true,
        }
    }
}

enum LoadOutcome {
    Loaded(ContainerBook),
    SeedDefaults,
    NewerFormat,
}

impl ContainersState {
    /// Loads `containers.json` from `profile_root` (if given), seeding and writing the default
    /// Personal / Work / Shopping / Banking containers when the file does not exist or has an
    /// empty container list.
    pub(crate) fn load_or_init(profile_root: Option<&Path>) -> Self {
        let Some(root) = profile_root else {
            return Self::default();
        };
        let path = root.join(CONTAINERS_FILE);
        match load_book_from_file(&path) {
            LoadOutcome::Loaded(book) => Self {
                book,
                tabs: TabContainers::new(ContainerId::DEFAULT),
                path: Some(path),
                writable: true,
            },
            LoadOutcome::SeedDefaults => {
                let state = Self {
                    book: ContainerBook::with_defaults(),
                    tabs: TabContainers::new(ContainerId::DEFAULT),
                    path: Some(path),
                    writable: true,
                };
                state.save();
                state
            }
            LoadOutcome::NewerFormat => Self {
                book: ContainerBook::with_defaults(),
                tabs: TabContainers::new(ContainerId::DEFAULT),
                path: Some(path),
                writable: false,
            },
        }
    }

    /// Every container in creation order, with the reserved default container first.
    pub(crate) fn containers(&self) -> Vec<ContainerSummary> {
        self.book
            .iter()
            .map(|container| self.summarize(container))
            .collect()
    }

    /// Creates a custom container with the given name, colour and icon, persisting the book.
    pub(crate) fn create_container(
        &mut self,
        name: &str,
        color: ContainerColor,
        icon: ContainerIcon,
    ) -> Result<ContainerId, String> {
        let id = self
            .book
            .add_with_style(name, ContainerKind::Custom, Style::new(color, icon))
            .map_err(|error| error.to_string())?;
        self.save();
        Ok(id)
    }

    /// Renames a non-default container and persists the book.
    pub(crate) fn rename_container(&mut self, id: ContainerId, name: &str) -> Result<(), String> {
        self.book
            .rename(id, name)
            .map_err(|error| error.to_string())?;
        self.save();
        Ok(())
    }

    /// Deletes a non-default container, returns any tabs assigned to it back to the default
    /// container, and persists the book.
    pub(crate) fn delete_container(&mut self, id: ContainerId) -> Result<(), String> {
        self.book.remove(id).map_err(|error| error.to_string())?;
        self.tabs.move_all(id, ContainerId::DEFAULT);
        self.save();
        Ok(())
    }

    /// Assigns `tab_id` to `container`. `None`, `Some(ContainerId::DEFAULT)`, or an unknown id
    /// places the tab in the default container (no explicit assignment).
    pub(crate) fn assign_tab(&mut self, tab_id: u64, container: Option<ContainerId>) {
        let target = match container {
            Some(id) if self.book.contains(id) => id,
            Some(unknown) => {
                log::debug!(
                    "containers: ignoring unknown container id {} for tab {tab_id}",
                    unknown.value()
                );
                ContainerId::DEFAULT
            }
            None => ContainerId::DEFAULT,
        };
        self.tabs.assign(tab_id, target);
    }

    /// Returns the explicit non-default container assigned to `tab_id`, or `None` when the tab
    /// is in the default container.
    pub(crate) fn tab_container(&self, tab_id: u64) -> Option<ContainerSummary> {
        let id = self.tabs.assigned_container_of(tab_id)?;
        let container = self.book.get(id)?;
        Some(self.summarize(container))
    }

    /// Drops any container assignment held for a closed tab so a recycled tab id never inherits it.
    pub(crate) fn forget_tab(&mut self, tab_id: u64) {
        self.tabs.forget(tab_id);
    }

    /// Returns the engine storage partition key for `tab_id`: `None` for the default container,
    /// `Some("mercury-container-<id>")` for any isolated container.
    pub(crate) fn partition_key_for_tab(&self, tab_id: u64) -> Option<String> {
        self.tabs.container_of(tab_id).storage_key()
    }

    fn summarize(&self, container: &Container) -> ContainerSummary {
        let id = container.id();
        ContainerSummary {
            id,
            name: container.name().to_owned(),
            kind: container.kind(),
            color: container.style().color(),
            icon: container.style().icon(),
            is_default: container.is_default(),
            is_temporary: container.is_temporary(),
            storage_key: id.storage_key(),
            tab_count: self.tabs.count_in(id),
        }
    }

    /// Atomically persists the container book to `containers.json` (mode 0600 on Unix).
    fn save(&self) {
        if !self.writable {
            return;
        }
        let Some(path) = &self.path else {
            return;
        };
        let payload = serialize_book(&self.book);
        let bytes = match serde_json::to_vec_pretty(&payload) {
            Ok(bytes) => bytes,
            Err(error) => {
                log::warn!("containers: could not encode container book: {error}");
                return;
            }
        };
        if let Err(error) = write_private_atomic(path, &bytes) {
            log::warn!("containers: could not save {}: {error}", path.display());
        }
    }
}

fn serialize_book(book: &ContainerBook) -> Value {
    let entries: Vec<Value> = book
        .iter()
        .map(|container| {
            json!({
                "id": container.id().value(),
                "name": container.name(),
                "kind": container.kind().name(),
                "color": container.style().color().name(),
                "icon": container.style().icon().name(),
                "temporary": container.is_temporary(),
            })
        })
        .collect();
    json!({
        "format_version": FORMAT_VERSION,
        "next_id": book.next_id(),
        "containers": entries,
    })
}

fn load_book_from_file(path: &Path) -> LoadOutcome {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return LoadOutcome::SeedDefaults,
        Err(error) => {
            log::warn!("containers: could not read {}: {error}", path.display());
            return LoadOutcome::SeedDefaults;
        }
    };
    if metadata.len() > MAX_CONTAINERS_FILE_BYTES {
        log::warn!(
            "containers: {} is larger than {} bytes; using defaults",
            path.display(),
            MAX_CONTAINERS_FILE_BYTES
        );
        return LoadOutcome::SeedDefaults;
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("containers: could not read {}: {error}", path.display());
            return LoadOutcome::SeedDefaults;
        }
    };
    let parsed: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(error) => {
            log::warn!(
                "containers: {} is not valid JSON ({error}); using defaults",
                path.display()
            );
            return LoadOutcome::SeedDefaults;
        }
    };
    let Some(object) = parsed.as_object() else {
        log::warn!(
            "containers: {} is not a JSON object; using defaults",
            path.display()
        );
        return LoadOutcome::SeedDefaults;
    };
    let format_version = object
        .get("format_version")
        .and_then(Value::as_u64)
        .unwrap_or(FORMAT_VERSION);
    if format_version > FORMAT_VERSION {
        log::warn!(
            "containers: {} uses newer format version {format_version}; leaving it untouched",
            path.display()
        );
        return LoadOutcome::NewerFormat;
    }
    let Some(raw_entries) = object.get("containers").and_then(Value::as_array) else {
        return LoadOutcome::SeedDefaults;
    };
    if raw_entries.is_empty() {
        return LoadOutcome::SeedDefaults;
    }
    let next_id = object.get("next_id").and_then(Value::as_u64).unwrap_or(0);
    let mut restored = Vec::with_capacity(raw_entries.len());
    for entry in raw_entries {
        let Some(entry_obj) = entry.as_object() else {
            continue;
        };
        let Some(id) = entry_obj
            .get("id")
            .and_then(Value::as_u64)
            .and_then(ContainerId::try_new)
        else {
            continue;
        };
        let Some(name) = entry_obj.get("name").and_then(Value::as_str) else {
            continue;
        };
        let kind = entry_obj
            .get("kind")
            .and_then(Value::as_str)
            .map_or(ContainerKind::Custom, ContainerKind::from_name);
        let color = entry_obj
            .get("color")
            .and_then(Value::as_str)
            .and_then(ContainerColor::from_name)
            .unwrap_or(ContainerColor::Blue);
        let icon = entry_obj
            .get("icon")
            .and_then(Value::as_str)
            .and_then(ContainerIcon::from_name)
            .unwrap_or(ContainerIcon::Globe);
        let temporary = entry_obj
            .get("temporary")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        match Container::restore(id, name, kind, Style::new(color, icon), temporary) {
            Ok(container) => restored.push(container),
            Err(error) => {
                log::warn!("containers: skipping invalid saved container: {error}");
            }
        }
    }
    match ContainerBook::restore(restored, next_id) {
        Ok(book) => LoadOutcome::Loaded(book),
        Err(error) => {
            log::warn!(
                "containers: saved book in {} was invalid ({error}); reseeding defaults",
                path.display()
            );
            LoadOutcome::SeedDefaults
        }
    }
}

thread_local! {
    static STATE: RefCell<ContainersState> = RefCell::new(ContainersState::default());
}

/// Installs the process-wide container state on the UI thread, loading or seeding
/// `<profile_root>/containers.json` when a profile directory is present.
pub(crate) fn install(profile_root: Option<&Path>) {
    let loaded = ContainersState::load_or_init(profile_root);
    STATE.with(|state| *state.borrow_mut() = loaded);
}

/// Every container in creation order, with the default container first.
pub(crate) fn containers() -> Vec<ContainerSummary> {
    STATE.with(|state| state.borrow().containers())
}

/// Creates a custom container and persists `containers.json`.
pub(crate) fn create_container(
    name: &str,
    color: ContainerColor,
    icon: ContainerIcon,
) -> Result<ContainerId, String> {
    STATE.with(|state| state.borrow_mut().create_container(name, color, icon))
}

/// Renames a non-default container and persists `containers.json`.
pub(crate) fn rename_container(id: ContainerId, name: &str) -> Result<(), String> {
    STATE.with(|state| state.borrow_mut().rename_container(id, name))
}

/// Deletes a non-default container, reassigns its tabs to the default container, and persists.
pub(crate) fn delete_container(id: ContainerId) -> Result<(), String> {
    STATE.with(|state| state.borrow_mut().delete_container(id))
}

/// Assigns `tab_id` to `container` (`None` returns it to the default container).
pub(crate) fn assign_tab(tab_id: u64, container: Option<ContainerId>) {
    STATE.with(|state| state.borrow_mut().assign_tab(tab_id, container));
}

/// Returns the non-default container assigned to `tab_id`, or `None` if it is in the default
/// container.
pub(crate) fn tab_container(tab_id: u64) -> Option<ContainerSummary> {
    STATE.with(|state| state.borrow().tab_container(tab_id))
}

/// Clears any container assignment when `tab_id` closes.
pub(crate) fn forget_tab(tab_id: u64) {
    STATE.with(|state| state.borrow_mut().forget_tab(tab_id));
}

/// Returns the storage partition key for `tab_id` (`None` for the default partition).
pub(crate) fn partition_key_for_tab(tab_id: u64) -> Option<String> {
    STATE.with(|state| state.borrow().partition_key_for_tab(tab_id))
}

/// Resolves a [`ContainerColor`] to its calibrated sRGB `(r, g, b)` triple from
/// `mercury-appearance`'s preset palette.
pub(crate) fn color_rgb(color: ContainerColor) -> (u8, u8, u8) {
    if let Some(preset) = group_colour::preset(color.name()) {
        (preset.base.r, preset.base.g, preset.base.b)
    } else {
        (0x2f, 0x6f, 0xd6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_seeds_defaults_and_writes_private_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        install(Some(dir.path()));

        let list = containers();
        let names: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Personal", "Work", "Shopping", "Banking"]);
        assert!(list[0].is_default);
        assert_eq!(list[0].id, ContainerId::DEFAULT);
        assert_eq!(list[0].storage_key, None);
        assert_eq!(list[1].storage_key.as_deref(), Some("mercury-container-1"));

        let saved_path = dir.path().join(CONTAINERS_FILE);
        assert!(
            saved_path.is_file(),
            "containers.json should be seeded on first run"
        );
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
    }

    #[test]
    fn empty_saved_containers_array_reseeds_defaults() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(CONTAINERS_FILE);
        fs::write(&path, r#"{"format_version":1,"next_id":0,"containers":[]}"#).expect("write");

        install(Some(dir.path()));
        let names: Vec<String> = containers().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Personal", "Work", "Shopping", "Banking"]);
    }

    #[test]
    fn persistence_round_trips_crud_and_never_reuses_ids() {
        let dir = tempfile::tempdir().expect("tempdir");
        install(Some(dir.path()));

        let research = create_container("Research", ContainerColor::Teal, ContainerIcon::Book)
            .expect("create Research");
        assert_eq!(research.value(), 4);

        let shopping = containers()
            .into_iter()
            .find(|c| c.name == "Shopping")
            .expect("Shopping default")
            .id;
        delete_container(shopping).expect("delete Shopping");
        rename_container(research, "Lab").expect("rename Research");

        // Reinstall from disk to verify persistence.
        install(Some(dir.path()));
        let reloaded = containers();
        let names: Vec<&str> = reloaded.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Personal", "Work", "Banking", "Lab"]);
        let lab = reloaded
            .iter()
            .find(|c| c.id == research)
            .expect("Lab present");
        assert_eq!(lab.color, ContainerColor::Teal);
        assert_eq!(lab.icon, ContainerIcon::Book);
        assert_eq!(lab.kind, ContainerKind::Custom);

        // Creating another container must not reuse deleted Shopping (2) or Lab (4).
        let next = create_container("Social", ContainerColor::Orchid, ContainerIcon::Heart)
            .expect("create Social");
        assert_eq!(next.value(), 5);
    }

    #[test]
    fn crud_enforces_book_invariants() {
        install(None);

        assert!(create_container("   ", ContainerColor::Blue, ContainerIcon::Globe).is_err());
        assert!(create_container("work", ContainerColor::Blue, ContainerIcon::Globe).is_err());
        assert!(delete_container(ContainerId::DEFAULT).is_err());
        assert!(delete_container(ContainerId::new(999)).is_err());
        assert!(rename_container(ContainerId::DEFAULT, "Mine").is_err());
    }

    #[test]
    fn tab_assignment_forgetting_and_partition_keys_work() {
        install(None);
        let work = containers()
            .into_iter()
            .find(|c| c.name == "Work")
            .expect("Work")
            .id;
        let banking = containers()
            .into_iter()
            .find(|c| c.name == "Banking")
            .expect("Banking")
            .id;

        // Unassigned tab lives in the default partition with no explicit container badge.
        assert_eq!(tab_container(10), None);
        assert_eq!(partition_key_for_tab(10), None);

        // Assign tab 10 to Work and tab 11 to Banking.
        assign_tab(10, Some(work));
        assign_tab(11, Some(banking));
        let tab10 = tab_container(10).expect("tab 10 in Work");
        assert_eq!(tab10.id, work);
        assert_eq!(tab10.name, "Work");
        assert_eq!(tab10.tab_count, 1);
        assert_eq!(
            partition_key_for_tab(10).as_deref(),
            Some("mercury-container-1")
        );
        assert_eq!(
            partition_key_for_tab(11).as_deref(),
            Some("mercury-container-3")
        );

        // Deleting Banking resets tab 11 back to the default partition.
        delete_container(banking).expect("delete Banking");
        assert_eq!(tab_container(11), None);
        assert_eq!(partition_key_for_tab(11), None);

        // Explicit None resets tab 10 back to default.
        assign_tab(10, None);
        assert_eq!(tab_container(10), None);
        assert_eq!(partition_key_for_tab(10), None);

        // Reassign then forget on close.
        assign_tab(10, Some(work));
        assert!(tab_container(10).is_some());
        forget_tab(10);
        assert_eq!(tab_container(10), None);
        assert_eq!(partition_key_for_tab(10), None);

        // Unknown container id safely falls back to default.
        assign_tab(12, Some(ContainerId::new(777)));
        assert_eq!(tab_container(12), None);
        assert_eq!(partition_key_for_tab(12), None);
    }

    #[test]
    fn corrupt_and_newer_files_are_handled_safely() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(CONTAINERS_FILE);

        fs::write(&path, b"{ not valid json").expect("write corrupt");
        install(Some(dir.path()));
        assert_eq!(containers().len(), 4);

        let newer = r#"{"format_version":99,"next_id":10,"containers":[]}"#;
        fs::write(&path, newer).expect("write newer");
        install(Some(dir.path()));
        assert_eq!(containers().len(), 4);
        // Edits in memory must not overwrite a newer format file.
        create_container("Temp", ContainerColor::Mint, ContainerIcon::Key).expect("create");
        assert_eq!(fs::read_to_string(&path).expect("read"), newer);
    }

    #[test]
    fn every_container_color_resolves_to_a_palette_rgb() {
        for color in ContainerColor::ALL {
            assert!(
                group_colour::preset(color.name()).is_some(),
                "missing preset for {}",
                color.name()
            );
            let (r, g, b) = color_rgb(color);
            assert!(u16::from(r) + u16::from(g) + u16::from(b) > 0);
        }
    }
}
