// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Crash reports kept in the profile for the next start, and nothing sent anywhere (MH67).
//!
//! A report is a small text file in `<profile>/crash-reports/`, named `<time ms>-<pid>.txt`:
//! a header the next start reads back (`kind`, `time`, `pid`) and then the details the crashing
//! process wrote (message, thread, place, backtrace). The directory is private, holds at most
//! [`MAX_CRASH_REPORTS`] reports (a new one removes the oldest), and a report is never more
//! than [`MAX_CRASH_REPORT_BYTES`]. Nothing here reads the clock or generates a random value:
//! the caller gives the time, and the name is the time and the process id.
//!
//! [`CrashReports::write`] is for contexts where allocating is safe (the panic hook);
//! [`CrashReports::open_raw`] is for the signal handler, where it is already documented as
//! best effort: it opens the file in place, without the atomic rename, and returns a writer that
//! stops at [`MAX_CRASH_REPORT_BYTES`] without allocating. The oldest reports are pruned when
//! the saved ones are listed at start-up as well as after every report written by
//! [`CrashReports::write`], so a crash loop cannot grow the directory without limit.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read as _, Write};
use std::path::{Path, PathBuf};

use crate::atomic::write_private_atomic;

/// The directory under the profile root.
pub const CRASH_REPORTS_DIR: &str = "crash-reports";
/// How many reports are kept; a new one removes the oldest.
pub const MAX_CRASH_REPORTS: usize = 10;
/// A longer report is cut here.
pub const MAX_CRASH_REPORT_BYTES: usize = 256 * 1024;
/// What the file name ends with.
const REPORT_SUFFIX: &str = ".txt";
/// The first line of every report.
const REPORT_FIRST_LINE: &str = "Mercury Browser crash report";

/// What ended the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrashKind {
    /// A Rust panic (the panic hook).
    Panic,
    /// A fatal signal (the crash handler).
    Signal,
}

impl CrashKind {
    /// The word the header stores.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Panic => "panic",
            Self::Signal => "signal",
        }
    }

    /// Reads back [`CrashKind::as_str`].
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "panic" => Some(Self::Panic),
            "signal" => Some(Self::Signal),
            _ => None,
        }
    }
}

/// One report found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashReport {
    path: PathBuf,
    time_ms: i64,
    kind: CrashKind,
}

impl CrashReport {
    /// Where it is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// When the crashed run wrote it.
    pub fn time_ms(&self) -> i64 {
        self.time_ms
    }

    /// What ended that run.
    pub fn kind(&self) -> CrashKind {
        self.kind
    }
}

/// The reports of one profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashReports {
    dir: PathBuf,
}

impl CrashReports {
    /// The reports of the profile at `profile_dir`; touches no disk.
    pub fn new(profile_dir: &Path) -> Self {
        Self {
            dir: profile_dir.join(CRASH_REPORTS_DIR),
        }
    }

    /// The directory the reports are in.
    pub fn directory(&self) -> &Path {
        &self.dir
    }

    /// Makes the directory private, if it is not there yet. Called before a crash, so that the
    /// signal handler only opens a file.
    pub fn prepare(&self) -> io::Result<()> {
        ensure_directory(&self.dir)
    }

    /// Writes one report and returns its path. The text is cut at [`MAX_CRASH_REPORT_BYTES`]
    /// (header included) and the oldest reports go beyond [`MAX_CRASH_REPORTS`]. Written like
    /// the other profile files (private, atomic), so a half-written report is never listed.
    pub fn write(
        &self,
        now_ms: i64,
        pid: u32,
        kind: CrashKind,
        details: &str,
    ) -> io::Result<PathBuf> {
        self.prepare()?;
        let path = self.path_for(now_ms, pid);
        let text = self.text(now_ms, pid, kind, details);
        write_private_atomic(&path, text.as_bytes())?;
        let _ = self.prune(MAX_CRASH_REPORTS);
        Ok(path)
    }

    /// Opens a report for writing in place (no temporary, no rename) and writes its header.
    /// For the signal handler: the process is dying, so the file is left as it is when the
    /// write is cut short. Best effort, like the rest of that handler. The returned writer
    /// stops at [`MAX_CRASH_REPORT_BYTES`] (header included) and never allocates.
    pub fn open_raw(&self, now_ms: i64, pid: u32, kind: CrashKind) -> io::Result<RawReport> {
        self.prepare()?;
        let path = self.path_for(now_ms, pid);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        let header = self.header(now_ms, pid, kind);
        file.write_all(header.as_bytes())?;
        Ok(RawReport {
            file,
            remaining: MAX_CRASH_REPORT_BYTES.saturating_sub(header.len()),
        })
    }

