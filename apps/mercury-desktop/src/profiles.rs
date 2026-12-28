// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Desktop profile registry management and multi-profile window launching.
//!
//! Wraps `mercury_profiles::Registry` in UI-thread state so Settings and menus can list, create,
//! rename, delete and switch named profiles, spawning another Mercury Browser process with
//! `--profile-dir <dir>` for the chosen profile.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;

use mercury_profiles::{Profile, ProfileColour, ProfileId, ProfileName, Registry, RegistryLoad};

/// One named browser profile as shown in the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProfileSummary {
    pub id: String,
    pub name: String,
    pub colour: String,
    pub directory: PathBuf,
    pub is_default: bool,
}

struct State {
    profiles_root: Option<PathBuf>,
    registry: Registry,
}

impl Default for State {
    fn default() -> Self {
        Self {
            profiles_root: None,
            registry: Registry::synthesized(),
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Loads `profiles.json` under `profiles_root` (or starts with only the synthesized default
/// profile in memory when `profiles_root` is `None`).
pub(crate) fn install(profiles_root: Option<&Path>) {
    let next = match profiles_root {
        Some(root) => {
            let RegistryLoad { registry, problem } = Registry::load(root);
            if let Some(problem) = problem {
                log::warn!("profiles: {}", problem.message());
            }
            if let Err(error) = registry.check_directories(root) {
                log::warn!("profiles: {error}");
            }
            State {
                profiles_root: Some(root.to_path_buf()),
                registry,
            }
        }
        None => State::default(),
    };
    STATE.with(|state| {
        *state.borrow_mut() = next;
    });
}

/// Lists every profile in the registry, in registry order.
pub(crate) fn list_profiles() -> Vec<ProfileSummary> {
    STATE.with(|state| {
        let state = state.borrow();
        let root = state.profiles_root.as_deref();
        state
            .registry
            .profiles()
            .iter()
            .map(|profile| summarize(profile, root))
            .collect()
    })
}

/// Creates a new named profile, assigns the first unused profile colour, persists the registry
/// when a `profiles_root` is configured, and returns the new profile's summary.
pub(crate) fn create_profile(name: &str) -> Result<ProfileSummary, String> {
    let profile_name = ProfileName::new(name).map_err(|error| error.to_string())?;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let colour = ProfileColour::first_unused(
            state
                .registry
                .profiles()
                .iter()
                .map(|profile| profile.colour),
        );
        let mut next = state.registry.clone();
        let id = next
            .create(profile_name, colour)
            .map_err(|error| error.to_string())?;
        if let Some(root) = state.profiles_root.as_deref() {
            next.check_directories(root)
                .map_err(|error| error.to_string())?;
            next.save(root).map_err(|error| error.to_string())?;
        }
        let summary = next
            .get(&id)
            .map(|profile| summarize(profile, state.profiles_root.as_deref()))
            .ok_or_else(|| "newly created profile missing from registry".to_owned())?;
        state.registry = next;
        Ok(summary)
    })
}

/// Renames the profile with `id` while keeping its id and directory unchanged.
pub(crate) fn rename_profile(id: &str, name: &str) -> Result<(), String> {
    let profile_id = ProfileId::parse(id).map_err(|error| error.to_string())?;
    let profile_name = ProfileName::new(name).map_err(|error| error.to_string())?;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let mut next = state.registry.clone();
        next.rename(&profile_id, profile_name)
            .map_err(|error| error.to_string())?;
        if let Some(root) = state.profiles_root.as_deref() {
            next.save(root).map_err(|error| error.to_string())?;
        }
        state.registry = next;
        Ok(())
    })
}

/// Removes a non-default profile from the registry and removes its data directory if present.
pub(crate) fn delete_profile(id: &str) -> Result<(), String> {
    let profile_id = ProfileId::parse(id).map_err(|error| error.to_string())?;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let mut next = state.registry.clone();
        let removed = next
            .remove(&profile_id)
            .map_err(|error| error.to_string())?;
        if let Some(root) = state.profiles_root.as_deref() {
            next.save(root).map_err(|error| error.to_string())?;
            let dir = removed.root(root);
            match std::fs::symlink_metadata(&dir) {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                    if let Err(error) = std::fs::remove_dir_all(&dir) {
                        log::warn!(
                            "profiles: removed {} from registry but could not delete {}: {error}",
                            removed.id,
                            dir.display()
                        );
                    }
                }
                _ => {}
            }
        }
        state.registry = next;
        Ok(())
    })
}

/// Builds the command that launches `executable` using `--profile-dir <profile_dir>`.
pub(crate) fn launch_profile_command(executable: &Path, profile_dir: &Path) -> Command {
    let mut command = Command::new(executable);
    command.arg("--profile-dir").arg(profile_dir);
    command
}

