// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Reading a backup, listing it, and restoring it into a fresh directory.

use std::fs::File;
use std::path::{Path, PathBuf};

use mercury_passwords::SecretBackend;
use zeroize::Zeroizing;

use crate::archive::{ArchiveReader, EntryKind};
use crate::crypto::open;
use crate::error::BackupError;
use crate::limits::MAX_PASSWORDS_BYTES;
use crate::passwords::import_logins;
use crate::profile::{
    create_private_directory, create_private_file, exists_no_follow, is_empty_directory,
    is_real_directory, is_restorable,
};
use crate::stream::{ByteWrite, FileReader, FileWriter};

/// What to do with saved logins in the backup being restored.
#[derive(Clone, Copy, Default)]
pub enum PasswordsRestore<'a> {
    /// Leave them in the backup; they are not restored.
    #[default]
    Skip,
    /// Save them into this backend (the Keychain in the browser).
    Into(&'a dyn SecretBackend),
}

/// Where a backup is restored from and to.
pub struct RestoreRequest<'a> {
    /// The backup file.
    pub archive: &'a Path,
    /// Its password, if it is encrypted.
    pub password: Option<&'a str>,
    /// An empty or absent directory to restore into; never the running profile.
    pub destination: &'a Path,
    /// What to do with saved logins.
    pub passwords: PasswordsRestore<'a>,
}

/// What [`restore_backup`] did with the saved logins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordsOutcome {
    /// The backup holds no logins.
    NotIncluded,
    /// The backup holds logins and they were not restored.
    Skipped,
    /// Logins were saved into the backend.
    Imported {
        /// How many were saved.
        imported: usize,
        /// How many rows the reader refused.
        skipped: usize,
    },
}

/// What [`restore_backup`] restored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreSummary {
    /// The number of files written.
    pub entries: usize,
    /// What happened to the saved logins.
    pub passwords: PasswordsOutcome,
}

/// Restores one backup into `request.destination`.
///
/// The destination must be a new or empty directory: a restore never mixes with
/// a profile that holds data (the application applies it before opening the
/// profile). Every entry is checked against the names this crate writes before
/// anything is written. On failure the files written so far are removed.
pub fn restore_backup(request: &RestoreRequest<'_>) -> Result<RestoreSummary, BackupError> {
    prepare_destination(request.destination)?;
    let mut written: Vec<PathBuf> = Vec::new();
    let result = restore_into(request, &mut written);
    if result.is_err() {
        for path in written {
            let _ = std::fs::remove_file(path);
        }
    }
    result
}

fn restore_into(
    request: &RestoreRequest<'_>,
    written: &mut Vec<PathBuf>,
) -> Result<RestoreSummary, BackupError> {
    let file = File::open(request.archive).map_err(BackupError::io_at("open", request.archive))?;
    let mut payload = open(FileReader(file), request.password)?;
    let mut archive = ArchiveReader::new(&mut payload);
    let mut entries = 0;
    let mut passwords = PasswordsOutcome::NotIncluded;
    while let Some(header) = archive.next_header()? {
        if !is_restorable(header.kind, &header.name) {
            return Err(BackupError::UnsafeEntryName(header.name));
        }
        match header.kind {
            EntryKind::ProfileFile | EntryKind::Sqlite => {
                let path = request.destination.join(&header.name);
                let file = create_private_file(&path)?;
                written.push(path.clone());
                let mut out = FileWriter(file);
                archive.copy_entry(&mut out)?;
                out.flush()?;
                out.0
                    .sync_all()
                    .map_err(BackupError::io_at("write", &path))?;
                entries += 1;
            }
            EntryKind::Passwords => {
                if header.len > MAX_PASSWORDS_BYTES {
                    return Err(BackupError::EntryTooLarge);
                }
                match request.passwords {
                    PasswordsRestore::Skip => {
                        archive.discard_entry()?;
                        passwords = PasswordsOutcome::Skipped;
                    }
                    PasswordsRestore::Into(backend) => {
                        let mut csv = Zeroizing::new(Vec::with_capacity(header.len as usize));
                        archive.copy_entry(&mut csv)?;
                        let text = std::str::from_utf8(&csv)
                            .map_err(|_| BackupError::Damaged("the login file is not UTF-8"))?;
                        let imported = import_logins(text, backend)?;
                        passwords = PasswordsOutcome::Imported {
                            imported: imported.imported,
                            skipped: imported.skipped.len(),
                        };
                    }
                }
            }
        }
    }
    if entries == 0 && passwords == PasswordsOutcome::NotIncluded {
        return Err(BackupError::Empty);
    }
    Ok(RestoreSummary { entries, passwords })
}

