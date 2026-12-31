// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What the tests of several modules need.

use std::path::Path;
use std::process::Command;

/// Writes a script that a test can start at once.
///
/// A child process writes the file. If the test wrote it itself, another test that starts a program
/// at the same moment would hand the file, still open for writing, to its own child, and Linux does
/// not start a program that is open for writing ("Text file busy").
pub(crate) fn write_script(path: &Path, text: &str) {
    let status = Command::new("/bin/sh")
        .args(["-c", r#"printf %s "$2" > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(text)
        .status()
        .expect("/bin/sh starts");
    assert!(status.success(), "{} was not written", path.display());
}
