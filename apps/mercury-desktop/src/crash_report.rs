// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Best-effort local crash reports (ML04): the panic hook and the crash handler write one into
//! the profile, and the next start offers it in the session bar. Nothing is ever sent anywhere
//! (MH67): the report is a text file the user can read or discard.
//!
//! The hooks are installed before the profile is known (`main`), so the directory is set once
//! it is open: a crash before that (or in a content process, which has no profile) is only
//! printed, as before.

use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use mercury_settings::{CrashKind, CrashReports};

static REPORTS: OnceLock<CrashReports> = OnceLock::new();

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

/// Writes the report of a panic, from the panic hook: allocating is safe here, unlike in the
/// signal handler. Never changes what the hook does next.
pub(crate) fn write_panic(message: &str, info: &std::panic::PanicHookInfo) {
    let Some(reports) = reports() else {
        return;
    };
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
    if let Err(error) = reports.write(now_ms(), std::process::id(), CrashKind::Panic, &details) {
        log::warn!("could not save the crash report: {error}");
    }
}

/// Opens the report the signal handler writes into, header already written, or `None` when
/// there is no profile or the file cannot be made. The handler is already best effort (it
/// allocates for the backtrace); this only adds one file to it.
pub(crate) fn open_signal_report() -> Option<File> {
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
