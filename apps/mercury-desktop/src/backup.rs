// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Desktop encrypted profile backup, inspection, restore and schedule checks.
//!
//! Delegates file naming, Argon2id + AES-256-GCM sealing, SQLite `VACUUM INTO` snapshotting,
//! atomic archive creation, verification and restore directly to `mercury_backup`.

use std::path::Path;

#[allow(dead_code)]
pub(crate) use mercury_backup::BackupInfo;
use mercury_backup::{
    BackupError, CreateRequest, KdfParams, PasswordsRestore, RestoreRequest, backup_file_name,
    create_backup, is_due, restore_backup,
};
pub(crate) use mercury_backup::{BackupSummary, RestoreSummary};

/// Builds the default sortable `.mbk` backup filename for `now_unix_secs` (UTC).
///
/// Negative timestamps clamp to the Unix epoch (`19700101-000000`).
pub(crate) fn default_backup_filename(now_unix_secs: i64) -> String {
    let clamped_secs = u64::try_from(now_unix_secs.max(0)).unwrap_or(0);
    backup_file_name(clamped_secs.saturating_mul(1_000))
}

/// Creates an encrypted `.mbk` backup of `profile_root` at `destination` using `passphrase`.
///
/// The destination must not already exist, and `passphrase` must be non-empty.
pub(crate) fn create_encrypted_backup(
    profile_root: &Path,
    destination: &Path,
    passphrase: &str,
) -> Result<BackupSummary, String> {
    create_encrypted_backup_with_kdf(profile_root, destination, passphrase, KdfParams::default())
}

fn create_encrypted_backup_with_kdf(
    profile_root: &Path,
    destination: &Path,
    passphrase: &str,
    kdf: KdfParams,
) -> Result<BackupSummary, String> {
    if passphrase.is_empty() {
        return Err(BackupError::EmptyPassword.to_string());
    }
    let request = CreateRequest {
        password: Some(passphrase),
        kdf,
        ..CreateRequest::new(profile_root, destination)
    };
    create_backup(&request).map_err(|error| error.to_string())
}

/// Verifies an encrypted `.mbk` backup archive and lists its entries without writing to disk.
#[allow(dead_code)]
pub(crate) fn inspect_encrypted_backup(
    archive_path: &Path,
    passphrase: &str,
) -> Result<BackupInfo, String> {
    if passphrase.is_empty() {
        return Err(BackupError::EmptyPassword.to_string());
    }
    mercury_backup::inspect_backup(archive_path, Some(passphrase))
        .map_err(|error| error.to_string())
}

/// Restores an encrypted `.mbk` backup archive into a new or empty `target_root`.
pub(crate) fn restore_encrypted_backup(
    archive_path: &Path,
    target_root: &Path,
    passphrase: &str,
) -> Result<RestoreSummary, String> {
    if passphrase.is_empty() {
        return Err(BackupError::EmptyPassword.to_string());
    }
    let request = RestoreRequest {
        archive: archive_path,
        password: Some(passphrase),
        destination: target_root,
        passwords: PasswordsRestore::Skip,
    };
    restore_backup(&request).map_err(|error| error.to_string())
}

/// Returns whether a scheduled backup is due given the previous backup timestamp, current time
/// (both Unix seconds) and configured interval in days.
///
/// An interval of `0` disables scheduled backups. A backwards clock (`now_secs < last`) never
/// triggers a backup, matching `mercury_backup::is_due`.
pub(crate) fn is_scheduled_backup_due(
    last_backup_secs: Option<i64>,
    now_secs: i64,
    interval_days: u32,
) -> bool {
    if interval_days == 0 {
        return false;
    }
    let Some(last_secs) = last_backup_secs else {
        let now_ms = u64::try_from(now_secs.max(0))
            .unwrap_or(0)
            .saturating_mul(1_000);
        return is_due(None, now_ms);
    };
    if now_secs < last_secs {
        return false;
    }
    let elapsed_secs = now_secs.abs_diff(last_secs);
    // `elapsed >= interval_days * 1_day` iff `floor(elapsed / interval_days) >= 1_day`.
    let scaled_ms = u128::from(elapsed_secs).saturating_mul(1_000) / u128::from(interval_days);
    let scaled_ms = u64::try_from(scaled_ms).unwrap_or(u64::MAX);
    is_due(Some(0), scaled_ms)
}

#[cfg(test)]
mod tests {
    use mercury_backup::{PasswordsOutcome, is_backup_file_name};

    use super::*;

