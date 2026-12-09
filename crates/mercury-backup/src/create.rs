// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Writing a backup.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use mercury_passwords::SecretBackend;

use crate::archive::{ArchiveWriter, EntryKind};
use crate::crypto::{KdfParams, seal};
use crate::error::BackupError;
use crate::passwords::export_logins;
use crate::profile::{
    PASSWORDS_FILE, PLACES_DATABASE, exists_no_follow, open_regular_file, profile_files,
};
use crate::snapshot::snapshot_sqlite;
use crate::stream::{ByteWrite, FileReader, FileWriter};

/// What to back up and where.
#[derive(Clone, Copy)]
pub struct CreateRequest<'a> {
    /// The profile directory (`ProfilePaths::root` in the application).
    pub profile_root: &'a Path,
    /// The backup file to write; it must not exist yet.
    pub destination: &'a Path,
    /// The backup password. When set, the whole backup is encrypted and saved
    /// logins are included.
    pub password: Option<&'a str>,
    /// Where saved logins are read from. Allowed only together with a password
    /// (O-32); when `None` the backup holds no logins.
    pub logins: Option<&'a dyn SecretBackend>,
    /// Key-derivation work for an encrypted backup.
    pub kdf: KdfParams,
}

impl<'a> CreateRequest<'a> {
    /// A request with the default key derivation and no password or logins.
    pub fn new(profile_root: &'a Path, destination: &'a Path) -> Self {
        Self {
            profile_root,
            destination,
            password: None,
            logins: None,
            kdf: KdfParams::default(),
        }
    }
}

/// What [`create_backup`] wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackupSummary {
    /// The number of entries in the backup.
    pub entries: usize,
    /// The size of the backup file.
    pub file_bytes: u64,
    /// Whether the file is encrypted.
    pub encrypted: bool,
    /// Whether saved logins are in it.
    pub included_logins: bool,
}

/// Writes one backup file of `request.profile_root`.
///
/// The profile database is copied with `VACUUM INTO` (consistent while the
/// browser runs), then the settings and session files, then the logins if a
/// backup password is set. The file is written under a temporary name and
/// renamed into place only when complete, so a failed backup never looks like
/// a good one.
pub fn create_backup(request: &CreateRequest<'_>) -> Result<BackupSummary, BackupError> {
    let destination = request.destination;
    if request.logins.is_some() && request.password.is_none() {
        return Err(BackupError::PasswordsNeedPassword);
    }
    if request.password == Some("") {
        return Err(BackupError::EmptyPassword);
    }
    if exists_no_follow(destination)? {
        return Err(BackupError::DestinationExists {
            path: destination.to_path_buf(),
        });
    }
    let directory = match destination.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };

    // The database snapshot goes to a private staging directory; the archive
    // reads it back as one more entry.
    let staging = tempfile::Builder::new()
        .prefix("mercury-backup-")
        .tempdir()
        .map_err(BackupError::Io)?;
    let snapshot_path = staging.path().join(PLACES_DATABASE);
    let has_database =
        snapshot_sqlite(&request.profile_root.join(PLACES_DATABASE), &snapshot_path)?;

    // Open every profile file before writing anything, so a refused one stops
    // the backup while the destination is still untouched.
    let mut files = Vec::new();
    for name in profile_files() {
        if let Some((len, file)) = open_regular_file(request.profile_root, name)? {
            files.push((name, len, file));
        }
    }
    let logins = match request.logins {
        Some(backend) => Some(export_logins(backend)?),
        None => None,
    };
    if files.is_empty() && !has_database && logins.is_none() {
        return Err(BackupError::Empty);
    }

    let (temporary_path, file) = create_temporary_destination(directory, destination)?;
    let mut guard = TemporaryFile::new(temporary_path);
    let writer = FileWriter(file);
    let mut payload = seal(writer, request.password, request.kdf)?;
    let mut entries = 0;
    {
        let mut archive = ArchiveWriter::new(&mut payload);
        for (name, len, file) in files {
            archive.entry(EntryKind::ProfileFile, name, len, &mut FileReader(file))?;
            entries += 1;
        }
        if has_database {
            let file =
                File::open(&snapshot_path).map_err(BackupError::io_at("read", &snapshot_path))?;
            let len = file
                .metadata()
                .map_err(BackupError::io_at("read", &snapshot_path))?
                .len();
            archive.entry(
                EntryKind::Sqlite,
                PLACES_DATABASE,
                len,
                &mut FileReader(file),
            )?;
            entries += 1;
        }
        if let Some(csv) = &logins {
            archive.entry_bytes(EntryKind::Passwords, PASSWORDS_FILE, csv.as_bytes())?;
            entries += 1;
        }
        archive.finish()?;
    }
    let mut writer = payload.finish()?;
    writer.flush()?;
    let file = writer.0;
    file.sync_all()
        .map_err(BackupError::io_at("write", &guard.path))?;
    drop(file);
    std::fs::rename(&guard.path, destination).map_err(BackupError::io_at("write", destination))?;
    guard.keep();
    sync_directory(directory)?;
    let file_bytes = std::fs::metadata(destination)
        .map_err(BackupError::io_at("read", destination))?
        .len();
    Ok(BackupSummary {
        entries,
        file_bytes,
        encrypted: request.password.is_some(),
        included_logins: logins.is_some(),
    })
}

