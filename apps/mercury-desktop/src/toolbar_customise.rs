// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Toolbar customisation state in the desktop shell.
//!
//! Backed by `mercury-toolbar`'s [`ToolbarLayout`], [`ToolbarItem`], [`ToolbarRegion`],
//! [`CustomiseSession`], and [`StoredToolbar`], persisted atomically to
//! `<profile>/toolbar.json` (mode 0600 on Unix).

#![allow(dead_code)] // wired incrementally by the desktop shell and settings window

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mercury_settings::write_private_atomic;
use mercury_toolbar::{CustomiseSession, StoredToolbar, ToolbarItem, ToolbarLayout, ToolbarRegion};

/// File name inside the profile root.
const TOOLBAR_FILE: &str = "toolbar.json";
/// Hard ceiling on the size of `toolbar.json` read from disk.
const MAX_TOOLBAR_FILE_BYTES: u64 = 64 * 1024;

/// A UI-friendly summary of one toolbar item (whether currently shown or in the hidden palette).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolbarItemSummary {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) region: Option<ToolbarRegion>,
    pub(crate) visible: bool,
    pub(crate) removable: bool,
    pub(crate) is_spacer: bool,
}

/// Manages the active toolbar layout, undoable edit session, and `toolbar.json` persistence.
#[derive(Clone, Debug)]
pub(crate) struct ToolbarCustomiseState {
    session: CustomiseSession,
    path: Option<PathBuf>,
}

impl Default for ToolbarCustomiseState {
    fn default() -> Self {
        Self {
            session: CustomiseSession::new(ToolbarLayout::default()),
            path: None,
        }
    }
}

impl ToolbarCustomiseState {
    /// Loads `toolbar.json` from `profile_root` (repairing unknown/duplicate/missing-menu
    /// entries via [`StoredToolbar::into_layout`]), or starts from [`ToolbarLayout::default`].
    pub(crate) fn load_or_init(profile_root: Option<&Path>) -> Self {
        let Some(root) = profile_root else {
            return Self::default();
        };
        let path = root.join(TOOLBAR_FILE);
        let (layout, repaired) = load_layout_from_file(&path);
        let state = Self {
            session: CustomiseSession::new(layout),
            path: Some(path),
        };
        if repaired {
            state.save();
        }
        state
    }

    /// Returns every registry toolbar item: visible leading items in order, visible trailing items
    /// in order, then hidden palette items in registry order.
    pub(crate) fn items(&self) -> Vec<ToolbarItemSummary> {
        let layout = self.session.layout();
        let mut out = Vec::with_capacity(ToolbarItem::ALL.len());
        for &item in layout.leading() {
            out.push(summarize_item(item, Some(ToolbarRegion::Leading)));
        }
        for &item in layout.trailing() {
            out.push(summarize_item(item, Some(ToolbarRegion::Trailing)));
        }
        for item in ToolbarItem::ALL {
            if !layout.contains(item) {
                out.push(summarize_item(item, None));
            }
        }
        out
    }

    /// The current [`ToolbarLayout`].
    pub(crate) fn layout(&self) -> ToolbarLayout {
        self.session.layout().clone()
    }

    /// Whether the item identified by `id` is currently shown on the toolbar.
    pub(crate) fn is_visible(&self, id: &str) -> bool {
        ToolbarItem::from_id(id).is_some_and(|item| self.session.layout().contains(item))
    }

    /// Toggles an item between visible on the toolbar and hidden in the customise palette.
    ///
    /// Returns `true` when visibility changed, or `false` for an unknown id or a required item
    /// (`browser_menu`) that cannot be removed.
    pub(crate) fn toggle_item(&mut self, id: &str) -> bool {
        let Some(item) = ToolbarItem::from_id(id) else {
            return false;
        };
        let changed = if self.session.layout().contains(item) {
            self.session.remove(item).is_ok()
        } else {
            let (region, index) = default_insertion_spot(self.session.layout(), item);
            if self.session.place(item, region, index).is_ok() {
                true
            } else {
                let fallback = match region {
                    ToolbarRegion::Leading => ToolbarRegion::Trailing,
                    ToolbarRegion::Trailing => ToolbarRegion::Leading,
                };
                let fallback_index = self.session.layout().region(fallback).len();
                self.session.place(item, fallback, fallback_index).is_ok()
            }
        };
        if changed {
            self.save();
        }
        changed
    }

