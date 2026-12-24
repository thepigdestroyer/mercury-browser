// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Private windows (W2-13): a second Mercury process with a temporary profile, a fixed look and
//! the private-mode rules.
//!
//! - `mode`: the mode flag and the rules, as data.
//! - `spawn`: File ▸ New Private Window / ⇧⌘N starts the second process (also the Dock menu's
//!   action once macos-1 adds the item).
//!
//! A private run's data lives in the temporary profile `profile::open_profile` creates for it, so
//! cookies, cache, storage, history and the download list end with the process. Its preferences
//! come from the default profile: `seed_settings` copies `settings.json` into the temporary
//! profile before the settings load, and nothing is ever written back.

mod mode;
mod spawn;

use std::path::Path;

use mercury_appearance::{Metrics, palettes};
use mercury_ui::Look;

use crate::profile::{ActiveProfile, ProfilePaths};

pub(crate) use mode::{is_on, keeps_history, rules, start};
pub(crate) use spawn::open_private_window;

/// The settings file's name in a profile (`mercury_settings`' `SETTINGS_FILE`, private there).
const SETTINGS_FILE: &str = "settings.json";

/// The fixed look of a private window: the `private` palette in both schemes and the roomy
/// sizes. Nothing the user stored is read, so there is nothing to fall back from either.
pub(crate) fn look() -> Look {
    let palette = palettes::find("private").unwrap_or_else(palettes::default_palette);
    Look::new(palette, palette, Metrics::ROOMY)
}

/// Copies the default profile's `settings.json` into this private run's temporary profile, so
/// the window uses the user's preferences (search engine, blocking, HTTPS-only, startup) without
/// reading their data. A missing or unreadable file is not an error: the run then uses the
/// defaults. Never writes to `source`.
pub(crate) fn seed_settings(profile: &ActiveProfile) {
    let Some(target_root) = profile
        .paths
        .as_ref()
        .filter(|_| is_on() && profile.is_temporary())
        .map(|paths| paths.root.as_path())
    else {
        return;
    };
    let Some(default) = ProfilePaths::resolve(dirs::data_dir().as_deref(), None) else {
        return;
    };
    seed_file(
        &default.root.join(SETTINGS_FILE),
        &target_root.join(SETTINGS_FILE),
    );
}

/// Copies `source` over `target` when `source` is a regular file. Failures are logged and leave
/// the run on its defaults.
fn seed_file(source: &Path, target: &Path) {
    if source == target {
        return;
    }
    match std::fs::metadata(source) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            log::warn!("private: cannot read {}: {error}", source.display());
            return;
        }
    }
    match std::fs::copy(source, target) {
        Ok(_) => log::info!("private: preferences copied from the default profile"),
        Err(error) => log::warn!(
            "private: could not copy {} to {}: {error}; the defaults are used",
            source.display(),
            target.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_private_look_is_the_fixed_private_palette_in_both_schemes() {
        let look = look();

        assert_eq!(look.palette_light.id, "private");
        assert_eq!(look.palette_dark.id, "private");
        assert_eq!(look.metrics, Metrics::ROOMY);
        assert!(!look.palette_light.selectable, "nothing can switch it on");
    }

    #[test]
    fn a_settings_file_is_copied_and_nothing_else() {
        let source_dir = tempfile::tempdir().expect("a directory");
        let target_dir = tempfile::tempdir().expect("a directory");
        let source = source_dir.path().join(SETTINGS_FILE);
        let target = target_dir.path().join(SETTINGS_FILE);
        std::fs::write(&source, "{\"a\": 1}").expect("a file");

        seed_file(&source, &target);

        assert_eq!(
            std::fs::read_to_string(&target).expect("the copy"),
            "{\"a\": 1}"
        );
        assert_eq!(
            std::fs::read_to_string(&source).expect("the original"),
            "{\"a\": 1}",
            "the default profile is only read"
        );
    }

    #[test]
    fn a_missing_settings_file_leaves_the_target_alone() {
        let source_dir = tempfile::tempdir().expect("a directory");
        let target_dir = tempfile::tempdir().expect("a directory");
        let target = target_dir.path().join(SETTINGS_FILE);

        seed_file(&source_dir.path().join(SETTINGS_FILE), &target);

        assert!(!target.exists());
    }

    #[test]
    fn a_directory_named_like_the_settings_file_is_not_copied() {
        let source_dir = tempfile::tempdir().expect("a directory");
        let target_dir = tempfile::tempdir().expect("a directory");
        let source = source_dir.path().join(SETTINGS_FILE);
        std::fs::create_dir(&source).expect("a directory");
        let target = target_dir.path().join(SETTINGS_FILE);

        seed_file(&source, &target);

        assert!(!target.exists());
    }
}
