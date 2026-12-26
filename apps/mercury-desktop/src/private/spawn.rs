// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Opening a private window: a second Mercury process with its own temporary profile.
//!
//! `--private` makes the new process create a temporary profile (`profile::open_profile`), so it
//! shares no cookie, cache or storage with this one and deletes everything when it ends. The
//! child inherits this process's environment and nothing else: in particular not the addresses
//! this window has open.

use std::io;
use std::path::Path;
use std::process::Command;

/// The command that opens a new private window: `executable` with `--private` and nothing else.
pub(crate) fn private_window_command(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command.arg("--private");
    command
}

/// Starts `executable` as a private window and returns once it is running. A thread waits on the
/// child, so that a long-lived browser never leaves a zombie behind.
pub(crate) fn spawn_private_window(executable: &Path) -> io::Result<()> {
    let mut child = private_window_command(executable).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// File ▸ New Private Window, ⇧⌘N, and (once macos-1 adds the item) the Dock menu: opens a private
/// window in a new process. A failure is logged; nothing in this window changes.
pub(crate) fn open_private_window() {
    let executable = match std::env::current_exe() {
        Ok(executable) => executable,
        Err(error) => {
            log::warn!("private: cannot find this program to open a private window: {error}");
            return;
        }
    };
    match spawn_private_window(&executable) {
        Ok(()) => log::info!("private: opened a private window"),
        Err(error) => log::warn!("private: could not open a private window: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn the_private_window_command_is_this_program_with_only_the_private_flag() {
        let executable = Path::new("/Applications/Mercury.app/Contents/MacOS/mercury-browser");

        let command = private_window_command(executable);

        assert_eq!(command.get_program(), executable.as_os_str());
        let arguments = command
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(arguments, ["--private"]);
    }

    #[cfg(unix)]
    fn fake_executable(directory: &Path, record: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let script = directory.join("mercury-browser");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}.tmp' && mv '{0}.tmp' '{0}'\n",
                record.display()
            ),
        )
        .expect("a script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("an executable");
        script
    }

    #[cfg(unix)]
    #[test]
    fn spawning_runs_the_program_with_the_private_flag_and_no_addresses() {
        let directory = tempfile::tempdir().expect("a directory");
        let record = directory.path().join("record");
        let script = fake_executable(directory.path(), &record);

        spawn_private_window(&script).expect("the script should start");

        let deadline = Instant::now() + Duration::from_secs(10);
        while !record.exists() {
            assert!(
                Instant::now() < deadline,
                "the script never wrote its arguments"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            std::fs::read_to_string(&record).expect("the record"),
            "--private\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_cannot_start_is_an_error() {
        let directory = tempfile::tempdir().expect("a directory");
        let missing = directory.path().join("not-there");

        assert!(spawn_private_window(&missing).is_err());
    }
}