    /// The reports on disk, newest first. A file that is not a report (another name, a
    /// directory, a link, an unreadable or malformed file) is skipped, never an error.
    ///
    /// Prunes beyond [`MAX_CRASH_REPORTS`] first: a signal report is written after the
    /// start-up prune, so this keeps a crash loop from growing the directory across runs.
    pub fn pending(&self) -> Vec<CrashReport> {
        let _ = self.prune(MAX_CRASH_REPORTS);
        self.named_reports()
            .into_iter()
            .filter_map(|(time_ms, path)| {
                let kind = read_header(&path)?.kind;
                Some(CrashReport {
                    path,
                    time_ms,
                    kind,
                })
            })
            .collect()
    }

    /// Removes one report.
    pub fn discard(&self, report: &CrashReport) -> io::Result<()> {
        fs::remove_file(&report.path)
    }

    /// Removes every report; returns how many there were. The directory stays.
    pub fn discard_all(&self) -> io::Result<usize> {
        let mut removed = 0;
        for report in self.pending() {
            match fs::remove_file(&report.path) {
                Ok(()) => removed += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(removed)
    }

    /// Keeps the `keep` newest reports and removes the rest; returns how many went.
    pub fn prune(&self, keep: usize) -> io::Result<usize> {
        let mut removed = 0;
        for (_, path) in self.named_reports().into_iter().skip(keep) {
            match fs::remove_file(&path) {
                Ok(()) => removed += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(removed)
    }

    /// `<dir>/<ms>-<pid>.txt`.
    fn path_for(&self, now_ms: i64, pid: u32) -> PathBuf {
        self.dir.join(format!("{now_ms}-{pid}{REPORT_SUFFIX}"))
    }

    /// The header the next start reads back, then the details.
    fn text(&self, now_ms: i64, pid: u32, kind: CrashKind, details: &str) -> String {
        let mut text = self.header(now_ms, pid, kind);
        text.push_str(details);
        if !text.ends_with('\n') {
            text.push('\n');
        }
        cut(&text, MAX_CRASH_REPORT_BYTES)
    }

    fn header(&self, now_ms: i64, pid: u32, kind: CrashKind) -> String {
        format!(
            "{REPORT_FIRST_LINE}\nkind: {}\ntime: {now_ms}\npid: {pid}\n\n",
            kind.as_str()
        )
    }

    /// The reports on disk by time, newest first, as their names say.
    fn named_reports(&self) -> Vec<(i64, PathBuf)> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut reports: Vec<(i64, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let (time_ms, _) = parse_report_name(&name.to_string_lossy())?;
                // `DirEntry::metadata` does not follow a link: one is not a report.
                let metadata = entry.metadata().ok()?;
                metadata.is_file().then(|| (time_ms, entry.path()))
            })
            .collect();
        reports.sort_by_key(|(time_ms, _)| std::cmp::Reverse(*time_ms));
        reports
    }
}

/// The writer of an in-place report from [`CrashReports::open_raw`]: at most
/// [`MAX_CRASH_REPORT_BYTES`] in all, header included. It counts down a byte budget and never
/// allocates, so the signal handler can keep writing into it.
pub struct RawReport {
    file: File,
    remaining: usize,
}

impl Write for RawReport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            // Consume the rest without writing, so `write_all` stops instead of failing.
            return Ok(buf.len());
        }
        let take = buf.len().min(self.remaining);
        let written = self.file.write(&buf[..take])?;
        self.remaining -= written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// The time and process id in `<ms>-<pid>.txt`, or `None` for any other name.
fn parse_report_name(name: &str) -> Option<(i64, u32)> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let inner = name.strip_suffix(REPORT_SUFFIX)?;
    let (time, pid) = inner.split_once('-')?;
    if !digits(time) || !digits(pid) {
        return None;
    }
    Some((time.parse().ok()?, pid.parse().ok()?))
}

/// What a report's header says.
struct Header {
    kind: CrashKind,
}

/// Reads at most [`MAX_CRASH_REPORT_BYTES`] of a report and its header; `None` if it is not a
/// report with a header this version understands.
fn read_header(path: &Path) -> Option<Header> {
    let file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_CRASH_REPORT_BYTES as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.lines();
    if lines.next()? != REPORT_FIRST_LINE {
        return None;
    }
    let mut kind = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("kind: ") {
            kind = CrashKind::parse(value);
        }
    }
    Some(Header { kind: kind? })
}

