// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Tab sleeping (Memory Saver): which background tabs may sleep, and when (energy-2 lane).
//!
//! A sleeping tab keeps its place in the strip, its address, title, icon and zoom; its web view
//! is dropped, so its page stops running and its memory is released. Selecting it loads it
//! again. This module is the policy only: the caller owns the tabs and the unload itself, and
//! passes `now`, so a test never sleeps.

use std::time::{Duration, Instant};

use crate::TabId;

/// How long a background tab may live at the Moderate level: a machine with memory to spare.
pub const MODERATE_SLEEP_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);
/// The Balanced level (the default): the 30 minutes the tabs lane recorded as O-15.
pub const BALANCED_SLEEP_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// The Maximum level: the least memory, the most reloads.
pub const MAXIMUM_SLEEP_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Key input this recently keeps a tab awake while the page's form state cannot be read.
pub const FORM_INPUT_GRACE: Duration = Duration::from_secs(10 * 60);
/// Under a memory warning a background tab this old may sleep at once.
pub const PRESSURE_SLEEP_AGE: Duration = Duration::from_secs(5 * 60);

/// The Memory Saver level, a user setting: how long a background tab waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemorySaverLevel {
    /// 2 hours: for a machine with memory to spare.
    Moderate,
    /// 30 minutes, the default.
    #[default]
    Balanced,
    /// 15 minutes: the least memory, the most reloads.
    Maximum,
}

impl MemorySaverLevel {
    pub const fn timeout(self) -> Duration {
        match self {
            Self::Moderate => MODERATE_SLEEP_TIMEOUT,
            Self::Balanced => BALANCED_SLEEP_TIMEOUT,
            Self::Maximum => MAXIMUM_SLEEP_TIMEOUT,
        }
    }
}

/// How urgently the system asks for memory, from its memory-pressure source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemoryPressure {
    #[default]
    Normal,
    /// Memory is short: sleep the oldest background tabs.
    Warning,
    /// Memory is nearly gone: sleep every background tab that may sleep.
    Critical,
}

/// What keeps a tab from sleeping right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepExemption {
    /// The active tab: the user is looking at it.
    Active,
    /// A pinned tab.
    Pinned,
    /// The tab plays audible sound (a tab the user muted is not exempt: it makes none).
    PlayingAudio,
    /// The tab plays media, audible or not: a muted video still loses its position if unloaded.
    PlayingMedia,
    /// The tab's page may use the camera or the microphone.
    Capture,
    /// A download is running for the tab.
    Download,
    /// The tab's site is on the "always keep these active" list.
    KeptActive,
    /// The page holds unsaved form text (a dirty-form signal from the caller): never sleeps.
    UnsavedForm,
    /// Key input into the page in the last [`FORM_INPUT_GRACE`]: its form may hold unsent text.
    FormInput,
}

/// One tab, as the sleep policy sees it. The caller builds it from the tab model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepInputs {
    pub tab: TabId,
    /// When the tab last stopped being the active tab; `None` while it is active.
    pub background_since: Option<Instant>,
    /// Already asleep (discarded): never returned again.
    pub sleeping: bool,
    pub pinned: bool,
    pub playing_audio: bool,
    /// Media is playing in the tab, audible or not.
    pub media_playing: bool,
    pub capturing: bool,
    pub downloading: bool,
    /// The last key input into the page since it loaded (pointer input too, where it can
    /// change text). Only a heuristic: see `form_dirty`.
    pub last_input: Option<Instant>,
    /// The page holds unsaved form text, from a form-state signal when one exists. A tab with
    /// this set never sleeps, so the [`FORM_INPUT_GRACE`] heuristic is never the only guard.
    pub form_dirty: bool,
    /// The "always keep these active" list says keep it.
    pub kept_active: bool,
}

impl SleepInputs {
    /// Why the tab must not sleep now; `None` if it may.
    pub fn exemption(&self, now: Instant) -> Option<SleepExemption> {
        if self.background_since.is_none() {
            Some(SleepExemption::Active)
        } else if self.pinned {
            Some(SleepExemption::Pinned)
        } else if self.playing_audio {
            Some(SleepExemption::PlayingAudio)
        } else if self.media_playing {
            Some(SleepExemption::PlayingMedia)
        } else if self.capturing {
            Some(SleepExemption::Capture)
        } else if self.downloading {
            Some(SleepExemption::Download)
        } else if self.kept_active {
            Some(SleepExemption::KeptActive)
        } else if self.form_dirty {
            Some(SleepExemption::UnsavedForm)
        } else if self
            .last_input
            .is_some_and(|at| now.saturating_duration_since(at) < FORM_INPUT_GRACE)
        {
            Some(SleepExemption::FormInput)
        } else {
            None
        }
    }
}

/// The Memory Saver configuration: on or off, the level, and the Energy saver's cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepConfig {
    /// The user's Memory Saver switch. Off: nothing sleeps, even under memory pressure.
    pub memory_saver: bool,
    pub level: MemorySaverLevel,
    /// The Energy saver in force (see `energy.rs`): it caps the timer, never lengthens it.
    pub energy: crate::EnergySaverLevel,
}

impl Default for SleepConfig {
    fn default() -> Self {
        Self {
            memory_saver: true,
            level: MemorySaverLevel::default(),
            energy: crate::EnergySaverLevel::default(),
        }
    }
}

