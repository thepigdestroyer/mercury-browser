// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! When to take the daily backup, and how many to keep.
//!
//! Like the rest of Mercury's data crates this one never reads the clock: the
//! application passes the current time in milliseconds since the Unix epoch.

use std::path::{Path, PathBuf};

use crate::error::BackupError;
use crate::naming::{MILLISECONDS_PER_DAY, is_backup_file_name};

/// Whether a backup should be taken now.
///
/// True when there was no successful backup yet, or when the last one is at
/// least a day old. A clock that went backwards (now before the last backup)
/// never makes a backup due, so a wrong clock cannot overwrite newer ones in a
/// burst.
pub fn is_due(last_backup_ms: Option<u64>, now_ms: u64) -> bool {
    match last_backup_ms {
        None => true,
        Some(last) => now_ms >= last && now_ms - last >= MILLISECONDS_PER_DAY,
    }
}

/// Removes the oldest backups in `directory` until at most `keep` are left.
///
/// Only files named exactly like [`crate::backup_file_name`] produces are
/// touched, and only when they are regular files (a symbolic link with such a
/// name is left alone). Returns the removed paths, oldest first.
pub fn prune_backups(directory: &Path, keep: usize) -> Result<Vec<PathBuf>, BackupError> {
    let mut backups = Vec::new();
    let entries = std::fs::read_dir(directory).map_err(BackupError::io_at("read", directory))?;
    for entry in entries {
        let entry = entry.map_err(BackupError::io_at("read", directory))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_backup_file_name(name) {
            continue;
        }
        let file_type = entry
            .file_type()
            .map_err(BackupError::io_at("inspect", entry.path()))?;
        if !file_type.is_file() {
            continue;
        }
        backups.push((name.to_owned(), entry.path()));
    }
    // The names are fixed-width dates, so text order is time order.
    backups.sort_by(|left, right| left.0.cmp(&right.0));
    let remove = backups.len().saturating_sub(keep);
    let mut removed = Vec::with_capacity(remove);
    for (_, path) in backups.into_iter().take(remove) {
        std::fs::remove_file(&path).map_err(BackupError::io_at("remove", &path))?;
        removed.push(path);
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_backup_is_due() {
        assert!(is_due(None, 0));
    }

    #[test]
    fn a_backup_is_due_again_after_a_day() {
        let last = 1_796_832_000_000;
        assert!(!is_due(Some(last), last));
        assert!(!is_due(Some(last), last + MILLISECONDS_PER_DAY - 1));
        assert!(is_due(Some(last), last + MILLISECONDS_PER_DAY));
        assert!(is_due(Some(last), last + 3 * MILLISECONDS_PER_DAY));
    }

    #[test]
    fn a_clock_that_went_backwards_does_not_make_a_backup_due() {
        assert!(!is_due(Some(1_000_000), 999_999));
    }

    fn directory() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("mercury-backup-prune-")
            .tempdir()
            .expect("a temporary directory")
    }

    #[test]
    fn the_oldest_backups_are_removed_and_other_files_kept() {
        let dir = directory();
        let names = [
            "mercury-backup-20261207-100000.mbk",
            "mercury-backup-20261208-100000.mbk",
            "mercury-backup-20261209-100000.mbk",
        ];
        for name in names {
            std::fs::write(dir.path().join(name), b"backup").unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), b"keep").unwrap();

        let removed = prune_backups(dir.path(), 2).expect("the prune");

        assert_eq!(
            removed,
            [dir.path().join("mercury-backup-20261207-100000.mbk")]
        );
        assert!(!dir.path().join(names[0]).exists());
        assert!(dir.path().join(names[1]).exists());
        assert!(dir.path().join(names[2]).exists());
        assert!(dir.path().join("notes.txt").exists());
    }

    #[test]
    fn keeping_more_than_there_are_removes_nothing() {
        let dir = directory();
        std::fs::write(
            dir.path().join("mercury-backup-20261209-100000.mbk"),
            b"backup",
        )
        .unwrap();

        assert!(prune_backups(dir.path(), 5).expect("the prune").is_empty());
    }

    #[test]
    fn keeping_none_removes_every_backup() {
        let dir = directory();
        std::fs::write(
            dir.path().join("mercury-backup-20261209-100000.mbk"),
            b"backup",
        )
        .unwrap();

        assert!(prune_backups(dir.path(), 0).expect("the prune").len() == 1);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_with_a_backup_name_is_left_alone() {
        let dir = directory();
        let target = dir.path().join("target");
        std::fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(
            &target,
            dir.path().join("mercury-backup-20261209-100000.mbk"),
        )
        .unwrap();

        assert!(prune_backups(dir.path(), 0).expect("the prune").is_empty());
        assert!(target.exists());
    }
}
