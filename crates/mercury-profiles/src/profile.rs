// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! A registry entry and the paths it resolves to.
//!
//! The directory is stored relative to the application's data directory and is confined to it:
//! no absolute path, no `..`, and no symbolic link on the way (checked against the disk by
//! [`Registry::check_directories`](crate::registry::Registry::check_directories)).

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::colour::ProfileColour;
use crate::name::{ProfileId, ProfileName};

/// The subdirectory of the application's data directory that holds new profiles.
pub const PROFILES_DIRECTORY: &str = "Profiles";

/// The directory of the default profile, relative to the application's data directory (the
/// historical location, kept so no existing user data moves).
pub const DEFAULT_PROFILE_DIRECTORY: &str = "Default";

/// A profile: a stable id, a display name, a colour and its directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// The stable identity.
    pub id: ProfileId,
    /// The display name.
    pub name: ProfileName,
    /// The colour shown in the picker, the menus and the Dock icon.
    pub colour: ProfileColour,
    /// Where the profile's data lives, relative to the application's data directory.
    pub directory: RelativeDirectory,
}

/// The paths of one profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfilePaths {
    /// The profile root (what `--profile-dir` names).
    pub root: PathBuf,
    /// Servo's data directory under the root.
    pub servo_config_dir: PathBuf,
    /// The history and bookmarks database.
    pub places_database: PathBuf,
    /// The profile's settings file.
    pub settings_file: PathBuf,
}

impl Profile {
    /// The default profile's entry: the historical directory, the name "Default", blue.
    pub fn default_profile() -> Self {
        Self {
            id: ProfileId::default_profile(),
            name: ProfileName::default(),
            colour: ProfileColour::default(),
            directory: RelativeDirectory(DEFAULT_PROFILE_DIRECTORY.to_owned()),
        }
    }

    /// The profile's root directory under `app_dir`.
    pub fn root(&self, app_dir: &Path) -> PathBuf {
        app_dir.join(self.directory.as_path())
    }

    /// The paths the desktop app opens for this profile.
    pub fn paths(&self, app_dir: &Path) -> ProfilePaths {
        let root = self.root(app_dir);
        ProfilePaths {
            servo_config_dir: root.join("servo"),
            places_database: root.join("places.sqlite"),
            settings_file: root.join("settings.json"),
            root,
        }
    }
}

/// A directory relative to the application's data directory: one or more normal components,
/// stored with `/` separators.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelativeDirectory(String);

/// Why a string is not a usable relative directory.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DirectoryError {
    /// An empty string.
    #[error("a directory cannot be empty")]
    Empty,
    /// An absolute path, a `..`, a `.` or a prefix.
    #[error("a directory is relative to the application directory and cannot leave it")]
    NotRelative,
    /// A backslash or a NUL.
    #[error("a directory uses `/` separators and no NUL")]
    BadCharacter,
}

impl RelativeDirectory {
    /// Validates `text` as a relative directory.
    pub fn new(text: &str) -> Result<Self, DirectoryError> {
        if text.is_empty() {
            return Err(DirectoryError::Empty);
        }
        if text.contains('\\') || text.contains('\0') {
            return Err(DirectoryError::BadCharacter);
        }
        // No empty segments: `a//b` and `a/` would otherwise resolve to the same path as
        // `a/b` and `a`, hiding what the registry really names.
        if text.split('/').any(str::is_empty) {
            return Err(DirectoryError::NotRelative);
        }
        let path = Path::new(text);
        if path.is_absolute()
            || !path
                .components()
                .all(|component| matches!(component, Component::Normal(_)))
        {
            return Err(DirectoryError::NotRelative);
        }
        Ok(Self(text.to_owned()))
    }

    /// The directory as a path.
    pub fn as_path(&self) -> &Path {
        Path::new(&self.0)
    }

    /// The directory as stored.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RelativeDirectory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for RelativeDirectory {
    type Error = DirectoryError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl From<RelativeDirectory> for String {
    fn from(directory: RelativeDirectory) -> Self {
        directory.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> Profile {
        Profile {
            id: ProfileId::default_profile(),
            name: ProfileName::new("Default").expect("a name"),
            colour: ProfileColour::Blue,
            directory: RelativeDirectory::new(DEFAULT_PROFILE_DIRECTORY).expect("a directory"),
        }
    }

    #[test]
    fn the_default_profile_lives_at_default() {
        let paths = profile().paths(Path::new("/data/Mercury Browser"));
        assert_eq!(paths.root, Path::new("/data/Mercury Browser/Default"));
        assert_eq!(
            paths.servo_config_dir,
            Path::new("/data/Mercury Browser/Default/servo")
        );
        assert_eq!(
            paths.places_database,
            Path::new("/data/Mercury Browser/Default/places.sqlite")
        );
        assert_eq!(
            paths.settings_file,
            Path::new("/data/Mercury Browser/Default/settings.json")
        );
    }

    #[test]
    fn a_nested_relative_directory_is_accepted() {
        assert_eq!(
            RelativeDirectory::new("Profiles/0123abcd")
                .expect("a directory")
                .as_str(),
            "Profiles/0123abcd"
        );
    }

    #[test]
    fn escaping_or_absolute_directories_are_refused() {
        for text in [
            "",
            "../outside",
            "Profiles/../../outside",
            "/absolute",
            "./Profiles",
            "Profiles//x",
            "Profiles\\x",
        ] {
            assert!(
                RelativeDirectory::new(text).is_err(),
                "{text:?} should be refused"
            );
        }
    }
}