    fn seed_profile(dir: &Path) {
        std::fs::write(dir.join("settings.json"), br#"{"format_version":1}"#)
            .expect("settings.json");
        std::fs::write(dir.join("session.json"), br#"{"windows":[]}"#).expect("session.json");
        let store = mercury_store::Store::open(&dir.join("places.sqlite")).expect("places.sqlite");
        drop(store);
    }

    #[test]
    fn default_filename_uses_mercury_backup_naming() {
        assert_eq!(
            default_backup_filename(0),
            "mercury-backup-19700101-000000.mbk"
        );
        assert_eq!(
            default_backup_filename(-500),
            "mercury-backup-19700101-000000.mbk"
        );
        let name = default_backup_filename(1_796_832_000);
        assert_eq!(name, "mercury-backup-20261209-160000.mbk");
        assert!(is_backup_file_name(&name));
    }

    #[test]
    fn create_inspect_and_restore_round_trip() {
        let profile = tempfile::tempdir().expect("source profile");
        seed_profile(profile.path());
        let workspace = tempfile::tempdir().expect("workspace");
        let archive = workspace
            .path()
            .join(default_backup_filename(1_796_832_000));

        let summary = create_encrypted_backup_with_kdf(
            profile.path(),
            &archive,
            "correct horse battery staple",
            KdfParams::cheap(),
        )
        .expect("encrypted backup created");
        assert!(summary.encrypted);
        assert!(!summary.included_logins);
        assert_eq!(summary.entries, 3);
        assert!(summary.file_bytes > 0);

        let info = inspect_encrypted_backup(&archive, "correct horse battery staple")
            .expect("archive inspects");
        assert!(info.encrypted);
        assert_eq!(info.entries.len(), 3);

        let restored = workspace.path().join("restored-profile");
        let restore_summary =
            restore_encrypted_backup(&archive, &restored, "correct horse battery staple")
                .expect("archive restores");
        assert_eq!(restore_summary.entries, 3);
        assert_eq!(restore_summary.passwords, PasswordsOutcome::NotIncluded);
        assert_eq!(
            std::fs::read(restored.join("settings.json")).expect("restored settings"),
            br#"{"format_version":1}"#
        );
        assert_eq!(
            std::fs::read(restored.join("session.json")).expect("restored session"),
            br#"{"windows":[]}"#
        );
        mercury_store::Store::open(&restored.join("places.sqlite"))
            .expect("restored database opens cleanly");
    }

    #[test]
    fn default_kdf_create_and_restore_work_end_to_end() {
        let profile = tempfile::tempdir().expect("source profile");
        std::fs::write(
            profile.path().join("settings.json"),
            br#"{"format_version":1}"#,
        )
        .expect("settings.json");
        let workspace = tempfile::tempdir().expect("workspace");
        let archive = workspace.path().join("default-kdf.mbk");

        let summary = create_encrypted_backup(profile.path(), &archive, "strong-passphrase")
            .expect("backup with default KDF");
        assert!(summary.encrypted);
        assert_eq!(summary.entries, 1);

        let restored = workspace.path().join("restored");
        let restored_summary = restore_encrypted_backup(&archive, &restored, "strong-passphrase")
            .expect("restore with default KDF");
        assert_eq!(restored_summary.entries, 1);
    }

    #[test]
    fn wrong_and_empty_passphrases_are_rejected() {
        let profile = tempfile::tempdir().expect("source profile");
        seed_profile(profile.path());
        let workspace = tempfile::tempdir().expect("workspace");
        let archive = workspace.path().join("secret.mbk");

        assert!(
            create_encrypted_backup_with_kdf(profile.path(), &archive, "", KdfParams::cheap())
                .is_err()
        );
        assert!(!archive.exists());

        create_encrypted_backup_with_kdf(
            profile.path(),
            &archive,
            "right-passphrase",
            KdfParams::cheap(),
        )
        .expect("backup created");

        assert!(inspect_encrypted_backup(&archive, "wrong-passphrase").is_err());
        assert!(inspect_encrypted_backup(&archive, "").is_err());

        let target = workspace.path().join("failed-restore");
        std::fs::create_dir(&target).expect("empty restore dir");
        assert!(restore_encrypted_backup(&archive, &target, "wrong-passphrase").is_err());
        assert!(restore_encrypted_backup(&archive, &target, "").is_err());
        assert_eq!(
            std::fs::read_dir(&target).expect("target dir").count(),
            0,
            "a failed restore must leave the destination empty"
        );
    }

    #[test]
    fn schedule_due_calculation_handles_intervals_and_clock_skew() {
        const DAY: i64 = 86_400;
        let last = 1_796_832_000;

        // Disabled schedule never fires.
        assert!(!is_scheduled_backup_due(None, last, 0));
        assert!(!is_scheduled_backup_due(Some(0), last, 0));

        // First backup is always due when enabled.
        assert!(is_scheduled_backup_due(None, 0, 1));
        assert!(is_scheduled_backup_due(None, last, 7));

        // Daily interval.
        assert!(!is_scheduled_backup_due(Some(last), last, 1));
        assert!(!is_scheduled_backup_due(Some(last), last + DAY - 1, 1));
        assert!(is_scheduled_backup_due(Some(last), last + DAY, 1));
        assert!(is_scheduled_backup_due(Some(last), last + 3 * DAY, 1));

        // Weekly interval.
        assert!(!is_scheduled_backup_due(Some(last), last + 7 * DAY - 1, 7));
        assert!(is_scheduled_backup_due(Some(last), last + 7 * DAY, 7));
        assert!(is_scheduled_backup_due(Some(last), last + 10 * DAY, 7));

        // Backwards clock never triggers a backup.
        assert!(!is_scheduled_backup_due(Some(last), last - 1, 1));
        assert!(!is_scheduled_backup_due(Some(last), last - DAY, 7));
    }
}
