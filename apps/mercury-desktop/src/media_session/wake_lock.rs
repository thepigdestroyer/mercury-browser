// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The screen wake lock's OS side (page-1 EB33): `DisplayAwake` over the media session's IOKit
//! power assertion.
//!
//! Only an interactive macOS launch gets the system assertion; automated runs and tests get
//! nothing, so a test can never keep the user's display awake. The engine's pref
//! `dom_wakelock_enabled` is pinned off anyway until the hands-on check.

#[cfg(target_os = "macos")]
use std::sync::{Arc, Mutex};

#[cfg(target_os = "macos")]
use talaria_servo::DisplayAwake;
use talaria_servo::DisplayAwakeHandle;

#[cfg(target_os = "macos")]
use super::PowerAssertions;
#[cfg(target_os = "macos")]
use super::macos::SystemPowerAssertions;

/// What keeps the display awake while a page holds a screen wake lock, if anything.
pub(crate) fn display_awake(interactive: bool) -> Option<DisplayAwakeHandle> {
    #[cfg(target_os = "macos")]
    if interactive {
        let awake: Arc<dyn DisplayAwake> = Arc::new(SystemDisplayAwake(Mutex::new(
            SystemPowerAssertions::named("Mercury Browser page holds a screen wake lock"),
        )));
        return Some(DisplayAwakeHandle(awake));
    }
    let _ = interactive;
    None
}

#[cfg(target_os = "macos")]
struct SystemDisplayAwake(Mutex<SystemPowerAssertions>);

#[cfg(target_os = "macos")]
impl DisplayAwake for SystemDisplayAwake {
    fn keep_awake(&self) -> Result<(), String> {
        if self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .prevent_display_sleep()
        {
            Ok(())
        } else {
            Err("the system refused the display assertion".to_owned())
        }
    }

    fn allow_sleep(&self) -> Result<(), String> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_display_sleep();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automated_runs_get_no_display_assertion() {
        assert!(display_awake(false).is_none());
    }
}