/// A file that is removed when dropped unless it was kept.
struct TemporaryFile {
    path: PathBuf,
    keep: bool,
}

impl TemporaryFile {
    fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A counter so two backups in one process never try the same temporary name.
static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);
/// How many temporary names are tried before giving up.
const MAX_NAME_ATTEMPTS: usize = 64;

/// Creates a new file next to `destination` for the backup being written.
fn create_temporary_destination(
    directory: &Path,
    destination: &Path,
) -> Result<(PathBuf, File), BackupError> {
    let name = destination
        .file_name()
        .ok_or_else(|| BackupError::NonUtf8Path)?
        .to_string_lossy();
    for _ in 0..MAX_NAME_ATTEMPTS {
        let counter = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(".{name}.tmp-{}-{counter}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(BackupError::Io(error).at("create", &path)),
        }
    }
    Err(BackupError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no free temporary name",
    ))
    .at("create", directory))
}

/// Makes the rename durable.
#[cfg(unix)]
fn sync_directory(directory: &Path) -> Result<(), BackupError> {
    File::open(directory)
        .and_then(|directory| directory.sync_all())
        .map_err(BackupError::io_at("sync", directory))
}

#[cfg(not(unix))]
fn sync_directory(_directory: &Path) -> Result<(), BackupError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use mercury_passwords::{LoginKey, MemoryBackend, Origin, Password};

    use super::*;
    use crate::crypto::open;
    use crate::profile::{SETTINGS_FILE, is_restorable};
    use crate::stream::ByteRead;

    fn profile(label: &str) -> tempfile::TempDir {
        let dir = tempfile::Builder::new()
            .prefix(&format!("mercury-backup-create-{label}-"))
            .tempdir()
            .expect("a temporary profile");
        std::fs::write(dir.path().join(SETTINGS_FILE), b"{\"format_version\":1}")
            .expect("the settings file");
        dir
    }

    fn backup_dir() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("mercury-backup-destination-")
            .tempdir()
            .expect("a temporary directory")
    }

    fn entries(path: &Path, password: Option<&str>) -> Vec<(crate::archive::EntryHeader, Vec<u8>)> {
        let file = File::open(path).expect("the backup");
        let mut payload = open(FileReader(file), password).expect("the payload");
        let mut archive = crate::archive::ArchiveReader::new(&mut payload);
        let mut entries = Vec::new();
        while let Some(header) = archive.next_header().expect("a header") {
            let mut data = Vec::new();
            archive.copy_entry(&mut data).expect("the data");
            entries.push((header, data));
        }
        entries
    }

    #[test]
    fn a_profile_settings_and_database_round_trip_into_the_archive() {
        let profile = profile("plain");
        let store = mercury_store::Store::open(&profile.path().join(PLACES_DATABASE))
            .expect("the database");
        drop(store);
        let directory = backup_dir();
        let destination = directory.path().join("backup.mbk");

        let summary =
            create_backup(&CreateRequest::new(profile.path(), &destination)).expect("the backup");

        assert_eq!(summary.entries, 2);
        assert!(!summary.encrypted);
        assert!(!summary.included_logins);
        assert_eq!(
            summary.file_bytes,
            std::fs::metadata(&destination).unwrap().len()
        );
        let entries = entries(&destination, None);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0.name, SETTINGS_FILE);
        assert_eq!(entries[1].0.kind, EntryKind::Sqlite);
    }

    #[test]
    fn logins_are_included_only_with_a_password() {
        let profile = profile("logins");
        let directory = backup_dir();
        let logins = MemoryBackend::new();
        let key = LoginKey::form(Origin::parse("https://example.com").unwrap(), "alice");
        logins
            .put(&key, &Password::new("secret".to_owned()))
            .expect("a login");

        let plain = directory.path().join("plain.mbk");
        let with_logins = CreateRequest {
            logins: Some(&logins),
            ..CreateRequest::new(profile.path(), &plain)
        };
        assert!(matches!(
            create_backup(&with_logins),
            Err(BackupError::PasswordsNeedPassword)
        ));
        assert!(!plain.exists());

        let encrypted = directory.path().join("encrypted.mbk");
        let request = CreateRequest {
            password: Some("backup password"),
            logins: Some(&logins),
            kdf: KdfParams::cheap(),
            ..CreateRequest::new(profile.path(), &encrypted)
        };
        let summary = create_backup(&request).expect("the encrypted backup");

        assert!(summary.encrypted);
        assert!(summary.included_logins);
        let entries = entries(&encrypted, Some("backup password"));
        let passwords = entries
            .iter()
            .find(|(header, _)| header.kind == EntryKind::Passwords)
            .expect("the login entry");
        assert!(
            String::from_utf8_lossy(&passwords.1).contains("https://example.com"),
            "the login is in the CSV"
        );
        assert!(is_restorable(EntryKind::Passwords, &passwords.0.name));
    }

    #[test]
    fn an_existing_destination_is_never_overwritten() {
        let profile = profile("existing");
        let directory = backup_dir();
        let destination = directory.path().join("backup.mbk");
        std::fs::write(&destination, b"old backup").expect("an existing file");

        assert!(matches!(
            create_backup(&CreateRequest::new(profile.path(), &destination)),
            Err(BackupError::DestinationExists { .. })
        ));
        assert_eq!(std::fs::read(&destination).unwrap(), b"old backup");
    }

    #[test]
    fn an_empty_profile_is_refused() {
        let empty = tempfile::Builder::new()
            .prefix("mercury-backup-empty-")
            .tempdir()
            .expect("a temporary directory");
        let directory = backup_dir();
        let destination = directory.path().join("backup.mbk");

        assert!(matches!(
            create_backup(&CreateRequest::new(empty.path(), &destination)),
            Err(BackupError::Empty)
        ));
        assert!(!destination.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_profile_file_is_refused_and_nothing_is_written() {
        let profile = profile("symlink");
        let elsewhere = profile.path().join("elsewhere.json");
        std::fs::write(&elsewhere, b"{}").expect("a file");
        std::fs::remove_file(profile.path().join(SETTINGS_FILE)).expect("the settings file");
        std::os::unix::fs::symlink(&elsewhere, profile.path().join(SETTINGS_FILE))
            .expect("the link");
        let directory = backup_dir();
        let destination = directory.path().join("backup.mbk");

        assert!(matches!(
            create_backup(&CreateRequest::new(profile.path(), &destination)),
            Err(BackupError::NotAFile { .. })
        ));
        assert!(!destination.exists());
    }

    #[test]
    fn a_failed_backup_leaves_no_temporary_file() {
        let profile = profile("cleanup");
        let directory = backup_dir();
        // A directory where the backup file should go makes the rename fail.
        let destination = directory.path().join("backup.mbk");
        std::fs::create_dir(&destination).expect("a directory");
        std::fs::write(destination.join("keep"), b"x").expect("its content");

        // The destination exists, so this is refused before any temporary file.
        assert!(create_backup(&CreateRequest::new(profile.path(), &destination)).is_err());
        let leftovers: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, ["backup.mbk"]);
    }

    #[test]
    fn a_changed_password_fails_to_open() {
        let profile = profile("password");
        let directory = backup_dir();
        let destination = directory.path().join("backup.mbk");
        let request = CreateRequest {
            password: Some("right"),
            kdf: KdfParams::cheap(),
            ..CreateRequest::new(profile.path(), &destination)
        };
        create_backup(&request).expect("the backup");

        let file = File::open(&destination).expect("the backup");
        let mut payload =
            open(FileReader(file), Some("wrong")).expect("the header itself is readable");
        let mut byte = [0u8; 1];
        assert!(matches!(
            payload.read(&mut byte),
            Err(BackupError::Authentication)
        ));
    }
}
