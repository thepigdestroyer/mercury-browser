// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! ML08: the sheet a new profile sees once (the privacy note, importing from another browser,
//! making Mercury the default browser). The profile remembers it with a marker file, so it is
//! not a setting: "Reset All Settings" keeps it, and a profile made before this feature does
//! not see the sheet.

use std::path::Path;

use mercury_ui::MainWindow;
use slint::ComponentHandle;

/// The marker file in the profile root: present once the sheet has been answered.
const MARKER: &str = "first-run-finished";

/// Whether to show the sheet: a profile with neither a saved setting nor the marker (so a
/// profile that predates the sheet is never shown it), in a run a person is watching (never in
/// an automated one: screenshot, background or import runs).
fn should_show(marker_exists: bool, settings_exist: bool, automated: bool) -> bool {
    !marker_exists && !settings_exist && !automated
}

/// Offers the sheet over the window before it is shown. Call after the import window is
/// configured (its button opens it) and before `window.show()`.
pub(crate) fn start(window: &MainWindow, root: Option<&Path>, automated: bool) {
    let Some(root) = root else {
        return;
    };
    if !should_show(
        root.join(MARKER).exists(),
        root.join("settings.json").exists(),
        automated,
    ) {
        return;
    }
    window.set_first_run_open(true);
    window.set_can_set_default_browser(cfg!(target_os = "macos"));

    let import_window = window.as_weak();
    window.on_first_run_import(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = import_window.upgrade() {
            crate::import_ui::show_import_window(&window);
        }
    });

    window.on_first_run_set_default_browser(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if !crate::default_browser::set_as_default() {
            log::warn!("could not ask the system to make Mercury the default browser");
        }
    });

    let finish_window = window.as_weak();
    let finish_root = root.to_path_buf();
    window.on_first_run_finished(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        finish(&finish_window, &finish_root);
    });
}

/// Answers the sheet: writes the marker, then closes it. A marker that cannot be written is
/// logged and the sheet closes anyway: it is offered again next start rather than blocking use.
fn finish(window: &slint::Weak<MainWindow>, root: &Path) {
    if let Err(error) = std::fs::write(root.join(MARKER), b"") {
        log::warn!("could not remember that the first run is done: {error}");
    }
    if let Some(window) = window.upgrade() {
        window.set_first_run_open(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_profile_in_a_watched_run_sees_the_sheet_once() {
        assert!(should_show(false, false, false));
        assert!(!should_show(true, false, false), "answered already");
        assert!(!should_show(false, true, false), "an upgraded profile");
        assert!(
            !should_show(false, false, true),
            "automated runs never see it"
        );
        assert!(!should_show(true, true, true));
    }
}
