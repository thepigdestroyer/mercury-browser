// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Best-effort local crash reports (ML04): the panic hook and the crash handler write one into
//! the profile, and the next start offers it in the session bar. Nothing is ever sent anywhere
//! (MH67): the report is a text file the user can read or discard.
//!
//! The hooks are installed before the profile is known (`main`), so the directory is set once
//! it is open: a crash before that (or in a content process, which has no profile) is only
//! printed, as before.

use std::cell::RefCell;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use mercury_settings::{CrashKind, CrashReports, RawReport};

static REPORTS: OnceLock<CrashReports> = OnceLock::new();

thread_local! {
    /// The details of the last panic on this thread, kept until [`PanicReportGuard`] sees
    /// whether the panic unwound past the top of the run (a crash) or was caught (recovered).
    static PENDING_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Sets the profile the reports go to. Called once, after the profile is open and before any
/// thread that could crash is started. Failing to make the directory only turns reports off.
pub(crate) fn set_profile_root(root: &Path) {
    let reports = CrashReports::new(root);
    if let Err(error) = reports.prepare() {
        log::warn!("crash reports will not be saved: {error}");
        return;
    }
    let _ = REPORTS.set(reports);
}

/// The reports of this run's profile, if one is open.
pub(crate) fn reports() -> Option<&'static CrashReports> {
    REPORTS.get()
}

/// Milliseconds since the Unix epoch, as the session uses.
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Remembers a panic's details, from the panic hook: allocating is safe here, unlike in the
/// signal handler. Nothing is written yet, because the panic may be caught and survived;
/// [`PanicReportGuard`] writes it only if it unwinds past the top of the run.
pub(crate) fn note_panic(message: &str, info: &std::panic::PanicHookInfo) {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("<unnamed>");
    let mut details = format!("message: {message}\nthread: {name}\n");
    if let Some(location) = info.location() {
        details.push_str(&format!(
            "at: {}:{}:{}\n",
            location.file(),
            location.line(),
            location.column()
        ));
    }
    if std::env::var("RUST_BACKTRACE").is_ok() {
        details.push_str("backtrace:\n");
        let mut trace = Vec::new();
        if crate::crash_handler::backtrace::print(&mut trace).is_ok() {
            details.push_str(&String::from_utf8_lossy(&trace));
        }
    } else {
        details.push_str("backtrace: not taken (set RUST_BACKTRACE=1 and reproduce to get one)\n");
    }
    PENDING_PANIC.with(|pending| *pending.borrow_mut() = Some(details));
}

/// Writes the pending panic report now, for a panic that will not unwind (the hard-fail path
/// re-raises a signal). A no-op when there is nothing pending.
pub(crate) fn write_pending_now() {
    let Some(details) = take_pending() else {
        return;
    };
    if let Some(reports) = reports()
        && let Err(error) = reports.write(now_ms(), std::process::id(), CrashKind::Panic, &details)
    {
        log::warn!("could not save the crash report: {error}");
    }
}

fn take_pending() -> Option<String> {
    PENDING_PANIC.with(|pending| pending.borrow_mut().take())
}

/// Held for the whole run: if a panic unwinds past it, the run is ending, so its report is
/// kept; a panic caught below it (Mercury catches some on purpose) never reaches the drop and
/// leaves no report. Dropped on a clean exit, which also forgets a caught panic's details.
pub(crate) struct PanicReportGuard {
    reports: Option<CrashReports>,
}

impl PanicReportGuard {
    pub(crate) fn new(reports: Option<CrashReports>) -> Self {
        Self { reports }
    }
}

impl Drop for PanicReportGuard {
    fn drop(&mut self) {
        let Some(details) = take_pending() else {
            return;
        };
        if !std::thread::panicking() {
            // The run is ending normally: the panic was caught and survived.
            return;
        }
        if let Some(reports) = &self.reports
            && let Err(error) =
                reports.write(now_ms(), std::process::id(), CrashKind::Panic, &details)
        {
            log::warn!("could not save the crash report: {error}");
        }
    }
}

/// Opens the report the signal handler writes into, header already written, or `None` when
/// there is no profile or the file cannot be made. The handler is already best effort (it
/// allocates for the backtrace); this only adds one bounded file to it: the writer stops at
/// [`mercury_settings::MAX_CRASH_REPORT_BYTES`] without allocating.
pub(crate) fn open_signal_report() -> Option<RawReport> {
    reports()?
        .open_raw(now_ms(), std::process::id(), CrashKind::Signal)
        .ok()
}

/// Opens a report in the system's viewer, for the user's "Show Crash Report" (never called in
/// tests).
pub(crate) fn open_report(path: &Path) {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(not(target_os = "macos"))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(path);
    match command.spawn() {
        // Reaped on a thread of its own, so no zombie is left.
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(error) => log::warn!("could not open the crash report: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::panic::AssertUnwindSafe;

    use super::*;

    fn note(details: &str) {
        PENDING_PANIC.with(|pending| *pending.borrow_mut() = Some(details.to_owned()));
    }

    #[test]
    fn a_caught_panic_leaves_no_report() {
        let dir = tempfile::tempdir().unwrap();
        let reports = CrashReports::new(dir.path());
        // The guard sits above the catch, as in `main`.
        let guard = PanicReportGuard::new(Some(reports.clone()));

        let caught = std::panic::catch_unwind(|| {
            note("message: caught\n");
            panic!("caught on purpose");
        });

        assert!(caught.is_err());
        assert!(
            reports.pending().is_empty(),
            "nothing unwound past the guard, so nothing is a crash"
        );
        drop(guard);
        assert!(reports.pending().is_empty(), "a clean exit keeps nothing");
    }

    #[test]
    fn a_panic_that_unwinds_past_the_guard_leaves_a_report() {
        let dir = tempfile::tempdir().unwrap();
        let reports = CrashReports::new(dir.path());

        let escaped = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let _guard = PanicReportGuard::new(Some(reports.clone()));
            note("message: escaped\n");
            panic!("escaped on purpose");
        }));

        assert!(escaped.is_err());
        let pending = reports.pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind(), CrashKind::Panic);
        assert!(
            fs::read_to_string(pending[0].path())
                .unwrap()
                .contains("message: escaped")
        );
    }
}