    /// Moves a visible item earlier (`direction < 0`) or later (`direction > 0`) along the
    /// toolbar, crossing between leading and trailing regions at the boundary (except for
    /// `browser_menu`, which `mercury-toolbar` keeps in trailing).
    ///
    /// Returns `true` when the item's position changed.
    pub(crate) fn move_item(&mut self, id: &str, direction: i32) -> bool {
        if direction == 0 {
            return false;
        }
        let Some(item) = ToolbarItem::from_id(id) else {
            return false;
        };
        let Some(region) = self.session.layout().region_of(item) else {
            return false;
        };
        let region_items = self.session.layout().region(region);
        let Some(pos) = region_items.iter().position(|candidate| *candidate == item) else {
            return false;
        };
        let len = region_items.len();

        let moved = if direction < 0 {
            if pos > 0 {
                let steps = usize::try_from(direction.unsigned_abs()).unwrap_or(1);
                let target = pos.saturating_sub(steps);
                self.session.place(item, region, target).is_ok()
            } else if region == ToolbarRegion::Trailing {
                let leading_end = self.session.layout().leading().len();
                self.session
                    .place(item, ToolbarRegion::Leading, leading_end)
                    .is_ok()
            } else {
                false
            }
        } else if pos + 1 < len {
            let steps = usize::try_from(direction).unwrap_or(1);
            let target = pos.saturating_add(steps).min(len - 1);
            self.session.place(item, region, target).is_ok()
        } else if region == ToolbarRegion::Leading {
            self.session.place(item, ToolbarRegion::Trailing, 0).is_ok()
        } else {
            false
        };

        if moved {
            self.save();
        }
        moved
    }

    /// Restores the default toolbar layout and persists `toolbar.json`.
    pub(crate) fn reset_defaults(&mut self) {
        self.session.reset();
        self.save();
    }

    /// Whether there is a toolbar edit to undo.
    pub(crate) fn can_undo(&self) -> bool {
        self.session.can_undo()
    }

    /// Undoes the last toolbar edit and persists `toolbar.json`.
    pub(crate) fn undo(&mut self) -> bool {
        if self.session.undo() {
            self.save();
            true
        } else {
            false
        }
    }

    /// Atomically persists [`StoredToolbar`] JSON to `toolbar.json` (mode 0600 on Unix).
    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let stored = StoredToolbar::from_layout(self.session.layout());
        let bytes = match serde_json::to_vec_pretty(&stored) {
            Ok(bytes) => bytes,
            Err(error) => {
                log::warn!("toolbar: could not encode layout: {error}");
                return;
            }
        };
        if let Err(error) = write_private_atomic(path, &bytes) {
            log::warn!("toolbar: could not save {}: {error}", path.display());
        }
    }
}

/// Natural region and slot for an item being added back from the hidden palette.
fn default_insertion_spot(layout: &ToolbarLayout, item: ToolbarItem) -> (ToolbarRegion, usize) {
    match item {
        ToolbarItem::Back
        | ToolbarItem::Forward
        | ToolbarItem::Reload
        | ToolbarItem::Home
        | ToolbarItem::SidebarToggle => (ToolbarRegion::Leading, layout.leading().len()),
        _ => {
            // Keep the required browser menu anchored at the trailing edge when inserting.
            let trailing = layout.trailing();
            let index = trailing
                .iter()
                .position(|candidate| *candidate == ToolbarItem::BrowserMenu)
                .unwrap_or(trailing.len());
            (ToolbarRegion::Trailing, index)
        }
    }
}

fn summarize_item(item: ToolbarItem, region: Option<ToolbarRegion>) -> ToolbarItemSummary {
    ToolbarItemSummary {
        id: item.id().to_owned(),
        label: item_label(item).to_owned(),
        region,
        visible: region.is_some(),
        removable: item.removable(),
        is_spacer: item.is_spacer(),
    }
}

