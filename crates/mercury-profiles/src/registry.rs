// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `profiles.json`: the list of profiles, the default one and the last one used.
//!
//! The file is read without following a symbolic link, validated whole, and written
//! atomically (a temporary file in the same directory, then a rename) with mode 0600. A file
//! this code cannot use is moved aside, never overwritten: a newer Mercury's registry, or one
//! a person edited by hand, is still there for them.
//!
//! # Concurrency
//!
//! One process owns a registry file at a time. [`Registry::save`] replaces the whole file
//! atomically, but it does not merge: two processes that each load, change and save lose one
//! side's changes (a new profile can vanish; a removed one can reappear pointing at a deleted
//! directory; a `last_used` update is overwritten). The desktop process is the registry's
//! owner. Another process that must change it has to serialize the whole read-modify-write
//! with the owner (a lock held from load to save, or a request to the owner), never just call
//! `save` on its own copy.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::colour::ProfileColour;
use crate::name::{ProfileId, ProfileName};
use crate::profile::{
    DEFAULT_PROFILE_DIRECTORY, DirectoryError, PROFILES_DIRECTORY, Profile, RelativeDirectory,
};

/// The registry's file name in the application's data directory.
pub const REGISTRY_FILE: &str = "profiles.json";
/// The largest registry file read. Even a registry of hundreds of profiles is far smaller;
/// the cap keeps a corrupted or hostile file from exhausting memory.
pub const MAX_REGISTRY_BYTES: u64 = 1024 * 1024;
/// The format version this code writes and the only one it reads.
pub const FORMAT_VERSION: u32 = 1;

/// The profile list of one installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registry {
    profiles: Vec<Profile>,
    default: ProfileId,
    last_used: ProfileId,
}

/// The on-disk shape. Kept apart from [`Registry`] so the invariants are checked on read.
#[derive(Debug, Serialize, Deserialize)]
struct RegistryFile {
    version: u32,
    #[serde(rename = "default")]
    default_profile: ProfileId,
    last_used: ProfileId,
    profiles: Vec<Profile>,
}

/// What [`Registry::load`] found.
#[derive(Debug)]
pub struct RegistryLoad {
    /// The registry to use, always present: a fresh default one when the file was missing or
    /// unusable.
    pub registry: Registry,
    /// Something to tell the user, when the file was not simply missing.
    pub problem: Option<RegistryProblem>,
}

/// Why a registry file could not be used as it was.
#[derive(Debug)]
pub enum RegistryProblem {
    /// The file was invalid and has been moved aside.
    Damaged {
        /// Where it now is.
        moved_to: PathBuf,
        /// What was wrong with it.
        reason: String,
    },
    /// The file could not be read and was left as it is.
    Unreadable {
        /// The file.
        path: PathBuf,
        /// The cause.
        error: io::Error,
    },
    /// Something other than a regular file is at the registry's path; it was left alone.
    NotARegularFile {
        /// What is at the path.
        path: PathBuf,
    },
}

impl RegistryProblem {
    /// One user-facing sentence.
    pub fn message(&self) -> String {
        match self {
            Self::Damaged { moved_to, reason } => format!(
                "the profile list was damaged ({reason}); it was moved to {} and a fresh one \
                 with the default profile is used",
                moved_to.display()
            ),
            Self::Unreadable { path, error } => format!(
                "the profile list at {} cannot be read: {error}; only the default profile is \
                 available",
                path.display()
            ),
            Self::NotARegularFile { path } => format!(
                "the profile list at {} is not a regular file; it was left alone and only the \
                 default profile is available",
                path.display()
            ),
        }
    }
}