/// `text` cut at `limit` bytes on a character boundary.
fn cut(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Makes `dir` exist and private (0700 on Unix), refusing a link or a non-directory. An
/// existing directory is tightened if it is open to others; one this user cannot change (or
/// that is not private to them) is an error.
fn ensure_directory(dir: &Path) -> io::Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.is_dir() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                if metadata.permissions().mode() & 0o077 != 0 {
                    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
                }
            }
            Ok(())
        }
        Ok(_) => Err(io::Error::other(format!(
            "{} is not a directory",
            dir.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new().recursive(true).create(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reports(dir: &Path) -> CrashReports {
        CrashReports::new(dir)
    }

    fn write(reports: &CrashReports, now_ms: i64, details: &str) -> PathBuf {
        reports
            .write(now_ms, 4242, CrashKind::Panic, details)
            .unwrap()
    }

    #[test]
    fn a_written_report_is_listed_newest_first_with_its_kind_and_time() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        write(&reports, 1000, "first");
        reports.write(3000, 7, CrashKind::Signal, "third").unwrap();
        write(&reports, 2000, "second");

        let pending = reports.pending();

        assert_eq!(
            pending.iter().map(CrashReport::time_ms).collect::<Vec<_>>(),
            [3000, 2000, 1000]
        );
        assert_eq!(pending[0].kind(), CrashKind::Signal);
        assert_eq!(pending[1].kind(), CrashKind::Panic);
        assert_eq!(pending[0].path(), reports.directory().join("3000-7.txt"));
    }

    #[test]
    fn the_file_holds_a_header_the_next_start_reads_back_and_then_the_details() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &reports(dir.path()),
            1700,
            "thread \"main\" panicked\nat src/x.rs:1",
        );

        let text = fs::read_to_string(&path).unwrap();

        assert_eq!(
            text,
            "Mercury Browser crash report\nkind: panic\ntime: 1700\npid: 4242\n\n\
             thread \"main\" panicked\nat src/x.rs:1\n"
        );
    }

    #[test]
    fn a_long_report_is_cut_at_the_cap_on_a_character_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        // "é" is two bytes: a cut at an odd offset would split one.
        let details = format!("start{}", "é".repeat(MAX_CRASH_REPORT_BYTES));
        let path = write(&reports, 1, &details);

        let text = fs::read_to_string(&path).unwrap();

        assert!(text.len() <= MAX_CRASH_REPORT_BYTES);
        assert!(
            text.len() >= MAX_CRASH_REPORT_BYTES - 1,
            "cut at the cap, not far below it: {}",
            text.len()
        );
        assert!(text.starts_with("Mercury Browser crash report\n"));
        assert!(text.ends_with('é'), "never in the middle of a character");
    }

    #[test]
    fn at_most_ten_reports_are_kept_and_the_oldest_goes() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        for n in 0..(MAX_CRASH_REPORTS as i64 + 3) {
            write(&reports, n, "details");
        }

        let pending = reports.pending();

        assert_eq!(pending.len(), MAX_CRASH_REPORTS);
        assert_eq!(pending[0].time_ms(), MAX_CRASH_REPORTS as i64 + 2);
        assert_eq!(pending[MAX_CRASH_REPORTS - 1].time_ms(), 3);
    }

    #[test]
    fn discarding_one_keeps_the_others_and_discarding_all_empties_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        write(&reports, 1, "a");
        write(&reports, 2, "b");
        write(&reports, 3, "c");

        reports.discard(&reports.pending()[1]).unwrap();

        assert_eq!(
            reports
                .pending()
                .iter()
                .map(CrashReport::time_ms)
                .collect::<Vec<_>>(),
            [3, 1]
        );
        assert_eq!(reports.discard_all().unwrap(), 2);
        assert!(reports.pending().is_empty());
        assert!(reports.directory().is_dir(), "the directory stays");
        assert_eq!(reports.discard_all().unwrap(), 0);
    }

    #[test]
    fn a_file_that_is_not_a_report_is_ignored_and_never_read() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        write(&reports, 5, "real");
        let crash_dir = reports.directory();
        fs::write(crash_dir.join("notes.txt"), "not a report").unwrap();
        fs::write(crash_dir.join("12-34.log"), "wrong suffix").unwrap();
        fs::write(crash_dir.join(".12-34.txt.tmp"), "temporary").unwrap();
        fs::write(crash_dir.join("x-34.txt"), "not a time").unwrap();
        fs::create_dir(crash_dir.join("6-34.txt")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(crash_dir.join("notes.txt"), crash_dir.join("7-34.txt"))
            .unwrap();

        let pending = reports.pending();

        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].time_ms(), 5);
        // Pruning counts only reports: the others are not its to remove.
        assert_eq!(reports.prune(0).unwrap(), 1);
        assert!(crash_dir.join("notes.txt").exists());
        assert!(crash_dir.join("x-34.txt").exists());
    }

    #[test]
    fn a_report_with_a_bad_header_is_skipped_and_never_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        write(&reports, 5, "real");
        let crash_dir = reports.directory();
        fs::write(crash_dir.join("1-1.txt"), "").unwrap();
        fs::write(crash_dir.join("2-1.txt"), "garbage\nkind: panic\n").unwrap();
        fs::write(
            crash_dir.join("3-1.txt"),
            "Mercury Browser crash report\nkind: ?\n",
        )
        .unwrap();
        fs::write(crash_dir.join("4-1.txt"), "Mercury Browser crash report\n").unwrap();

        let pending = reports.pending();

        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].time_ms(), 5);
    }

    #[test]
    fn no_directory_means_no_reports_and_a_write_into_a_missing_profile_fails() {
        let missing = Path::new("/nonexistent-mercury-profile-for-a-test");
        let reports = reports(missing);

        assert!(reports.pending().is_empty());
        assert_eq!(reports.discard_all().unwrap(), 0);
        assert!(reports.write(1, 2, CrashKind::Panic, "x").is_err());
        assert!(reports.open_raw(1, 2, CrashKind::Signal).is_err());
    }

    #[test]
    fn a_link_where_the_report_directory_should_be_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let profile = dir.path().join("profile");
        fs::create_dir(&profile).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, profile.join(CRASH_REPORTS_DIR)).unwrap();

        #[cfg(unix)]
        assert!(reports(&profile).prepare().is_err());
    }

    #[test]
    fn the_raw_report_is_written_in_place_with_the_header_and_never_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());

        let mut file = reports.open_raw(9, 3, CrashKind::Signal).unwrap();
        file.write_all(b"signal 11").unwrap();
        drop(file);

        let text = fs::read_to_string(reports.directory().join("9-3.txt")).unwrap();
        assert_eq!(
            text,
            "Mercury Browser crash report\nkind: signal\ntime: 9\npid: 3\n\nsignal 11"
        );
        // The same name again is refused rather than truncating the first report.
        assert!(reports.open_raw(9, 3, CrashKind::Signal).is_err());
        assert!(
            fs::read_to_string(reports.directory().join("9-3.txt"))
                .unwrap()
                .ends_with("signal 11")
        );
    }

    #[test]
    fn the_raw_report_stops_at_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        let mut file = reports.open_raw(9, 3, CrashKind::Signal).unwrap();
        let chunk = [b'x'; 4096];
        // More than the cap, in chunks a signal handler could write.
        for _ in 0..(MAX_CRASH_REPORT_BYTES / chunk.len() + 2) {
            file.write_all(&chunk).unwrap();
        }
        drop(file);

        let path = reports.directory().join("9-3.txt");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.len() <= MAX_CRASH_REPORT_BYTES);
        assert!(
            text.len() >= MAX_CRASH_REPORT_BYTES - 128,
            "cut at the cap, not far below it: {}",
            text.len()
        );
        assert!(text.starts_with("Mercury Browser crash report\nkind: signal\n"));
    }

    #[test]
    fn listing_prunes_reports_left_beyond_the_limit_by_raw_writes() {
        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        // The signal path writes after the start-up prune: one run per crash.
        for n in 0..(MAX_CRASH_REPORTS as i64 + 2) {
            drop(reports.open_raw(n, 1, CrashKind::Signal).unwrap());
        }

        let pending = reports.pending();

        assert_eq!(pending.len(), MAX_CRASH_REPORTS);
        assert!(
            !reports.directory().join("0-1.txt").exists(),
            "the oldest goes"
        );
        assert!(!reports.directory().join("1-1.txt").exists());
        assert_eq!(pending[0].time_ms(), MAX_CRASH_REPORTS as i64 + 1);
    }

    #[cfg(unix)]
    #[test]
    fn the_raw_report_is_private_from_creation() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        drop(reports.open_raw(9, 3, CrashKind::Signal).unwrap());

        let mode = fs::metadata(reports.directory().join("9-3.txt"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn an_existing_report_directory_open_to_others_is_tightened() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        fs::create_dir_all(reports.directory()).unwrap();
        fs::set_permissions(reports.directory(), fs::Permissions::from_mode(0o755)).unwrap();

        reports.prepare().unwrap();

        let mode = fs::metadata(reports.directory())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn the_report_directory_is_private() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let reports = reports(dir.path());
        write(&reports, 1, "x");

        let mode = fs::metadata(reports.directory())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
        let file = fs::metadata(reports.directory().join("1-4242.txt"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(file & 0o777, 0o600);
    }
}
