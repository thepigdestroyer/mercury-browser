// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! A consistent copy of the profile database.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::BackupError;
use crate::profile::exists_no_follow;

/// How long the copy waits for the browser's own connection to finish a write.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Copies the SQLite database at `source` to `destination` with `VACUUM INTO`.
///
/// `VACUUM INTO` reads the database through SQLite itself, so committed rows still in
/// the write-ahead log are included and the copy is consistent even while the browser
/// writes to it. The source is opened read-only and is never changed. The destination
/// must not exist yet (SQLite refuses to overwrite).
///
/// Returns `false` when there is no database at `source` (nothing to copy).
pub fn snapshot_sqlite(source: &Path, destination: &Path) -> Result<bool, BackupError> {
    match std::fs::symlink_metadata(source) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(BackupError::Io(error).at("read", source)),
        Ok(metadata) if !metadata.is_file() => {
            return Err(BackupError::NotAFile {
                path: source.to_path_buf(),
            });
        }
        Ok(_) => {}
    }
    if exists_no_follow(destination)? {
        return Err(BackupError::DestinationExists {
            path: destination.to_path_buf(),
        });
    }
    let destination_text = destination.to_str().ok_or(BackupError::NonUtf8Path)?;
    let connection = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| BackupError::Sqlite(error).at("open", source))?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection
        .execute("VACUUM INTO ?1", [destination_text])
        .map_err(|error| BackupError::Sqlite(error).at("copy", source))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(label: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(&format!("mercury-backup-snapshot-{label}-"))
            .tempdir()
            .expect("a temporary directory")
    }

    #[test]
    fn a_missing_database_is_not_an_error() {
        let dir = directory("missing");

        let copied = snapshot_sqlite(&dir.path().join("places.sqlite"), &dir.path().join("copy"))
            .expect("a missing database is nothing to copy");

        assert!(!copied);
    }

    #[test]
    fn committed_rows_are_copied_even_from_the_write_ahead_log() {
        let dir = directory("wal");
        let source = dir.path().join("places.sqlite");
        let destination = dir.path().join("copy.sqlite");
        let writer = Connection::open(&source).expect("the source database");
        writer
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA wal_autocheckpoint = 0;
                 CREATE TABLE notes (text TEXT NOT NULL);
                 INSERT INTO notes VALUES ('kept');",
            )
            .expect("a database with a row only in the log");
        // The writer stays open, as the browser's does, so the row is in the -wal file.
        let copied = snapshot_sqlite(&source, &destination).expect("the copy should work");
        writer
            .execute("INSERT INTO notes VALUES ('after')", [])
            .expect("another row");

        assert!(copied);
        let copy = Connection::open(&destination).expect("the copy");
        let kept: String = copy
            .query_row("SELECT text FROM notes", [], |row| row.get(0))
            .expect("the committed row is in the copy");
        assert_eq!(kept, "kept");
    }

    #[test]
    fn an_existing_destination_is_refused() {
        let dir = directory("exists");
        let source = dir.path().join("places.sqlite");
        Connection::open(&source).expect("the source database");
        let destination = dir.path().join("copy.sqlite");
        std::fs::write(&destination, b"mine").expect("a file");

        assert!(matches!(
            snapshot_sqlite(&source, &destination),
            Err(BackupError::DestinationExists { .. })
        ));
        assert_eq!(std::fs::read(&destination).expect("untouched"), b"mine");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_database_is_refused() {
        let dir = directory("symlink");
        let real = dir.path().join("real.sqlite");
        Connection::open(&real).expect("the source database");
        let link = dir.path().join("places.sqlite");
        std::os::unix::fs::symlink(&real, &link).expect("the link");

        assert!(matches!(
            snapshot_sqlite(&link, &dir.path().join("copy")),
            Err(BackupError::NotAFile { .. })
        ));
    }
}