/// Something the registry refused to do.
#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    /// A file system operation failed.
    #[error("cannot {action} {path}: {source}")]
    Io {
        /// What was being done.
        action: &'static str,
        /// The file or directory.
        path: PathBuf,
        /// The cause.
        source: io::Error,
    },
    /// The file is not the JSON this code writes.
    #[error("the profile registry could not be read or written as JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// A version this code does not know.
    #[error("the profile registry has version {0}, which this Mercury does not know")]
    UnsupportedVersion(u32),
    /// No profile at all.
    #[error("the profile registry has no profiles")]
    NoProfiles,
    /// Two entries share an id.
    #[error("two profiles have the id {0}")]
    DuplicateId(ProfileId),
    /// Two entries share a name.
    #[error("two profiles are named {0}")]
    DuplicateName(ProfileName),
    /// The default id is not the default profile's id.
    #[error("the registry's default profile must be `default`, not {0}")]
    DefaultProfileNotDefault(ProfileId),
    /// The default id names no entry.
    #[error("the registry's default profile {0} is missing")]
    DefaultProfileMissing(ProfileId),
    /// The default profile is not at its historical directory.
    #[error("the default profile must live in {DEFAULT_PROFILE_DIRECTORY}, not {directory}")]
    DefaultProfileMoved {
        /// The directory the file named.
        directory: RelativeDirectory,
    },
    /// Another profile already has this name.
    #[error("a profile is already named {0}")]
    NameTaken(ProfileName),
    /// Two entries have the same directory.
    #[error("two profiles use the directory {0}")]
    DuplicateDirectory(RelativeDirectory),
    /// One entry's directory is inside another's.
    #[error("the profile directory {directory} is inside {parent}")]
    NestedDirectory {
        /// The inner directory.
        directory: RelativeDirectory,
        /// The directory it is inside.
        parent: RelativeDirectory,
    },
    /// An entry lives at the root that every new profile is created under.
    #[error("the profile directory {0} is shared by every profile created later")]
    SharedDirectory(RelativeDirectory),
    /// No entry has this id.
    #[error("there is no profile with the id {0}")]
    UnknownProfile(ProfileId),
    /// The default profile is the one identity that cannot go.
    #[error("the default profile cannot be removed")]
    CannotRemoveDefault,
    /// A profile's directory is a symlink or under one, so it could lead outside the app dir.
    #[error("the profile directory {directory} is not safe: {source}")]
    UnsafeDirectory {
        /// The directory.
        directory: RelativeDirectory,
        /// Why it was refused.
        source: io::Error,
    },
    /// Something other than a regular file is where the registry is written.
    #[error("the profile registry at {0} is not a regular file; it is left alone")]
    NotAFile(PathBuf),
    /// The random source failed while making a new id.
    #[error("no random source is available for a new profile id")]
    NoRandomId,
    /// A directory string is not valid.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
}

impl Registry {
    /// The registry of an installation that never made one: the default profile only.
    pub fn synthesized() -> Self {
        let default = ProfileId::default_profile();
        Self {
            profiles: vec![Profile::default_profile()],
            default: default.clone(),
            last_used: default,
        }
    }

