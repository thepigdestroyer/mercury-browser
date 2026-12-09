// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Energy saver level and the App Nap decision (energy-2 lane, MO06/MO13).
//!
//! The Energy saver follows the power state: Low Power Mode (read through energy-1's
//! `PowerSource` in the desktop app) always means Maximum, a battery Balanced, the wall
//! charger Off. Its only engine effect today is capping the tab-sleep timer (`sleep.rs`);
//! frame-rate limits need engine work and are planned, not built.
//!
//! App Nap is macOS's own throttling of an app nobody can see. Mercury lets it apply except
//! while a page must keep running unseen: audible sound, a camera or microphone, a download.

use std::time::Duration;

use crate::WindowCover;

/// The sleep timer on battery: the Maximum level's.
pub const ENERGY_BALANCED_SLEEP_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// The sleep timer in Low Power Mode: shorter, the system asks for the least.
pub const ENERGY_MAXIMUM_SLEEP_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// How hard the Energy saver saves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EnergySaverLevel {
    #[default]
    Off,
    /// On battery: the Maximum sleep timer.
    Balanced,
    /// Low Power Mode: the shortest sleep timer.
    Maximum,
}

impl EnergySaverLevel {
    /// The longest a background tab may live at this level; `None`: no cap.
    pub const fn sleep_cap(self) -> Option<Duration> {
        match self {
            Self::Off => None,
            Self::Balanced => Some(ENERGY_BALANCED_SLEEP_TIMEOUT),
            Self::Maximum => Some(ENERGY_MAXIMUM_SLEEP_TIMEOUT),
        }
    }
}

/// What the Energy saver reads: the user's switch, the system's Low Power Mode and whether the
/// machine runs on its battery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EnergySaverInputs {
    pub enabled: bool,
    pub low_power_mode: bool,
    pub on_battery: bool,
}

impl EnergySaverInputs {
    /// The level in force. Low Power Mode wins over the battery state; a disabled saver is Off.
    pub const fn level(&self) -> EnergySaverLevel {
        if !self.enabled {
            EnergySaverLevel::Off
        } else if self.low_power_mode {
            EnergySaverLevel::Maximum
        } else if self.on_battery {
            EnergySaverLevel::Balanced
        } else {
            EnergySaverLevel::Off
        }
    }

    /// The sleep cap this state imposes, if any.
    pub const fn sleep_cap(&self) -> Option<Duration> {
        self.level().sleep_cap()
    }
}

/// Why the app must stay fully active while it is not visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityReason {
    PlayingAudio,
    Capture,
    Download,
}

/// What App Nap reads: energy-1's window cover, and what the pages are doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppNapInputs {
    pub cover: WindowCover,
    pub playing_audio: bool,
    pub capturing: bool,
    pub downloading: bool,
}

impl AppNapInputs {
    /// Why the app must stay fully active; `None` when macOS may nap it.
    ///
    /// A visible window needs no assertion: App Nap does not apply to an app the user sees.
    pub const fn activity(&self) -> Option<ActivityReason> {
        match self.cover {
            WindowCover::Uncovered => None,
            WindowCover::Occluded | WindowCover::Minimised => {
                if self.playing_audio {
                    Some(ActivityReason::PlayingAudio)
                } else if self.capturing {
                    Some(ActivityReason::Capture)
                } else if self.downloading {
                    Some(ActivityReason::Download)
                } else {
                    None
                }
            }
        }
    }
}