impl SleepConfig {
    /// How long a background tab may live with the current level and Energy saver.
    pub const fn sleep_timeout(&self) -> Duration {
        let level = self.level.timeout();
        match self.energy.sleep_cap() {
            Some(cap) => {
                if cap.as_nanos() < level.as_nanos() {
                    cap
                } else {
                    level
                }
            }
            None => level,
        }
    }
}

/// Why a tab is put to sleep now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepReason {
    /// It has been in the background for the whole timeout.
    Inactive,
    /// The system warned about memory and it is old enough.
    MemoryWarning,
    /// The system is critically short of memory.
    MemoryCritical,
}

/// A tab to sleep now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepCandidate {
    pub tab: TabId,
    pub reason: SleepReason,
}

/// The reason to sleep `tab` at `now`; `None` if it may not (or already did).
fn reason_to_sleep(
    tab: &SleepInputs,
    config: SleepConfig,
    pressure: MemoryPressure,
    now: Instant,
) -> Option<SleepReason> {
    if !config.memory_saver || tab.sleeping || tab.exemption(now).is_some() {
        return None;
    }
    let since = tab.background_since?;
    let age = now.saturating_duration_since(since);
    if age >= config.sleep_timeout() {
        return Some(SleepReason::Inactive);
    }
    match pressure {
        MemoryPressure::Critical => Some(SleepReason::MemoryCritical),
        MemoryPressure::Warning if age >= PRESSURE_SLEEP_AGE => Some(SleepReason::MemoryWarning),
        MemoryPressure::Normal | MemoryPressure::Warning => None,
    }
}

/// The tabs to sleep now, oldest background tab first (equal ages by [`TabId`]).
///
/// Exempt tabs ([`SleepInputs::exemption`]) and tabs already sleeping are left out. Time
/// decides first; memory pressure can only make a tab sleep earlier.
pub fn sleep_candidates(
    tabs: &[SleepInputs],
    config: SleepConfig,
    pressure: MemoryPressure,
    now: Instant,
) -> Vec<SleepCandidate> {
    if !config.memory_saver {
        return Vec::new();
    }
    let mut candidates = tabs
        .iter()
        .filter(|tab| !tab.sleeping)
        .filter_map(|tab| {
            let since = tab.background_since?;
            let reason = reason_to_sleep(tab, config, pressure, now)?;
            Some((
                since,
                SleepCandidate {
                    tab: tab.tab,
                    reason,
                },
            ))
        })
        .collect::<Vec<_>>();
    // An older background tab is a smaller `since`; ties are broken by tab id.
    candidates.sort_by_key(|(since, candidate)| (*since, candidate.tab.value()));
    candidates
        .into_iter()
        .map(|(_, candidate)| candidate)
        .collect()
}

/// The reason to unload `tab` right now, or `None` to leave it: the same answer
/// [`sleep_candidates`] would give, re-checked immediately before the unload.
///
/// A candidate list is a snapshot: media, a download or form input may have started since it
/// was computed, so the governor calls this for each tab just before unloading it.
pub fn may_sleep_now(
    tab: &SleepInputs,
    config: SleepConfig,
    pressure: MemoryPressure,
    now: Instant,
) -> Option<SleepReason> {
    reason_to_sleep(tab, config, pressure, now)
}

/// When [`sleep_candidates`] would next return something if nothing changes, for the pump's
/// timer. `None` when Memory Saver is off or no tab may ever sleep. The deadline may be `now`
/// or in the past when a tab is already due (sleep it first).
///
/// An exemption that expires with time is not skipped: a tab kept awake by recent form input
/// gets the later of its grace end and its pressure or timeout deadline.
pub fn next_sleep_due(
    tabs: &[SleepInputs],
    config: SleepConfig,
    pressure: MemoryPressure,
    now: Instant,
) -> Option<Instant> {
    if !config.memory_saver {
        return None;
    }
    let timeout = config.sleep_timeout();
    tabs.iter()
        .filter(|tab| !tab.sleeping)
        .filter_map(|tab| {
            let since = tab.background_since?;
            let due = match pressure {
                MemoryPressure::Critical => now,
                MemoryPressure::Warning => {
                    std::cmp::min(since + PRESSURE_SLEEP_AGE, since + timeout)
                }
                MemoryPressure::Normal => since + timeout,
            };
            match tab.exemption(now) {
                None => Some(due),
                // The grace ends on its own: it is the one exemption with a deadline.
                Some(SleepExemption::FormInput) => {
                    Some(std::cmp::max(due, tab.last_input? + FORM_INPUT_GRACE))
                }
                Some(_) => None,
            }
        })
        .min()
}

/// The clock a tab restored from a saved session starts with, at `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoredClock {
    pub background_since: Option<Instant>,
    pub last_input: Option<Instant>,
}

/// The sleep clock of a tab restored from a saved session at `now`.
///
/// `background_since` and `last_input` are `Instant`s: they cannot be saved across a restart
/// (and on macOS they do not advance while the system sleeps). A restored background tab
/// therefore starts both at `now`: it may sleep after the normal timeout instead of never,
/// and the form grace applies because the restored page may hold unsaved form text. A
/// dirty-form signal, when one exists, keeps it awake past the grace. The selected tab is
/// active and gets no background clock.
pub fn restored_clock(selected: bool, now: Instant) -> RestoredClock {
    RestoredClock {
        background_since: (!selected).then_some(now),
        last_input: Some(now),
    }
}