    /// Reads `<app_dir>/profiles.json`. A missing file gives [`Registry::synthesized`] and
    /// writes nothing; a damaged one is moved aside; anything else is left alone.
    pub fn load(app_dir: &Path) -> RegistryLoad {
        let path = app_dir.join(REGISTRY_FILE);
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return RegistryLoad {
                    registry: Self::synthesized(),
                    problem: None,
                };
            }
            Err(error) => {
                return RegistryLoad {
                    registry: Self::synthesized(),
                    problem: Some(RegistryProblem::Unreadable { path, error }),
                };
            }
        };
        if !metadata.is_file() {
            return RegistryLoad {
                registry: Self::synthesized(),
                problem: Some(RegistryProblem::NotARegularFile { path }),
            };
        }
        if metadata.len() > MAX_REGISTRY_BYTES {
            let reason = format!(
                "the file is {} bytes; at most {MAX_REGISTRY_BYTES} are read",
                metadata.len()
            );
            return match move_aside(&path) {
                Ok(moved_to) => RegistryLoad {
                    registry: Self::synthesized(),
                    problem: Some(RegistryProblem::Damaged { moved_to, reason }),
                },
                Err(error) => RegistryLoad {
                    registry: Self::synthesized(),
                    problem: Some(RegistryProblem::Unreadable { path, error }),
                },
            };
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                return RegistryLoad {
                    registry: Self::synthesized(),
                    problem: Some(RegistryProblem::Unreadable { path, error }),
                };
            }
        };
        let parsed = serde_json::from_slice::<RegistryFile>(&bytes)
            .map_err(RegistryError::Json)
            .and_then(Self::from_file);
        match parsed {
            Ok(registry) => RegistryLoad {
                registry,
                problem: None,
            },
            Err(error) => match move_aside(&path) {
                Ok(moved_to) => RegistryLoad {
                    registry: Self::synthesized(),
                    problem: Some(RegistryProblem::Damaged {
                        moved_to,
                        reason: error.to_string(),
                    }),
                },
                Err(rename_error) => RegistryLoad {
                    registry: Self::synthesized(),
                    problem: Some(RegistryProblem::Unreadable {
                        path,
                        error: rename_error,
                    }),
                },
            },
        }
    }

    /// Writes the registry to `<app_dir>/profiles.json`, atomically and privately.
    pub fn save(&self, app_dir: &Path) -> Result<(), RegistryError> {
        create_private_directory(app_dir).map_err(|source| RegistryError::Io {
            action: "create",
            path: app_dir.to_path_buf(),
            source,
        })?;
        let path = app_dir.join(REGISTRY_FILE);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                return Err(RegistryError::NotAFile(path));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(RegistryError::Io {
                    action: "inspect",
                    path,
                    source,
                });
            }
        }
        let file = RegistryFile {
            version: FORMAT_VERSION,
            default_profile: self.default.clone(),
            last_used: self.last_used.clone(),
            profiles: self.profiles.clone(),
        };
        let mut json = serde_json::to_vec_pretty(&file)?;
        json.push(b'\n');
        let temporary = app_dir.join(format!(
            ".{REGISTRY_FILE}.{}-{}.tmp",
            std::process::id(),
            nanos()
        ));
        let result = write_then_rename(&temporary, &path, &json);
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result
    }

    /// Every profile, in the registry's order.
    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    /// The entry with this id.
    pub fn get(&self, id: &ProfileId) -> Option<&Profile> {
        self.profiles.iter().find(|profile| &profile.id == id)
    }

    /// The default profile, or `None` for a registry with no profiles.
    ///
    /// The public API never produces an empty registry (the file with no profiles is
    /// refused on load), but this does not index the list, so even one cannot panic.
    pub fn default_profile(&self) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|profile| profile.id == self.default)
            .or_else(|| self.profiles.first())
    }

    /// The profile the last successful run used, falling back to the default.
    pub fn last_used(&self) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|profile| profile.id == self.last_used)
            .or_else(|| self.default_profile())
    }

    /// Adds a profile named `name` with `colour`; its directory is `Profiles/<id>` and is not
    /// created here. Returns the new id.
    pub fn create(
        &mut self,
        name: ProfileName,
        colour: ProfileColour,
    ) -> Result<ProfileId, RegistryError> {
        self.refuse_taken_name(&name, None)?;
        let id = ProfileId::generate().map_err(|_| RegistryError::NoRandomId)?;
        let directory = RelativeDirectory::new(&format!("{PROFILES_DIRECTORY}/{id}"))?;
        self.profiles.push(Profile {
            id: id.clone(),
            name,
            colour,
            directory,
        });
        Ok(id)
    }

    /// Renames a profile. The id and the directory stay.
    pub fn rename(&mut self, id: &ProfileId, name: ProfileName) -> Result<(), RegistryError> {
        self.refuse_taken_name(&name, Some(id))?;
        self.profile_mut(id)?.name = name;
        Ok(())
    }

    /// Recolours a profile.
    pub fn set_colour(
        &mut self,
        id: &ProfileId,
        colour: ProfileColour,
    ) -> Result<(), RegistryError> {
        self.profile_mut(id)?.colour = colour;
        Ok(())
    }

    /// Records the last successfully used profile.
    pub fn set_last_used(&mut self, id: &ProfileId) -> Result<(), RegistryError> {
        if self.get(id).is_none() {
            return Err(RegistryError::UnknownProfile(id.clone()));
        }
        self.last_used = id.clone();
        Ok(())
    }

    /// Removes a profile (not the default). The caller removes the directory after this
    /// succeeds. If it was the last used, the default becomes the last used.
    pub fn remove(&mut self, id: &ProfileId) -> Result<Profile, RegistryError> {
        // Compare with the registry's actual default, not with the literal id: a file is
        // validated so the two agree, but the guard must follow what this registry protects.
        if id == &self.default {
            return Err(RegistryError::CannotRemoveDefault);
        }
        let position = self
            .profiles
            .iter()
            .position(|profile| &profile.id == id)
            .ok_or_else(|| RegistryError::UnknownProfile(id.clone()))?;
        let removed = self.profiles.remove(position);
        if self.last_used == removed.id {
            self.last_used = self.default.clone();
        }
        Ok(removed)
    }

    /// Refuses a profile directory that is, or is reached through, a symbolic link under
    /// `app_dir`, and one that leaves it.
    pub fn check_directories(&self, app_dir: &Path) -> Result<(), RegistryError> {
        for profile in &self.profiles {
            confine(app_dir, profile.directory.as_path()).map_err(|source| {
                RegistryError::UnsafeDirectory {
                    directory: profile.directory.clone(),
                    source,
                }
            })?;
        }
        Ok(())
    }

    fn profile_mut(&mut self, id: &ProfileId) -> Result<&mut Profile, RegistryError> {
        self.profiles
            .iter_mut()
            .find(|profile| &profile.id == id)
            .ok_or_else(|| RegistryError::UnknownProfile(id.clone()))
    }

    fn refuse_taken_name(
        &self,
        name: &ProfileName,
        except: Option<&ProfileId>,
    ) -> Result<(), RegistryError> {
        match self
            .profiles
            .iter()
            .find(|profile| profile.name.collides_with(name) && Some(&profile.id) != except)
        {
            Some(existing) => Err(RegistryError::NameTaken(existing.name.clone())),
            None => Ok(()),
        }
    }

    /// A registry with these entries, for tests that need a state the public API refuses
    /// (an empty list, duplicate names, another default id).
    #[cfg(test)]
    pub(crate) fn for_test(profiles: Vec<Profile>, default: ProfileId) -> Self {
        Self {
            last_used: default.clone(),
            profiles,
            default,
        }
    }

    fn from_file(file: RegistryFile) -> Result<Self, RegistryError> {
        if file.version != FORMAT_VERSION {
            return Err(RegistryError::UnsupportedVersion(file.version));
        }
        if file.profiles.is_empty() {
            return Err(RegistryError::NoProfiles);
        }
        for (position, profile) in file.profiles.iter().enumerate() {
            let earlier = &file.profiles[..position];
            if earlier.iter().any(|other| other.id == profile.id) {
                return Err(RegistryError::DuplicateId(profile.id.clone()));
            }
            if earlier
                .iter()
                .any(|other| other.name.collides_with(&profile.name))
            {
                return Err(RegistryError::DuplicateName(profile.name.clone()));
            }
            // Every entry owns its directory: two profiles in one directory, or one inside
            // another, would let removing either delete the other's data.
            if !profile.id.is_default() && profile.directory.as_str() == PROFILES_DIRECTORY {
                return Err(RegistryError::SharedDirectory(profile.directory.clone()));
            }
            for other in earlier {
                if profile.directory == other.directory {
                    return Err(RegistryError::DuplicateDirectory(profile.directory.clone()));
                }
                if profile
                    .directory
                    .as_path()
                    .starts_with(other.directory.as_path())
                {
                    return Err(RegistryError::NestedDirectory {
                        directory: profile.directory.clone(),
                        parent: other.directory.clone(),
                    });
                }
                if other
                    .directory
                    .as_path()
                    .starts_with(profile.directory.as_path())
                {
                    return Err(RegistryError::NestedDirectory {
                        directory: other.directory.clone(),
                        parent: profile.directory.clone(),
                    });
                }
            }
        }
        if !file.default_profile.is_default() {
            return Err(RegistryError::DefaultProfileNotDefault(
                file.default_profile.clone(),
            ));
        }
        let default = file
            .profiles
            .iter()
            .find(|profile| profile.id == file.default_profile)
            .ok_or_else(|| RegistryError::DefaultProfileMissing(file.default_profile.clone()))?;
        if default.directory.as_str() != DEFAULT_PROFILE_DIRECTORY {
            return Err(RegistryError::DefaultProfileMoved {
                directory: default.directory.clone(),
            });
        }
        // A last-used entry that no longer exists is not worth losing the registry over.
        let last_used = if file
            .profiles
            .iter()
            .any(|profile| profile.id == file.last_used)
        {
            file.last_used
        } else {
            file.default_profile.clone()
        };
        Ok(Self {
            profiles: file.profiles,
            default: file.default_profile,
            last_used,
        })
    }
}

