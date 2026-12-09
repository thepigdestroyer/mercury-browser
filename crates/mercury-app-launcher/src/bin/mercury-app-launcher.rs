// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The tiny executable inside every generated Dock app: it reads its bundle's `launch.json`
//! and becomes the Mercury Browser, with the profile or web app arguments it names.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("mercury-app-launcher: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("cannot find this app's executable: {error}"))?;
    let contents = executable.parent().and_then(Path::parent).ok_or_else(|| {
        format!(
            "{} is not in a Contents/MacOS directory",
            executable.display()
        )
    })?;
    let config =
        mercury_app_launcher::LaunchConfig::read(contents).map_err(|error| error.to_string())?;
    config.target().map_err(|error| error.to_string())?;
    let mut command = std::process::Command::new(&config.executable);
    command.args(&config.arguments);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;

        let error = command.exec();
        Err(format!(
            "cannot start {}: {error}",
            config.executable.display()
        ))
    }
    #[cfg(not(unix))]
    {
        let status = command
            .status()
            .map_err(|error| format!("cannot start {}: {error}", config.executable.display()))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "{} ended with {status}",
                config.executable.display()
            ))
        }
    }
}
