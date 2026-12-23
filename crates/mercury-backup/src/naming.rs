// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Backup file names: one per moment, sortable as text.

/// What every backup file name starts with.
pub const BACKUP_FILE_PREFIX: &str = "mercury-backup-";
/// What every backup file name ends with.
pub const BACKUP_FILE_SUFFIX: &str = ".mbk";

/// The length of a day in milliseconds.
pub(crate) const MILLISECONDS_PER_DAY: u64 = 86_400_000;

/// The name of the backup taken at `now_ms` (milliseconds since the Unix epoch, UTC):
/// `mercury-backup-YYYYMMDD-HHMMSS.mbk`.
///
/// Fixed-width and zero-padded, so sorting names sorts them by time.
pub fn backup_file_name(now_ms: u64) -> String {
    let days = (now_ms / MILLISECONDS_PER_DAY) as i64;
    let seconds = (now_ms % MILLISECONDS_PER_DAY) / 1000;
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
    format!(
        "{BACKUP_FILE_PREFIX}{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}{BACKUP_FILE_SUFFIX}"
    )
}

/// Whether `name` is exactly a name [`backup_file_name`] can produce.
pub fn is_backup_file_name(name: &str) -> bool {
    let Some(stamp) = name
        .strip_prefix(BACKUP_FILE_PREFIX)
        .and_then(|rest| rest.strip_suffix(BACKUP_FILE_SUFFIX))
    else {
        return false;
    };
    let bytes = stamp.as_bytes();
    bytes.len() == 15
        && bytes[8] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 8 || byte.is_ascii_digit())
}

/// The civil date of a day count since 1970-01-01, as (year, month, day).
///
/// Howard Hinnant's `civil_from_days`, using the 400-year cycle of the proleptic
/// Gregorian calendar; exact for every `i64` day count.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_position = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_position + 2) / 5 + 1) as u32;
    let month = if month_position < 10 {
        month_position + 3
    } else {
        month_position - 9
    } as u32;
    (year + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_epoch_is_the_first_possible_name() {
        assert_eq!(backup_file_name(0), "mercury-backup-19700101-000000.mbk");
    }

    #[test]
    fn known_dates_are_converted() {
        for (seconds, expected) in [
            (1_709_164_800, "mercury-backup-20240229-000000.mbk"),
            (951_868_800, "mercury-backup-20000301-000000.mbk"),
            (4_102_444_800, "mercury-backup-21000101-000000.mbk"),
            (1_796_832_000, "mercury-backup-20261209-160000.mbk"),
        ] {
            assert_eq!(backup_file_name(seconds * 1000), expected);
        }
    }

    #[test]
    fn the_time_of_day_is_converted() {
        // 2026-12-09T16:00:00Z plus 17:38:07 is the session time, 1 h later than the local one.
        let seconds = 1_796_832_000 + 3600 + 38 * 60 + 7;
        assert_eq!(
            backup_file_name(seconds * 1000),
            "mercury-backup-20261209-173807.mbk"
        );
    }

    #[test]
    fn a_leap_day_after_a_century_that_is_not_leap_exists() {
        // 1900 is not a leap year, 2000 is.
        assert_eq!(civil_from_days(-25_567), (1900, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn only_exact_names_are_recognised() {
        assert!(is_backup_file_name("mercury-backup-20261209-173807.mbk"));
        for name in [
            "mercury-backup-20261209-173807.mbk.part",
            "mercury-backup-2026129-173807.mbk",
            "mercury-backup-20261209-17380.mbk",
            "mercury-backup-20261209_173807.mbk",
            "mercury-backup-20261209-173807.MBK",
            "other-20261209-173807.mbk",
            "mercury-backup-.mbk",
        ] {
            assert!(!is_backup_file_name(name), "{name}");
        }
    }
}