/// Human-readable label for a [`ToolbarItem`].
pub(crate) fn item_label(item: ToolbarItem) -> &'static str {
    match item {
        ToolbarItem::Back => "Back",
        ToolbarItem::Forward => "Forward",
        ToolbarItem::Reload => "Reload",
        ToolbarItem::Home => "Home",
        ToolbarItem::NewTab => "New tab",
        ToolbarItem::TabSearch => "Tab search",
        ToolbarItem::TabOverview => "Tab overview",
        ToolbarItem::SidebarToggle => "Sidebar",
        ToolbarItem::Bookmarks => "Bookmarks",
        ToolbarItem::History => "History",
        ToolbarItem::Downloads => "Downloads",
        ToolbarItem::Find => "Find in page",
        ToolbarItem::Zoom => "Page zoom",
        ToolbarItem::Share => "Share",
        ToolbarItem::Settings => "Settings",
        ToolbarItem::Space => "Space",
        ToolbarItem::FlexibleSpace => "Flexible space",
        ToolbarItem::BrowserMenu => "Browser menu",
    }
}

/// Loads `toolbar.json`, returning `(layout, repaired)`.
fn load_layout_from_file(path: &Path) -> (ToolbarLayout, bool) {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return (ToolbarLayout::default(), false);
        }
        Err(error) => {
            log::warn!("toolbar: could not read {}: {error}", path.display());
            return (ToolbarLayout::default(), false);
        }
    };
    if metadata.len() > MAX_TOOLBAR_FILE_BYTES {
        log::warn!(
            "toolbar: {} exceeds {} bytes; using defaults",
            path.display(),
            MAX_TOOLBAR_FILE_BYTES
        );
        return (ToolbarLayout::default(), false);
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("toolbar: could not read {}: {error}", path.display());
            return (ToolbarLayout::default(), false);
        }
    };
    let stored: StoredToolbar = match serde_json::from_slice(&bytes) {
        Ok(stored) => stored,
        Err(error) => {
            log::warn!(
                "toolbar: {} is not valid JSON ({error}); using defaults",
                path.display()
            );
            return (ToolbarLayout::default(), false);
        }
    };
    let (layout, notes) = stored.into_layout();
    for note in &notes {
        log::info!("toolbar: repaired {}: {note}", path.display());
    }
    (layout, !notes.is_empty())
}

thread_local! {
    static STATE: RefCell<ToolbarCustomiseState> = RefCell::new(ToolbarCustomiseState::default());
}

/// Installs the process-wide toolbar customisation state on the UI thread, loading
/// `<profile_root>/toolbar.json` when present.
pub(crate) fn install(profile_root: Option<&Path>) {
    let loaded = ToolbarCustomiseState::load_or_init(profile_root);
    STATE.with(|state| *state.borrow_mut() = loaded);
}

/// Every toolbar item: visible leading items, visible trailing items, then hidden items.
pub(crate) fn items() -> Vec<ToolbarItemSummary> {
    STATE.with(|state| state.borrow().items())
}

/// The current [`ToolbarLayout`].
pub(crate) fn layout() -> ToolbarLayout {
    STATE.with(|state| state.borrow().layout())
}

/// Whether the toolbar item with `id` is currently visible on the toolbar.
pub(crate) fn is_visible(id: &str) -> bool {
    STATE.with(|state| state.borrow().is_visible(id))
}

/// Toggles an item's visibility on the toolbar; returns `true` if visibility changed.
pub(crate) fn toggle_item(id: &str) -> bool {
    STATE.with(|state| state.borrow_mut().toggle_item(id))
}

/// Moves a visible item by `direction` (`< 0` earlier, `> 0` later); returns `true` if moved.
pub(crate) fn move_item(id: &str, direction: i32) -> bool {
    STATE.with(|state| state.borrow_mut().move_item(id, direction))
}

/// Resets the toolbar to its default layout and persists `toolbar.json`.
pub(crate) fn reset_defaults() {
    STATE.with(|state| state.borrow_mut().reset_defaults());
}

/// Whether the last toolbar edit can be undone.
pub(crate) fn can_undo() -> bool {
    STATE.with(|state| state.borrow().can_undo())
}