/// Spawns a new Mercury Browser window running against `profile_dir`.
///
/// A background thread reaps the child so a long-lived parent process never leaves a zombie.
pub(crate) fn open_profile_window(profile_dir: &Path) -> Result<(), String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("cannot find this program to open a profile window: {error}"))?;
    spawn_profile_window(&executable, profile_dir)
}

fn spawn_profile_window(executable: &Path, profile_dir: &Path) -> Result<(), String> {
    let mut child = launch_profile_command(executable, profile_dir)
        .spawn()
        .map_err(|error| format!("could not open profile window: {error}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn summarize(profile: &Profile, profiles_root: Option<&Path>) -> ProfileSummary {
    let directory = match profiles_root {
        Some(root) => profile.root(root),
        None => profile.directory.as_path().to_path_buf(),
    };
    ProfileSummary {
        id: profile.id.as_str().to_owned(),
        name: profile.name.as_str().to_owned(),
        colour: profile.colour.id().to_owned(),
        directory,
        is_default: profile.id.is_default(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use mercury_profiles::REGISTRY_FILE;

    use super::*;

    #[test]
    fn default_profile_is_always_listed_even_when_registry_file_is_absent() {
        let root = tempfile::tempdir().expect("profiles root");
        install(Some(root.path()));

        let listed = list_profiles();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "default");
        assert_eq!(listed[0].name, "Default");
        assert!(listed[0].is_default);
        assert_eq!(listed[0].directory, root.path().join("Default"));
        assert!(!root.path().join(REGISTRY_FILE).exists());
    }

    #[test]
    fn create_rename_persist_and_delete_profiles() {
        let root = tempfile::tempdir().expect("profiles root");
        install(Some(root.path()));

        let work = create_profile("Work").expect("create Work");
        assert_eq!(work.name, "Work");
        assert!(!work.is_default);
        assert_eq!(work.directory, root.path().join("Profiles").join(&work.id));
        assert!(root.path().join(REGISTRY_FILE).is_file());

        // Duplicate name (case-insensitive) and invalid names are refused.
        assert!(create_profile("work").is_err());
        assert!(create_profile("   ").is_err());
        assert!(create_profile("bad/name").is_err());

        // Rename preserves id and directory.
        rename_profile(&work.id, "Office").expect("rename to Office");
        let after_rename = list_profiles()
            .into_iter()
            .find(|p| p.id == work.id)
            .expect("renamed profile");
        assert_eq!(after_rename.name, "Office");
        assert_eq!(after_rename.directory, work.directory);

        // Reload in a separate thread to simulate restart.
        let root_path = root.path().to_path_buf();
        let expected_id = work.id.clone();
        std::thread::spawn(move || {
            install(Some(&root_path));
            let loaded = list_profiles();
            assert_eq!(loaded.len(), 2);
            let office = loaded
                .iter()
                .find(|p| p.id == expected_id)
                .expect("persisted profile");
            assert_eq!(office.name, "Office");
        })
        .join()
        .expect("reload thread");

        // Default profile cannot be deleted.
        assert!(delete_profile("default").is_err());

        // Create a dummy data directory for the custom profile and confirm delete removes it.
        std::fs::create_dir_all(&work.directory).expect("profile data dir");
        std::fs::write(work.directory.join("settings.json"), "{}").expect("settings file");

        delete_profile(&work.id).expect("delete custom profile");
        assert!(!work.directory.exists());
        assert_eq!(list_profiles().len(), 1);
    }

    #[test]
    fn launch_profile_command_passes_profile_dir_argument() {
        let exe = Path::new("/Applications/Mercury Browser.app/Contents/MacOS/mercury-browser");
        let dir =
            Path::new("/Users/example/Library/Application Support/Mercury Browser/Profiles/abc");

        let command = launch_profile_command(exe, dir);

        assert_eq!(command.get_program(), exe.as_os_str());
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["--profile-dir", &dir.display().to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn spawn_profile_window_runs_executable_with_profile_dir() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let record = dir.path().join("args.txt");
        let script = dir.path().join("fake-mercury");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}.tmp' && mv '{0}.tmp' '{0}'\n",
                record.display()
            ),
        )
        .expect("script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("executable");

        let target_profile = dir.path().join("Profiles/work");
        spawn_profile_window(&script, &target_profile).expect("spawn fake mercury");

        let deadline = Instant::now() + Duration::from_secs(10);
        while !record.exists() {
            assert!(Instant::now() < deadline, "script never recorded arguments");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            std::fs::read_to_string(&record).expect("recorded args"),
            format!("--profile-dir\n{}\n", target_profile.display())
        );
    }
}