/// Renames a damaged registry to `<name>.damaged-<n>`, the first free `n`.
fn move_aside(path: &Path) -> io::Result<PathBuf> {
    for number in 1..=1000 {
        let candidate = path.with_file_name(format!("{REGISTRY_FILE}.damaged-{number}"));
        if std::fs::symlink_metadata(&candidate).is_err() {
            std::fs::rename(path, &candidate)?;
            return Ok(candidate);
        }
    }
    Err(io::Error::other("too many damaged registries"))
}

/// Writes `bytes` to `temporary` (mode 0600, new file only), syncs it, then renames it to
/// `path`.
fn write_then_rename(temporary: &Path, path: &Path, bytes: &[u8]) -> Result<(), RegistryError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(temporary)
        .map_err(|source| RegistryError::Io {
            action: "write",
            path: temporary.to_path_buf(),
            source,
        })?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|source| RegistryError::Io {
            action: "write",
            path: temporary.to_path_buf(),
            source,
        })?;
    drop(file);
    std::fs::rename(temporary, path).map_err(|source| RegistryError::Io {
        action: "rename",
        path: path.to_path_buf(),
        source,
    })
}

/// Creates `path` and missing parents with mode 0700.
fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Refuses a path reached through a symbolic link under `app_dir`.
fn confine(app_dir: &Path, relative: &Path) -> io::Result<()> {
    let mut current = app_dir.to_path_buf();
    for component in relative.components() {
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(io::Error::other(format!(
                    "{} is a symbolic link",
                    current.display()
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(label: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "mercury-profiles-test-{label}-{}-{}",
                std::process::id(),
                nanos()
            ));
            std::fs::create_dir_all(&directory).expect("the test directory");
            Self(directory)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn name(text: &str) -> ProfileName {
        ProfileName::new(text).expect("a valid name")
    }

    #[test]
    fn a_missing_registry_is_the_default_profile_and_writes_nothing() {
        let directory = TestDirectory::new("missing");
        let RegistryLoad { registry, problem } = Registry::load(directory.path());
        let files = std::fs::read_dir(directory.path())
            .expect("the directory")
            .count();
        assert!(problem.is_none());
        assert_eq!(registry.profiles().len(), 1);
        assert_eq!(
            registry.default_profile().expect("the default profile").id,
            ProfileId::default_profile()
        );
        assert_eq!(
            registry
                .default_profile()
                .expect("the default profile")
                .directory
                .as_str(),
            DEFAULT_PROFILE_DIRECTORY
        );
        assert_eq!(files, 0);
    }

    #[test]
    fn save_then_load_round_trips() {
        let directory = TestDirectory::new("round-trip");
        let mut registry = Registry::synthesized();
        let id = registry
            .create(name("Work"), ProfileColour::Orange)
            .expect("a new profile");
        registry.set_last_used(&id).expect("a known profile");
        registry
            .save(directory.path())
            .expect("the registry is saved");

        let RegistryLoad { registry, problem } = Registry::load(directory.path());
        assert!(problem.is_none());
        assert_eq!(registry.profiles().len(), 2);
        assert_eq!(registry.last_used().expect("a last used profile").id, id);
        assert_eq!(
            registry.get(&id).expect("the new profile").name.as_str(),
            "Work"
        );
        assert_eq!(
            registry.get(&id).expect("the new profile").colour,
            ProfileColour::Orange
        );
    }

    #[test]
    fn a_new_profile_gets_a_random_id_and_its_own_directory() {
        let mut registry = Registry::synthesized();
        let first = registry
            .create(name("Work"), ProfileColour::Red)
            .expect("a new profile");
        let second = registry
            .create(name("Home"), ProfileColour::Green)
            .expect("a new profile");
        assert_ne!(first, second);
        assert_eq!(
            registry
                .get(&first)
                .expect("the profile")
                .directory
                .as_str(),
            format!("Profiles/{first}")
        );
    }

    #[test]
    fn a_name_already_taken_is_refused_ignoring_case() {
        let mut registry = Registry::synthesized();
        registry
            .create(name("Work"), ProfileColour::Red)
            .expect("a new profile");
        assert!(matches!(
            registry.create(name("wORK"), ProfileColour::Blue),
            Err(RegistryError::NameTaken(_))
        ));
    }

    #[test]
    fn renaming_keeps_the_id_and_directory_and_refuses_collisions() {
        let mut registry = Registry::synthesized();
        let work = registry
            .create(name("Work"), ProfileColour::Red)
            .expect("a new profile");
        let home = registry
            .create(name("Home"), ProfileColour::Green)
            .expect("a new profile");
        let before = registry.get(&work).expect("the profile").clone();

        registry.rename(&work, name("Office")).expect("a free name");
        assert!(matches!(
            registry.rename(&work, name("home")),
            Err(RegistryError::NameTaken(_))
        ));

        let after = registry.get(&work).expect("the profile");
        assert_eq!(after.id, before.id);
        assert_eq!(after.directory, before.directory);
        assert_eq!(after.name.as_str(), "Office");
        assert!(registry.get(&home).is_some());
    }

    #[test]
    fn the_default_profile_cannot_be_removed() {
        let mut registry = Registry::synthesized();
        assert!(matches!(
            registry.remove(&ProfileId::default_profile()),
            Err(RegistryError::CannotRemoveDefault)
        ));
        assert_eq!(registry.profiles().len(), 1);
    }

    #[test]
    fn removing_the_last_used_profile_falls_back_to_the_default() {
        let mut registry = Registry::synthesized();
        let work = registry
            .create(name("Work"), ProfileColour::Red)
            .expect("a new profile");
        registry.set_last_used(&work).expect("a known profile");

        let removed = registry.remove(&work).expect("a removable profile");

        assert_eq!(removed.id, work);
        assert_eq!(
            registry.last_used().expect("a last used profile").id,
            ProfileId::default_profile()
        );
        assert!(registry.get(&work).is_none());
    }

    #[test]
    fn set_last_used_refuses_an_unknown_id_and_is_saved() {
        let directory = TestDirectory::new("set-last-used");
        let mut registry = Registry::synthesized();
        let work = registry
            .create(name("Work"), ProfileColour::Red)
            .expect("a new profile");
        let stranger = ProfileId::parse("0123456789abcdef0123456789abcdef").expect("an id");

        assert!(matches!(
            registry.set_last_used(&stranger),
            Err(RegistryError::UnknownProfile(_))
        ));
        registry.set_last_used(&work).expect("a known profile");
        assert_eq!(registry.last_used().expect("a last used profile").id, work);

        registry.save(directory.path()).expect("the registry");
        let loaded = Registry::load(directory.path()).registry;
        assert_eq!(loaded.last_used().expect("a last used profile").id, work);
    }

    #[test]
    fn a_registry_larger_than_the_cap_is_moved_aside() {
        let directory = TestDirectory::new("oversized");
        let path = directory.path().join(REGISTRY_FILE);
        std::fs::write(&path, vec![b' '; MAX_REGISTRY_BYTES as usize + 1]).expect("a large file");

        let RegistryLoad { registry, problem } = Registry::load(directory.path());

        assert_eq!(registry.profiles().len(), 1);
        assert!(matches!(problem, Some(RegistryProblem::Damaged { .. })));
        assert!(!path.exists());
    }

    #[test]
    fn a_damaged_registry_is_moved_aside_and_the_default_is_used() {
        let directory = TestDirectory::new("damaged");
        let path = directory.path().join(REGISTRY_FILE);
        std::fs::write(&path, "{ not json").expect("a damaged file");

        let RegistryLoad { registry, problem } = Registry::load(directory.path());

        assert_eq!(registry.profiles().len(), 1);
        let RegistryProblem::Damaged { moved_to, .. } = problem.expect("a problem to report")
        else {
            panic!("expected a damaged registry");
        };
        assert!(!path.exists());
        assert!(moved_to.exists());
        assert_eq!(
            std::fs::read_to_string(&moved_to).expect("the moved file"),
            "{ not json"
        );
    }

    #[test]
    fn a_newer_registry_is_moved_aside_not_overwritten() {
        let directory = TestDirectory::new("newer");
        let registry = Registry::synthesized();
        registry.save(directory.path()).expect("a registry");
        let path = directory.path().join(REGISTRY_FILE);
        let text = std::fs::read_to_string(&path)
            .expect("the registry")
            .replace("\"version\": 1", "\"version\": 99");
        std::fs::write(&path, text).expect("a newer registry");

        let RegistryLoad { problem, .. } = Registry::load(directory.path());

        assert!(matches!(problem, Some(RegistryProblem::Damaged { .. })));
        assert!(!path.exists());
    }

    #[test]
    fn duplicate_ids_or_names_in_the_file_are_damaged() {
        let directory = TestDirectory::new("duplicates");
        let mut registry = Registry::synthesized();
        registry
            .create(name("Work"), ProfileColour::Red)
            .expect("a new profile");
        registry.save(directory.path()).expect("a registry");
        let path = directory.path().join(REGISTRY_FILE);
        let text = std::fs::read_to_string(&path).expect("the registry");

        let duplicate_name = text.replace("\"name\": \"Work\"", "\"name\": \"Default\"");
        std::fs::write(&path, duplicate_name).expect("a duplicate name");
        let RegistryLoad { problem, .. } = Registry::load(directory.path());
        assert!(matches!(problem, Some(RegistryProblem::Damaged { .. })));

        std::fs::remove_file(&path).ok();
        let duplicate_id = text.replace(
            &format!("\"id\": \"{}\"", registry.profiles()[1].id),
            "\"id\": \"default\"",
        );
        std::fs::write(&path, duplicate_id).expect("a duplicate id");
        let RegistryLoad { problem, .. } = Registry::load(directory.path());
        assert!(matches!(problem, Some(RegistryProblem::Damaged { .. })));
    }

    #[test]
    fn the_default_profile_must_be_at_the_historical_directory() {
        let directory = TestDirectory::new("moved-default");
        let registry = Registry::synthesized();
        registry.save(directory.path()).expect("a registry");
        let path = directory.path().join(REGISTRY_FILE);
        let text = std::fs::read_to_string(&path)
            .expect("the registry")
            .replace(
                "\"directory\": \"Default\"",
                "\"directory\": \"Profiles/default\"",
            );
        std::fs::write(&path, text).expect("a moved default");

        let RegistryLoad { problem, .. } = Registry::load(directory.path());
        assert!(matches!(problem, Some(RegistryProblem::Damaged { .. })));
    }

    fn write_registry(directory: &TestDirectory, profiles: Vec<Profile>) {
        let default = ProfileId::default_profile();
        let file = RegistryFile {
            version: FORMAT_VERSION,
            default_profile: default.clone(),
            last_used: default,
            profiles,
        };
        std::fs::write(
            directory.path().join(REGISTRY_FILE),
            serde_json::to_vec(&file).expect("the registry JSON"),
        )
        .expect("the registry file");
    }

    fn entry(id: &str, label: &str, directory: &str) -> Profile {
        Profile {
            id: ProfileId::parse(id).expect("an id"),
            name: name(label),
            colour: ProfileColour::Red,
            directory: RelativeDirectory::new(directory).expect("a directory"),
        }
    }

    #[test]
    fn duplicate_nested_or_shared_directories_are_damaged() {
        let hex = "0123456789abcdef0123456789abcdef";
        let other = "fedcba9876543210fedcba9876543210";
        for (label, profiles) in [
            (
                "duplicate",
                vec![
                    Profile::default_profile(),
                    entry(hex, "Work", DEFAULT_PROFILE_DIRECTORY),
                ],
            ),
            (
                "nested",
                vec![
                    Profile::default_profile(),
                    entry(hex, "Work", "Profiles/work"),
                    entry(other, "Home", "Profiles/work/inner"),
                ],
            ),
            (
                "parent",
                vec![
                    Profile::default_profile(),
                    entry(hex, "Work", "Profiles/work"),
                    entry(other, "Home", PROFILES_DIRECTORY),
                ],
            ),
            (
                "root",
                vec![
                    Profile::default_profile(),
                    entry(hex, "Work", PROFILES_DIRECTORY),
                ],
            ),
            (
                "inside-default",
                vec![
                    Profile::default_profile(),
                    entry(hex, "Work", "Default/servo"),
                ],
            ),
        ] {
            let directory = TestDirectory::new(label);
            write_registry(&directory, profiles);

            let RegistryLoad { problem, .. } = Registry::load(directory.path());

            assert!(
                matches!(problem, Some(RegistryProblem::Damaged { .. })),
                "{label} should be damaged"
            );
        }
    }

    #[test]
    fn an_unknown_last_used_is_repaired_to_the_default() {
        let directory = TestDirectory::new("last-used");
        let mut registry = Registry::synthesized();
        registry
            .create(name("Work"), ProfileColour::Red)
            .expect("a new profile");
        registry.save(directory.path()).expect("a registry");
        let path = directory.path().join(REGISTRY_FILE);
        let text = std::fs::read_to_string(&path)
            .expect("the registry")
            .replace(
                &format!(
                    "\"last_used\": \"{}\"",
                    registry.last_used().expect("a last used profile").id
                ),
                "\"last_used\": \"0123456789abcdef0123456789abcdef\"",
            );
        std::fs::write(&path, text).expect("a repaired registry");

        let RegistryLoad { registry, problem } = Registry::load(directory.path());
        assert!(problem.is_none());
        assert_eq!(
            registry.last_used().expect("a last used profile").id,
            ProfileId::default_profile()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_profile_directory_is_refused() {
        use std::os::unix::fs::symlink;

        let directory = TestDirectory::new("symlinked");
        let outside = TestDirectory::new("outside");
        std::fs::create_dir_all(directory.path().join(PROFILES_DIRECTORY))
            .expect("the profiles directory");
        symlink(
            outside.path(),
            directory.path().join(PROFILES_DIRECTORY).join("linked"),
        )
        .expect("the symlink");
        let mut registry = Registry::synthesized();
        registry.profiles.push(Profile {
            id: ProfileId::parse("0123456789abcdef0123456789abcdef").expect("an id"),
            name: name("Linked"),
            colour: ProfileColour::Red,
            directory: RelativeDirectory::new("Profiles/linked").expect("a directory"),
        });

        assert!(matches!(
            registry.check_directories(directory.path()),
            Err(RegistryError::UnsafeDirectory { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn the_registry_is_written_privately() {
        use std::os::unix::fs::PermissionsExt;

        let base = TestDirectory::new("private");
        let app_dir = base.path().join("Mercury Browser");
        let registry = Registry::synthesized();
        registry.save(&app_dir).expect("a registry");

        let directory_mode = std::fs::metadata(&app_dir)
            .expect("the app directory")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = std::fs::metadata(app_dir.join(REGISTRY_FILE))
            .expect("the registry")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(directory_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }

    #[test]
    fn the_default_entry_must_have_the_default_id() {
        let directory = TestDirectory::new("default-id");
        Registry::synthesized()
            .save(directory.path())
            .expect("a registry");
        let path = directory.path().join(REGISTRY_FILE);
        let text = std::fs::read_to_string(&path).expect("the registry");
        let hex = "0123456789abcdef0123456789abcdef";
        let text = text
            .replace(
                "\"default\": \"default\"",
                &format!("\"default\": \"{hex}\""),
            )
            .replace("\"id\": \"default\"", &format!("\"id\": \"{hex}\""));
        std::fs::write(&path, text).expect("a registry with another default id");

        let RegistryLoad { problem, .. } = Registry::load(directory.path());

        assert!(matches!(problem, Some(RegistryProblem::Damaged { .. })));
        assert!(!path.exists());
    }

    #[test]
    fn the_actual_default_cannot_be_removed_whatever_its_id() {
        let hex = ProfileId::parse("0123456789abcdef0123456789abcdef").expect("an id");
        let mut registry = Registry::for_test(
            vec![Profile {
                id: hex.clone(),
                name: name("Work"),
                colour: ProfileColour::Red,
                directory: RelativeDirectory::new(DEFAULT_PROFILE_DIRECTORY).expect("a directory"),
            }],
            hex.clone(),
        );

        assert!(matches!(
            registry.remove(&hex),
            Err(RegistryError::CannotRemoveDefault)
        ));
        assert_eq!(registry.profiles().len(), 1);
    }

    #[test]
    fn an_empty_registry_has_no_default_and_does_not_panic() {
        let registry = Registry::for_test(Vec::new(), ProfileId::default_profile());
        assert!(registry.default_profile().is_none());
        assert!(registry.last_used().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn save_refuses_to_replace_a_symlink() {
        use std::os::unix::fs::symlink;

        let directory = TestDirectory::new("save-symlink");
        let target = directory.path().join("elsewhere.json");
        std::fs::write(&target, "keep me").expect("the target");
        symlink(&target, directory.path().join(REGISTRY_FILE)).expect("the symlink");

        let result = Registry::synthesized().save(directory.path());

        assert!(matches!(result, Err(RegistryError::NotAFile(_))));
        assert_eq!(
            std::fs::read_to_string(&target).expect("the target"),
            "keep me"
        );
    }
}
