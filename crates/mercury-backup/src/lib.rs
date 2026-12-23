// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Profile backup to one file, and restore from it.
//!
//! A backup holds:
//! - a consistent copy of the profile database (`places.sqlite`: history, bookmarks,
//!   downloads), made with SQLite's `VACUUM INTO` so it works while the browser runs;
//! - `settings.json`;
//! - the session files (`session.json`, `session.previous.json`, `session.recovery.json`);
//! - the saved logins, **only when a backup password is set** (owner decision O-32), read
//!   from the password backend and written in the password manager's CSV.
//!
//! With a backup password the whole file is encrypted: Argon2id derives the key from the
//! password and AES-256-GCM seals the payload in 1 MiB chunks ([`KdfParams`]).
//!
//! What a backup does not hold: cookies, site storage, caches and other engine state, the
//! HTTP disk cache, or downloaded files. Restore writes into a new or empty directory, so
//! the application applies it before it opens the profile.
//!
//! Scheduling is the application's: this crate never reads the clock. [`is_due`] says
//! whether a daily backup is due, [`backup_file_name`] names it, [`prune_backups`]
//! removes the oldest.
//!
//! ```no_run
//! use std::path::Path;
//! use mercury_backup::{CreateRequest, RestoreRequest, PasswordsRestore, backup_file_name,
//!     create_backup, inspect_backup, restore_backup};
//!
//! # fn main() -> Result<(), mercury_backup::BackupError> {
//! let profile = Path::new("/Users/me/Library/Application Support/Mercury Browser/Default");
//! let file = Path::new("/Users/me/Backups").join(backup_file_name(1_796_832_000_000));
//! // Pass `Some(password)` (and a password backend) to encrypt and include logins.
//! let summary = create_backup(&CreateRequest::new(profile, &file))?;
//! let info = inspect_backup(&file, None)?;
//! assert_eq!(info.entries.len(), summary.entries);
//! restore_backup(&RestoreRequest {
//!     archive: &file,
//!     password: None,
//!     destination: Path::new("/tmp/restored-profile"),
//!     passwords: PasswordsRestore::Skip,
//! })?;
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod archive;
mod create;
mod crypto;
mod error;
mod limits;
mod naming;
mod passwords;
mod profile;
mod restore;
mod schedule;
mod snapshot;
mod stream;

pub use archive::EntryKind;
pub use create::{BackupSummary, CreateRequest, create_backup};
pub use crypto::KdfParams;
pub use error::BackupError;
pub use naming::{BACKUP_FILE_PREFIX, BACKUP_FILE_SUFFIX, backup_file_name, is_backup_file_name};
pub use passwords::{LoginImport, export_logins, import_logins};
pub use restore::{
    BackupInfo, EntryInfo, PasswordsOutcome, PasswordsRestore, RestoreRequest, RestoreSummary,
    inspect_backup, restore_backup,
};
pub use schedule::{is_due, prune_backups};
pub use snapshot::snapshot_sqlite;
