// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The one error type of this crate.

use std::io;
use std::path::PathBuf;

use mercury_passwords::PasswordError;

/// What a backup operation can fail with.
///
/// Messages never contain a password, a login or file contents; a path and an operation
/// name are shown so the user knows which file failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BackupError {
    /// A read or write failed.
    #[error(transparent)]
    Io(#[from] io::Error),

    /// Some operation on a path failed.
    #[error("could not {operation} {}: {source}", path.display())]
    At {
        /// What was being done, for example `read` or `write`.
        operation: &'static str,
        /// The file or directory involved.
        path: PathBuf,
        /// What went wrong.
        #[source]
        source: Box<BackupError>,
    },

    /// The file does not start like a Mercury backup.
    #[error("this is not a Mercury Browser backup")]
    NotABackup,

    /// The file's format version is newer than this build understands.
    #[error("this backup was written by a newer Mercury Browser (format {0})")]
    UnsupportedVersion(u16),

    /// The password is wrong or the encrypted bytes were changed.
    #[error("the backup password is wrong, or the backup is damaged")]
    Authentication,

    /// The file is a backup but its contents are broken.
    #[error("the backup is damaged: {0}")]
    Damaged(&'static str),

    /// The file holds a kind of entry this build does not know.
    #[error("the backup holds something this version does not understand")]
    UnknownContent,

    /// Saved logins were asked for without a backup password.
    #[error("passwords can be included in a backup only when a backup password is set")]
    PasswordsNeedPassword,

    /// An empty backup password was given.
    #[error("the backup password is empty")]
    EmptyPassword,

    /// The backup is encrypted and no password was given.
    #[error("this backup is encrypted; a backup password is needed to read it")]
    PasswordRequired,

    /// A backup already exists at the destination.
    #[error("a file named {} already exists", path.display())]
    DestinationExists {
        /// The existing file.
        path: PathBuf,
    },

    /// A restore target already holds something.
    #[error(
        "{} is not empty; restore into a new or empty directory",
        path.display()
    )]
    DestinationNotEmpty {
        /// The directory that was not empty.
        path: PathBuf,
    },

    /// The profile held nothing to back up.
    #[error("nothing in the profile could be backed up")]
    Empty,

    /// The backup holds a name that this build must not write.
    #[error("the backup holds the entry {0:?}, which this version does not restore")]
    UnsafeEntryName(String),

    /// The backup holds more entries than this build accepts.
    #[error("the backup holds too many entries")]
    TooManyEntries,

    /// One entry is larger than this build accepts.
    #[error("the backup holds an entry that is too large")]
    EntryTooLarge,

    /// The path cannot be used as a text in SQLite or in a file name.
    #[error("the path is not valid UTF-8")]
    NonUtf8Path,

    /// The key-derivation settings read from a file are outside the accepted range.
    #[error("the key-derivation settings in the backup are not acceptable")]
    InvalidKdf,

    /// The operating system's random source failed.
    #[error("the system's random source is unavailable")]
    RandomUnavailable,

    /// A saved login could not be read, written or parsed.
    #[error("a saved login could not be handled: {0}")]
    Passwords(#[from] PasswordError),

    /// The profile database could not be read or copied.
    #[error("the profile database could not be copied: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// A profile entry that should be a regular file is something else.
    #[error("{} is not a regular file", path.display())]
    NotAFile {
        /// The entry that is not a regular file.
        path: PathBuf,
    },
}

impl BackupError {
    /// Adds what was being done and on which path.
    pub(crate) fn at(self, operation: &'static str, path: impl AsRef<std::path::Path>) -> Self {
        Self::At {
            operation,
            path: path.as_ref().to_path_buf(),
            source: Box::new(self),
        }
    }

    /// The error a read or write of `path` failed with.
    pub(crate) fn io_at(
        operation: &'static str,
        path: impl AsRef<std::path::Path>,
    ) -> impl FnOnce(io::Error) -> Self {
        let path = path.as_ref().to_path_buf();
        move |source| Self::Io(source).at(operation, path)
    }
}
