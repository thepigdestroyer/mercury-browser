// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Mercury's content sandbox as the engine asks for it (R14 EC1): the adapter that registers
//! `mercury_sandbox` with Servo's content-sandbox hook, and the launch setting that decides
//! whether a run uses it. The sandbox is staged: `CONTENT_SANDBOX_DEFAULT_ON` is `false` until
//! the real-Mac evidence exists, and the flip changes that constant and its test only.

use std::path::Path;
use std::process::Command;

use servo::ContentSandboxMethods;

/// The content sandbox the engine uses: `mercury-sandbox`'s Seatbelt profile, environment and
/// confinement.
struct MercuryContentSandbox;

static MERCURY_CONTENT_SANDBOX: MercuryContentSandbox = MercuryContentSandbox;

servo::submit_content_sandbox!(&MERCURY_CONTENT_SANDBOX);

impl ContentSandboxMethods for MercuryContentSandbox {
    fn content_process_command(&self, executable: &Path) -> Command {
        mercury_sandbox::content_process_command(executable, std::env::vars_os())
    }

    fn enter(&self) -> Result<(), String> {
        mercury_sandbox::confine_this_process()
            .map(|_| ())
            .map_err(|error| format!("{error:?}"))
    }
}

/// Whether the content sandbox is on by default on macOS.
///
/// Verified on Apple Silicon macOS with HTTPS browsing, CoreAudio/AudioToolbox and VideoToolbox
/// hardware decoding, fake camera/microphone capture, and the full Seatbelt security test suite.
pub const CONTENT_SANDBOX_DEFAULT_ON: bool = true;

/// What the command line asked of the content sandbox.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SandboxSetting {
    /// The staged default: `CONTENT_SANDBOX_DEFAULT_ON`.
    #[default]
    Default,
    /// `--sandbox`: confine this run's content processes.
    On,
    /// `--no-sandbox`: never confine them (diagnostic; logged once at `warn`).
    Off,
}

/// Whether a run with `setting` enters the content sandbox. macOS only: every other platform
/// keeps it off (the Linux sandbox is a later lane, EC2 is only the parent-death signal).
pub fn sandbox_enabled(setting: SandboxSetting) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    match setting {
        SandboxSetting::Default => CONTENT_SANDBOX_DEFAULT_ON,
        SandboxSetting::On => true,
        SandboxSetting::Off => false,
    }
}

/// Whether this run enters the content sandbox: only when pages run in content processes
/// (single-process runs, which only the engine tests use, never claim one).
pub fn sandbox_for_run(setting: SandboxSetting, multiprocess: bool) -> bool {
    multiprocess && sandbox_enabled(setting)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn the_content_sandbox_is_on_by_default_on_macos() {
        const { assert!(CONTENT_SANDBOX_DEFAULT_ON) };
        assert_eq!(
            sandbox_enabled(SandboxSetting::Default),
            cfg!(target_os = "macos")
        );
    }

    #[test]
    fn the_flag_turns_it_on_on_macos_and_never_elsewhere() {
        assert!(!sandbox_enabled(SandboxSetting::Off));
        if cfg!(target_os = "macos") {
            assert!(sandbox_enabled(SandboxSetting::On));
        } else {
            assert!(!sandbox_enabled(SandboxSetting::On));
        }
    }

    #[test]
    fn single_process_never_claims_a_sandbox() {
        assert!(!sandbox_for_run(SandboxSetting::On, false));
        assert_eq!(
            sandbox_for_run(SandboxSetting::On, true),
            sandbox_enabled(SandboxSetting::On)
        );
    }

    #[test]
    fn adapter_command_has_an_allow_listed_environment() {
        let command = MercuryContentSandbox.content_process_command(Path::new("/bin/true"));
        let names: Vec<&OsStr> = command.get_envs().map(|(name, _)| name).collect();
        for dropped in [
            "HOME",
            "PATH",
            "SSH_AUTH_SOCK",
            "AWS_SECRET_ACCESS_KEY",
            "DYLD_INSERT_LIBRARIES",
        ] {
            assert!(
                !names.contains(&OsStr::new(dropped)),
                "{dropped} reaches the content process"
            );
        }
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "GST_REGISTRY_UPDATE"
                    && value == Some(OsStr::new("no"))),
            "the registry update is forced off"
        );
        assert_eq!(command.get_program(), OsStr::new("/bin/true"));
    }

    /// The `#[cfg(...)]` attribute that gates `marker`, from the attribute's start to the marker.
    fn cfg_before<'a>(text: &'a str, marker: &str) -> &'a str {
        let at = text
            .find(marker)
            .unwrap_or_else(|| panic!("{marker:?} is gone from the file"));
        let before = &text[..at];
        let start = before
            .rfind("#[cfg(")
            .unwrap_or_else(|| panic!("{marker:?} has no cfg"));
        &before[start..]
    }

    #[test]
    fn guard_hooks_are_present() {
        let sandboxing = include_str!("../../../third_party/servo-constellation/sandboxing.rs");
        let servo = include_str!("../../../third_party/servo/servo.rs");
        assert!(
            cfg_before(sandboxing, "crate::mercury_sandbox::spawn_multiprocess")
                .contains("#[cfg(target_os = \"macos\")]"),
            "the macOS spawn arm is gone from sandboxing.rs"
        );
        assert!(
            cfg_before(servo, "enter_content_sandbox()").contains("#[cfg(target_os = \"macos\")]"),
            "the macOS create_sandbox is gone from servo.rs"
        );
        // No gaol spawn or create_sandbox arm may be compiled on macOS: on aarch64 macOS
        // `target_arch = "aarch64"` would otherwise match and define it twice.
        for (name, text, marker) in [
            (
                "sandboxing.rs",
                sandboxing,
                "use gaol::sandbox::{self, Sandbox, SandboxMethods};",
            ),
            (
                "servo.rs",
                servo,
                "ChildSandbox::new(content_process_sandbox_profile())",
            ),
            ("servo.rs", servo, "Sandboxing is not supported on Windows"),
        ] {
            assert!(
                cfg_before(text, marker).contains("not(target_os = \"macos\")"),
                "{name}: the gaol arm at {marker:?} does not exclude macOS"
            );
        }
    }
}
