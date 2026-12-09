// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The profile's files, opened without following links and created privately.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::path::Path;

use crate::archive::EntryKind;
use crate::error::BackupError;

/// The settings file in the profile root (`mercury-settings`).
pub(crate) const SETTINGS_FILE: &str = "settings.json";
/// The session files in the profile root (`mercury-settings`); a backup takes all of them.
pub(crate) const SESSION_FILES: [&str; 3] = [
    "session.json",
    "session.previous.json",
    "session.recovery.json",
];
/// The profile database (`mercury-store`): history, bookmarks and downloads.
pub(crate) const PLACES_DATABASE: &str = "places.sqlite";
/// The saved logins inside a backup, in the password manager's CSV.
pub(crate) const PASSWORDS_FILE: &str = "passwords.csv";

/// The profile files a backup copies as they are, in the order it writes them.
pub(crate) fn profile_files() -> impl Iterator<Item = &'static str> {
    std::iter::once(SETTINGS_FILE).chain(SESSION_FILES)
}

/// Whether a restored entry of this kind may carry this name.
///
/// Only the names this crate writes are restored: a backup is not a way to
/// put arbitrary files into a profile.
pub(crate) fn is_restorable(kind: EntryKind, name: &str) -> bool {
    match kind {
        EntryKind::ProfileFile => profile_files().any(|known| known == name),
        EntryKind::Sqlite => name == PLACES_DATABASE,
        EntryKind::Passwords => name == PASSWORDS_FILE,
    }
}

/// Opens `root/name` for reading, or returns `None` when it does not exist.
///
/// A symbolic link or anything that is not a regular file is an error: a profile
/// file is never read through a link.
pub(crate) fn open_regular_file(
    root: &Path,
    name: &str,
) -> Result<Option<(u64, File)>, BackupError> {
    let path = root.join(name);
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(BackupError::Io(error).at("read", &path)),
        Ok(metadata) if !metadata.is_file() => {
            return Err(BackupError::NotAFile { path });
        }
        Ok(_) => {}
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options
        .open(&path)
        .map_err(BackupError::io_at("read", &path))?;
    let metadata = file.metadata().map_err(BackupError::io_at("read", &path))?;
    if !metadata.is_file() {
        return Err(BackupError::NotAFile { path });
    }
    Ok(Some((metadata.len(), file)))
}

/// Creates `path` as a new private file, never replacing anything.
pub(crate) fn create_private_file(path: &Path) -> Result<File, BackupError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options
        .open(path)
        .map_err(BackupError::io_at("create", path))
}

/// Creates `path` and its parents, readable by this user only on Unix.
pub(crate) fn create_private_directory(path: &Path) -> Result<(), BackupError> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder
        .create(path)
        .map_err(BackupError::io_at("create", path))
}

/// Whether `path` is an existing directory, without following a link to one.
pub(crate) fn is_real_directory(path: &Path) -> Result<bool, BackupError> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(BackupError::Io(error).at("inspect", path)),
        Ok(metadata) => Ok(metadata.is_dir()),
    }
}

/// Whether `path` exists at all, without following a link.
pub(crate) fn exists_no_follow(path: &Path) -> Result<bool, BackupError> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(BackupError::Io(error).at("inspect", path)),
    }
}

/// Whether a directory holds any entry.
pub(crate) fn is_empty_directory(path: &Path) -> Result<bool, BackupError> {
    let mut entries = std::fs::read_dir(path).map_err(BackupError::io_at("read", path))?;
    Ok(entries.next().is_none())
}