/// A backup as it is, without restoring it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupInfo {
    /// Whether the file is encrypted.
    pub encrypted: bool,
    /// The entries, in order.
    pub entries: Vec<EntryInfo>,
}

/// One entry of a backup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryInfo {
    /// What it holds.
    pub kind: EntryKind,
    /// Its file name in the profile.
    pub name: String,
    /// Its size in bytes.
    pub bytes: u64,
}

/// Reads a backup's header and entries, verifying everything, without writing anything.
///
/// An encrypted backup needs its password.
pub fn inspect_backup(archive: &Path, password: Option<&str>) -> Result<BackupInfo, BackupError> {
    let file = File::open(archive).map_err(BackupError::io_at("open", archive))?;
    let mut payload = open(FileReader(file), password)?;
    let encrypted = matches!(&payload, crate::crypto::PayloadReader::Encrypted(_));
    let mut reader = ArchiveReader::new(&mut payload);
    let mut entries = Vec::new();
    while let Some(header) = reader.next_header()? {
        reader.discard_entry()?;
        entries.push(EntryInfo {
            kind: header.kind,
            name: header.name,
            bytes: header.len,
        });
    }
    Ok(BackupInfo { encrypted, entries })
}

/// Makes sure `destination` is a directory nothing else lives in.
fn prepare_destination(destination: &Path) -> Result<(), BackupError> {
    if exists_no_follow(destination)? {
        if !is_real_directory(destination)? {
            return Err(BackupError::NotAFile {
                path: destination.to_path_buf(),
            });
        }
        if !is_empty_directory(destination)? {
            return Err(BackupError::DestinationNotEmpty {
                path: destination.to_path_buf(),
            });
        }
    } else {
        create_private_directory(destination)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use mercury_passwords::{LoginKey, MemoryBackend, Origin, Password};

    use super::*;
    use crate::create::{BackupSummary, CreateRequest, create_backup};
    use crate::crypto::KdfParams;
    use crate::profile::{PASSWORDS_FILE, PLACES_DATABASE, SETTINGS_FILE};

    fn profile(label: &str) -> tempfile::TempDir {
        let dir = tempfile::Builder::new()
            .prefix(&format!("mercury-backup-restore-{label}-"))
            .tempdir()
            .expect("a temporary profile");
        std::fs::write(dir.path().join(SETTINGS_FILE), b"{\"format_version\":1}")
            .expect("the settings file");
        mercury_store::Store::open(&dir.path().join(PLACES_DATABASE)).expect("the database");
        dir
    }

    fn workspace() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("mercury-backup-workspace-")
            .tempdir()
            .expect("a temporary directory")
    }

    fn a_backup(profile: &Path, destination: &Path, password: Option<&str>) -> BackupSummary {
        let request = CreateRequest {
            password,
            kdf: KdfParams::cheap(),
            ..CreateRequest::new(profile, destination)
        };
        create_backup(&request).expect("the backup")
    }

    #[test]
    fn a_backup_inspects_and_restores() {
        let profile = profile("roundtrip");
        let workspace = workspace();
        let archive = workspace.path().join("backup.mbk");
        a_backup(profile.path(), &archive, Some("password"));
        let destination = workspace.path().join("restored");

        let info = inspect_backup(&archive, Some("password")).expect("the inspection");
        let summary = restore_backup(&RestoreRequest {
            archive: &archive,
            password: Some("password"),
            destination: &destination,
            passwords: PasswordsRestore::Skip,
        })
        .expect("the restore");

        assert!(info.encrypted);
        assert_eq!(info.entries.len(), 2);
        assert_eq!(summary.entries, 2);
        assert_eq!(summary.passwords, PasswordsOutcome::NotIncluded);
        assert_eq!(
            std::fs::read(destination.join(SETTINGS_FILE)).unwrap(),
            b"{\"format_version\":1}"
        );
        mercury_store::Store::open(&destination.join(PLACES_DATABASE))
            .expect("the restored database opens");
    }

    #[test]
    fn passwords_are_restored_only_when_asked() {
        let profile = profile("passwords");
        let source = MemoryBackend::new();
        let key = LoginKey::form(Origin::parse("https://example.com").unwrap(), "alice");
        source
            .put(&key, &Password::new("secret".to_owned()))
            .expect("a login");
        let workspace = workspace();
        let archive = workspace.path().join("backup.mbk");
        let request = CreateRequest {
            password: Some("password"),
            logins: Some(&source),
            kdf: KdfParams::cheap(),
            ..CreateRequest::new(profile.path(), &archive)
        };
        create_backup(&request).expect("the backup");

        let skipped_destination = workspace.path().join("skipped");
        let skipped = restore_backup(&RestoreRequest {
            archive: &archive,
            password: Some("password"),
            destination: &skipped_destination,
            passwords: PasswordsRestore::Skip,
        })
        .expect("the restore");
        assert_eq!(skipped.passwords, PasswordsOutcome::Skipped);
        assert!(!skipped_destination.join(PASSWORDS_FILE).exists());

        let target = MemoryBackend::new();
        let restored_destination = workspace.path().join("restored");
        let restored = restore_backup(&RestoreRequest {
            archive: &archive,
            password: Some("password"),
            destination: &restored_destination,
            passwords: PasswordsRestore::Into(&target),
        })
        .expect("the restore");
        assert_eq!(
            restored.passwords,
            PasswordsOutcome::Imported {
                imported: 1,
                skipped: 0
            }
        );
        assert_eq!(target.list().expect("the restored login").len(), 1);
    }

    #[test]
    fn a_wrong_password_restores_nothing() {
        let profile = profile("wrong");
        let workspace = workspace();
        let archive = workspace.path().join("backup.mbk");
        a_backup(profile.path(), &archive, Some("password"));
        let destination = workspace.path().join("restored");
        std::fs::create_dir(&destination).expect("the empty destination");

        assert!(matches!(
            restore_backup(&RestoreRequest {
                archive: &archive,
                password: Some("wrong"),
                destination: &destination,
                passwords: PasswordsRestore::Skip,
            }),
            Err(BackupError::Authentication)
        ));
        assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 0);
    }

    #[test]
    fn a_non_empty_destination_is_refused() {
        let profile = profile("nonempty");
        let workspace = workspace();
        let archive = workspace.path().join("backup.mbk");
        a_backup(profile.path(), &archive, None);
        let destination = workspace.path().join("restored");
        std::fs::create_dir(&destination).unwrap();
        std::fs::write(destination.join("mine"), b"x").unwrap();

        assert!(matches!(
            restore_backup(&RestoreRequest {
                archive: &archive,
                password: None,
                destination: &destination,
                passwords: PasswordsRestore::Skip,
            }),
            Err(BackupError::DestinationNotEmpty { .. })
        ));
        assert_eq!(std::fs::read(destination.join("mine")).unwrap(), b"x");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_destination_is_refused() {
        let profile = profile("symlink-destination");
        let workspace = workspace();
        let archive = workspace.path().join("backup.mbk");
        a_backup(profile.path(), &archive, None);
        let elsewhere = workspace.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let destination = workspace.path().join("link");
        std::os::unix::fs::symlink(&elsewhere, &destination).unwrap();

        assert!(matches!(
            restore_backup(&RestoreRequest {
                archive: &archive,
                password: None,
                destination: &destination,
                passwords: PasswordsRestore::Skip,
            }),
            Err(BackupError::NotAFile { .. })
        ));
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
    }

    #[test]
    fn an_entry_this_version_does_not_write_is_refused_before_it_is_written() {
        // A backup made by hand with a name that is not one of the profile's files.
        let workspace = workspace();
        let archive = workspace.path().join("crafted.mbk");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut payload =
                crate::crypto::seal(FileWriter(file), None, KdfParams::cheap()).unwrap();
            let mut writer = crate::archive::ArchiveWriter::new(&mut payload);
            writer
                .entry_bytes(EntryKind::ProfileFile, "../escape", b"x")
                .unwrap();
            writer.finish().unwrap();
            payload.finish().unwrap();
        }
        let destination = workspace.path().join("restored");

        assert!(matches!(
            restore_backup(&RestoreRequest {
                archive: &archive,
                password: None,
                destination: &destination,
                passwords: PasswordsRestore::Skip,
            }),
            Err(BackupError::UnsafeEntryName(name)) if name == "../escape"
        ));
        assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 0);
    }
}