/// Undoes the last toolbar edit and persists `toolbar.json`.
pub(crate) fn undo() -> bool {
    STATE.with(|state| state.borrow_mut().undo())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_toolbar_layout_and_cover_every_registry_item() {
        install(None);
        let all = items();
        assert_eq!(all.len(), ToolbarItem::ALL.len());

        for id in ["back", "forward", "reload", "downloads", "browser_menu"] {
            assert!(is_visible(id), "{id} should be visible by default");
        }
        for id in [
            "home",
            "bookmarks",
            "history",
            "find",
            "settings",
            "unknown",
        ] {
            assert!(!is_visible(id), "{id} should not be visible by default");
        }
        assert_eq!(layout(), ToolbarLayout::default());
    }

    #[test]
    fn toggling_items_updates_visibility_and_protects_browser_menu() {
        install(None);

        assert!(toggle_item("home"));
        assert!(is_visible("home"));
        assert_eq!(
            layout().region_of(ToolbarItem::Home),
            Some(ToolbarRegion::Leading)
        );

        assert!(toggle_item("bookmarks"));
        assert!(is_visible("bookmarks"));
        assert_eq!(
            layout().region_of(ToolbarItem::Bookmarks),
            Some(ToolbarRegion::Trailing)
        );
        // Browser menu remains last in trailing.
        assert_eq!(layout().trailing().last(), Some(&ToolbarItem::BrowserMenu));

        // Toggling home back off hides it.
        assert!(toggle_item("home"));
        assert!(!is_visible("home"));

        // Browser menu cannot be removed.
        assert!(!toggle_item("browser_menu"));
        assert!(is_visible("browser_menu"));

        // Unknown item ids are rejected.
        assert!(!toggle_item("does_not_exist"));
    }

    #[test]
    fn moving_items_reorders_within_and_across_regions() {
        install(None);

        // Leading starts as [Back, Forward, Reload].
        assert!(!move_item("back", -1), "cannot move past start of leading");
        assert!(!move_item("back", 0), "zero direction is a no-op");
        assert!(!move_item("home", 1), "hidden items cannot move");

        assert!(move_item("back", 1));
        assert_eq!(
            layout().leading(),
            &[ToolbarItem::Forward, ToolbarItem::Back, ToolbarItem::Reload]
        );

        assert!(move_item("back", -1));
        assert_eq!(
            layout().leading(),
            &[ToolbarItem::Back, ToolbarItem::Forward, ToolbarItem::Reload]
        );

        // Crossing from end of leading to start of trailing.
        assert!(move_item("reload", 1));
        assert_eq!(
            layout().leading(),
            &[ToolbarItem::Back, ToolbarItem::Forward]
        );
        assert_eq!(
            layout().trailing(),
            &[
                ToolbarItem::Reload,
                ToolbarItem::Downloads,
                ToolbarItem::BrowserMenu,
            ]
        );

        // Crossing back from start of trailing to end of leading.
        assert!(move_item("reload", -1));
        assert_eq!(
            layout().leading(),
            &[ToolbarItem::Back, ToolbarItem::Forward, ToolbarItem::Reload]
        );

        // Browser menu cannot move past the end or into leading.
        assert!(!move_item("browser_menu", 1));
        assert!(move_item("browser_menu", -1));
        assert_eq!(
            layout().trailing(),
            &[ToolbarItem::BrowserMenu, ToolbarItem::Downloads]
        );
        assert!(!move_item("browser_menu", -1), "browser_menu cannot lead");
    }

    #[test]
    fn persistence_round_trips_edits_repairs_and_reset() {
        let dir = tempfile::tempdir().expect("tempdir");
        install(Some(dir.path()));

        assert!(toggle_item("home"));
        assert!(toggle_item("bookmarks"));
        assert!(move_item("forward", -1));
        let edited = layout();

        let saved_path = dir.path().join(TOOLBAR_FILE);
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

        // Reinstall from disk and verify exact layout.
        install(Some(dir.path()));
        assert_eq!(layout(), edited);
        assert!(is_visible("home"));
        assert!(is_visible("bookmarks"));

        // Reset defaults and verify persistence.
        reset_defaults();
        assert_eq!(layout(), ToolbarLayout::default());
        assert!(can_undo());
        assert!(undo());
        assert_eq!(layout(), edited);

        reset_defaults();
        install(Some(dir.path()));
        assert_eq!(layout(), ToolbarLayout::default());

        // Damaged file missing browser_menu and containing unknown id is repaired on load.
        fs::write(
            &saved_path,
            r#"{"leading":["back","future_widget"],"trailing":["downloads"]}"#,
        )
        .expect("write damaged");
        install(Some(dir.path()));
        assert_eq!(layout().leading(), &[ToolbarItem::Back]);
        assert_eq!(
            layout().trailing(),
            &[ToolbarItem::Downloads, ToolbarItem::BrowserMenu]
        );
    }
}
