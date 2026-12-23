// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Which background tabs may sleep, and when (energy-2 lane). The clock is the `now`
//! argument: every test adds `Duration`s to one `Instant`, so none sleeps.

use std::time::{Duration, Instant};

use talaria_core::{
    BALANCED_SLEEP_TIMEOUT, ENERGY_BALANCED_SLEEP_TIMEOUT, ENERGY_MAXIMUM_SLEEP_TIMEOUT,
    EnergySaverLevel, FORM_INPUT_GRACE, MAXIMUM_SLEEP_TIMEOUT, MODERATE_SLEEP_TIMEOUT,
    MemoryPressure, MemorySaverLevel, PRESSURE_SLEEP_AGE, SleepCandidate, SleepConfig,
    SleepExemption, SleepInputs, SleepReason, TabId, may_sleep_now, next_sleep_due, restored_clock,
    sleep_candidates,
};

const LONG: Duration = Duration::from_secs(10 * 60 * 60);

/// The fake clock starts [`LONG`] past boot, so a [`LONG`] age can be subtracted from it even
/// on a machine (a fresh CI runner) with less than that much uptime.
fn clock() -> Instant {
    Instant::now() + LONG
}

fn active(id: u64) -> SleepInputs {
    SleepInputs {
        tab: TabId::new(id),
        background_since: None,
        sleeping: false,
        pinned: false,
        playing_audio: false,
        media_playing: false,
        capturing: false,
        downloading: false,
        last_input: None,
        form_dirty: false,
        kept_active: false,
    }
}

fn background(id: u64, elapsed: Duration, now: Instant) -> SleepInputs {
    SleepInputs {
        background_since: Some(now - elapsed),
        ..active(id)
    }
}

fn candidate(id: u64, reason: SleepReason) -> SleepCandidate {
    SleepCandidate {
        tab: TabId::new(id),
        reason,
    }
}

fn ids(candidates: &[SleepCandidate]) -> Vec<u64> {
    candidates.iter().map(|c| c.tab.value()).collect()
}

#[test]
fn an_active_tab_never_sleeps() {
    let now = clock();
    let tabs = [active(1)];

    assert_eq!(tabs[0].exemption(now), Some(SleepExemption::Active));
    assert!(
        sleep_candidates(&tabs, SleepConfig::default(), MemoryPressure::Normal, now).is_empty()
    );
    assert!(
        sleep_candidates(&tabs, SleepConfig::default(), MemoryPressure::Critical, now).is_empty()
    );
    assert_eq!(
        next_sleep_due(&tabs, SleepConfig::default(), MemoryPressure::Normal, now),
        None
    );
}

#[test]
fn a_background_tab_sleeps_at_the_balanced_timeout() {
    let now = clock();
    let config = SleepConfig::default();
    let just_under = background(1, BALANCED_SLEEP_TIMEOUT - Duration::from_millis(1), now);
    let at_timeout = background(1, BALANCED_SLEEP_TIMEOUT, now);

    assert!(
        sleep_candidates(&[just_under], config, MemoryPressure::Normal, now).is_empty(),
        "29:59.999 is not yet 30 minutes"
    );
    assert_eq!(
        sleep_candidates(&[at_timeout], config, MemoryPressure::Normal, now),
        [candidate(1, SleepReason::Inactive)]
    );
}

#[test]
fn the_level_sets_the_timeout() {
    let now = clock();
    for (level, timeout) in [
        (MemorySaverLevel::Moderate, MODERATE_SLEEP_TIMEOUT),
        (MemorySaverLevel::Balanced, BALANCED_SLEEP_TIMEOUT),
        (MemorySaverLevel::Maximum, MAXIMUM_SLEEP_TIMEOUT),
    ] {
        let config = SleepConfig {
            level,
            ..SleepConfig::default()
        };
        assert_eq!(config.sleep_timeout(), timeout);
        assert!(
            sleep_candidates(
                &[background(1, timeout - Duration::from_millis(1), now)],
                config,
                MemoryPressure::Normal,
                now
            )
            .is_empty(),
            "{level:?}: one millisecond early"
        );
        assert_eq!(
            sleep_candidates(
                &[background(1, timeout, now)],
                config,
                MemoryPressure::Normal,
                now
            ),
            [candidate(1, SleepReason::Inactive)],
            "{level:?}"
        );
    }
}

#[test]
fn memory_saver_off_sleeps_nothing_even_under_pressure() {
    let now = clock();
    let config = SleepConfig {
        memory_saver: false,
        ..SleepConfig::default()
    };
    let tabs = [background(1, LONG, now)];

    assert!(sleep_candidates(&tabs, config, MemoryPressure::Critical, now).is_empty());
    assert_eq!(
        next_sleep_due(&tabs, config, MemoryPressure::Critical, now),
        None
    );
}

#[test]
fn every_exemption_keeps_a_tab_awake() {
    let now = clock();
    let config = SleepConfig::default();
    let mut pinned = background(1, LONG, now);
    pinned.pinned = true;
    let mut audio = background(2, LONG, now);
    audio.playing_audio = true;
    let mut capture = background(3, LONG, now);
    capture.capturing = true;
    let mut download = background(4, LONG, now);
    download.downloading = true;
    let mut kept = background(5, LONG, now);
    kept.kept_active = true;
    let mut form = background(6, LONG, now);
    form.last_input = Some(now - Duration::from_secs(60));
    let mut media = background(7, LONG, now);
    media.media_playing = true;

    for (tab, exemption) in [
        (pinned, SleepExemption::Pinned),
        (audio, SleepExemption::PlayingAudio),
        (media, SleepExemption::PlayingMedia),
        (capture, SleepExemption::Capture),
        (download, SleepExemption::Download),
        (kept, SleepExemption::KeptActive),
        (form, SleepExemption::FormInput),
    ] {
        assert_eq!(tab.exemption(now), Some(exemption));
        assert!(
            sleep_candidates(&[tab], config, MemoryPressure::Critical, now).is_empty(),
            "{exemption:?}"
        );
    }
}

#[test]
fn exemption_order_is_pinned_then_audio_then_capture() {
    let now = clock();
    let tab = SleepInputs {
        pinned: true,
        playing_audio: true,
        capturing: true,
        downloading: true,
        kept_active: true,
        last_input: Some(now),
        ..background(1, LONG, now)
    };

    assert_eq!(tab.exemption(now), Some(SleepExemption::Pinned));
}

#[test]
fn form_input_exemption_expires_after_the_grace() {
    let now = clock();
    let config = SleepConfig::default();
    let tab = SleepInputs {
        last_input: Some(now),
        ..background(1, LONG, now)
    };

    assert!(
        sleep_candidates(
            &[tab],
            config,
            MemoryPressure::Normal,
            now + FORM_INPUT_GRACE - Duration::from_millis(1)
        )
        .is_empty()
    );
    assert_eq!(
        sleep_candidates(
            &[tab],
            config,
            MemoryPressure::Normal,
            now + FORM_INPUT_GRACE
        ),
        [candidate(1, SleepReason::Inactive)]
    );
}

#[test]
fn playing_media_is_exempt_even_when_muted() {
    let now = clock();
    // Muted or silent media is not audible, but unloading it would stop it and lose its place.
    let tab = SleepInputs {
        media_playing: true,
        ..background(1, LONG, now)
    };

    assert_eq!(tab.exemption(now), Some(SleepExemption::PlayingMedia));
    assert!(
        sleep_candidates(
            &[tab],
            SleepConfig::default(),
            MemoryPressure::Critical,
            now
        )
        .is_empty()
    );
    assert_eq!(
        next_sleep_due(&[tab], SleepConfig::default(), MemoryPressure::Normal, now),
        None,
        "no deadline: playing media does not expire"
    );
}

#[test]
fn a_dirty_form_never_sleeps() {
    let now = clock();
    let tab = SleepInputs {
        // Well past the heuristic grace: only the dirty-form signal still guards it.
        last_input: Some(now - FORM_INPUT_GRACE - Duration::from_secs(1)),
        form_dirty: true,
        ..background(1, LONG, now)
    };

    assert_eq!(tab.exemption(now), Some(SleepExemption::UnsavedForm));
    assert!(
        sleep_candidates(
            &[tab],
            SleepConfig::default(),
            MemoryPressure::Critical,
            now
        )
        .is_empty()
    );
    assert_eq!(
        next_sleep_due(&[tab], SleepConfig::default(), MemoryPressure::Normal, now),
        None
    );
}

#[test]
fn the_energy_cap_shortens_the_timer() {
    let now = clock();
    for (energy, cap) in [
        (EnergySaverLevel::Balanced, ENERGY_BALANCED_SLEEP_TIMEOUT),
        (EnergySaverLevel::Maximum, ENERGY_MAXIMUM_SLEEP_TIMEOUT),
    ] {
        let config = SleepConfig {
            level: MemorySaverLevel::Moderate,
            energy,
            ..SleepConfig::default()
        };
        assert_eq!(config.sleep_timeout(), cap);
        assert!(
            sleep_candidates(
                &[background(1, cap - Duration::from_millis(1), now)],
                config,
                MemoryPressure::Normal,
                now
            )
            .is_empty()
        );
        assert_eq!(
            sleep_candidates(
                &[background(1, cap, now)],
                config,
                MemoryPressure::Normal,
                now
            ),
            [candidate(1, SleepReason::Inactive)]
        );
    }

    let never_longer = SleepConfig {
        level: MemorySaverLevel::Maximum,
        energy: EnergySaverLevel::Balanced,
        ..SleepConfig::default()
    };
    assert_eq!(never_longer.sleep_timeout(), MAXIMUM_SLEEP_TIMEOUT);
    let off = SleepConfig {
        level: MemorySaverLevel::Moderate,
        energy: EnergySaverLevel::Off,
        ..SleepConfig::default()
    };
    assert_eq!(off.sleep_timeout(), MODERATE_SLEEP_TIMEOUT);
}

#[test]
fn a_memory_warning_sleeps_old_background_tabs_early() {
    let now = clock();
    let young = background(1, PRESSURE_SLEEP_AGE - Duration::from_millis(1), now);
    let old = background(2, PRESSURE_SLEEP_AGE, now);

    assert_eq!(
        sleep_candidates(
            &[young, old],
            SleepConfig::default(),
            MemoryPressure::Warning,
            now
        ),
        [candidate(2, SleepReason::MemoryWarning)]
    );
}

#[test]
fn a_memory_critical_warning_sleeps_every_eligible_background_tab() {
    let now = clock();
    let fresh = background(1, Duration::from_millis(1), now);
    let exempt = SleepInputs {
        pinned: true,
        ..background(2, LONG, now)
    };

    assert_eq!(
        sleep_candidates(
            &[fresh, exempt],
            SleepConfig::default(),
            MemoryPressure::Critical,
            now
        ),
        [candidate(1, SleepReason::MemoryCritical)]
    );
}

#[test]
fn candidates_are_oldest_first_with_ties_by_tab_id() {
    let now = clock();
    let tabs = [
        background(3, Duration::from_secs(40 * 60), now),
        background(2, Duration::from_secs(2 * 60 * 60), now),
        background(1, Duration::from_secs(40 * 60), now),
    ];

    assert_eq!(
        ids(&sleep_candidates(
            &tabs,
            SleepConfig::default(),
            MemoryPressure::Normal,
            now
        )),
        [2, 1, 3]
    );
}

#[test]
fn a_sleeping_tab_is_not_returned() {
    let now = clock();
    let tab = SleepInputs {
        sleeping: true,
        ..background(1, LONG, now)
    };

    assert!(
        sleep_candidates(
            &[tab],
            SleepConfig::default(),
            MemoryPressure::Critical,
            now
        )
        .is_empty()
    );
}

#[test]
fn next_sleep_due_is_the_earliest_deadline() {
    let now = clock();
    let config = SleepConfig::default();
    let tab = background(1, Duration::from_secs(60), now);

    assert_eq!(
        next_sleep_due(&[tab], config, MemoryPressure::Normal, now),
        Some(now + BALANCED_SLEEP_TIMEOUT - Duration::from_secs(60))
    );
    assert_eq!(
        next_sleep_due(&[tab], config, MemoryPressure::Warning, now),
        Some(now + PRESSURE_SLEEP_AGE - Duration::from_secs(60))
    );
    assert_eq!(
        next_sleep_due(&[tab], config, MemoryPressure::Critical, now),
        Some(now),
        "sleeps at once"
    );

    let overdue = background(1, LONG, now);
    assert!(
        next_sleep_due(&[overdue], config, MemoryPressure::Normal, now)
            .is_some_and(|due| due <= now),
        "a deadline in the past is returned, not dropped"
    );
}

#[test]
fn next_sleep_due_waits_for_the_form_grace() {
    let now = clock();
    let config = SleepConfig::default();
    // Backgrounded for 3 h, but input just now: only the grace keeps it awake.
    let tab = SleepInputs {
        last_input: Some(now),
        ..background(1, Duration::from_secs(3 * 60 * 60), now)
    };

    assert_eq!(tab.exemption(now), Some(SleepExemption::FormInput));
    for pressure in [
        MemoryPressure::Normal,
        MemoryPressure::Warning,
        MemoryPressure::Critical,
    ] {
        assert_eq!(
            next_sleep_due(&[tab], config, pressure, now),
            Some(now + FORM_INPUT_GRACE),
            "{pressure:?}: a deadline, not None"
        );
    }
    assert!(
        sleep_candidates(&[tab], config, MemoryPressure::Normal, now).is_empty(),
        "not a candidate yet"
    );
    assert_eq!(
        sleep_candidates(
            &[tab],
            config,
            MemoryPressure::Normal,
            now + FORM_INPUT_GRACE
        ),
        [candidate(1, SleepReason::Inactive)],
        "the deadline is when the candidate appears"
    );

    // The timeout can be the later of the two: input 9 min ago, backgrounded 1 min ago.
    let early_input = SleepInputs {
        last_input: Some(now - (FORM_INPUT_GRACE - Duration::from_secs(60))),
        ..background(1, Duration::from_secs(60), now)
    };
    assert_eq!(
        next_sleep_due(&[early_input], config, MemoryPressure::Normal, now),
        Some(now + BALANCED_SLEEP_TIMEOUT - Duration::from_secs(60)),
        "the timeout, not the grace end"
    );
}

#[test]
fn may_sleep_now_rechecks_a_snapshot_before_unloading() {
    let now = clock();
    let config = SleepConfig::default();
    let tab = background(1, BALANCED_SLEEP_TIMEOUT, now);
    assert_eq!(
        may_sleep_now(&tab, config, MemoryPressure::Normal, now),
        Some(SleepReason::Inactive)
    );

    // Media starts after the candidate list was computed.
    let playing = SleepInputs {
        media_playing: true,
        ..tab
    };
    assert_eq!(
        may_sleep_now(&playing, config, MemoryPressure::Normal, now),
        None,
        "the snapshot is stale"
    );
    assert_eq!(
        may_sleep_now(
            &tab,
            SleepConfig {
                memory_saver: false,
                ..config
            },
            MemoryPressure::Normal,
            now
        ),
        None
    );
    assert_eq!(
        may_sleep_now(
            &SleepInputs {
                sleeping: true,
                ..tab
            },
            config,
            MemoryPressure::Normal,
            now
        ),
        None
    );
    assert_eq!(
        may_sleep_now(
            &background(2, Duration::from_secs(1), now),
            config,
            MemoryPressure::Critical,
            now
        ),
        Some(SleepReason::MemoryCritical),
        "a fresh background tab under critical pressure"
    );
}

#[test]
fn a_restored_tab_may_sleep_after_its_grace_but_not_before() {
    let now = clock();
    // A restored session cannot keep `Instant`s: both clocks start at `now`.
    let restored = restored_clock(false, now);
    assert_eq!(restored.background_since, Some(now), "not never");
    assert_eq!(restored.last_input, Some(now), "the form guard is kept");
    let tab = SleepInputs {
        background_since: restored.background_since,
        last_input: restored.last_input,
        ..active(1)
    };

    // A 5 min Energy cap would sleep it at once, but the grace outlives the cap.
    let capped = SleepConfig {
        energy: EnergySaverLevel::Maximum,
        ..SleepConfig::default()
    };
    assert!(
        sleep_candidates(
            &[tab],
            capped,
            MemoryPressure::Normal,
            now + ENERGY_MAXIMUM_SLEEP_TIMEOUT
        )
        .is_empty(),
        "the form grace is never lost"
    );
    assert_eq!(
        sleep_candidates(
            &[tab],
            capped,
            MemoryPressure::Normal,
            now + FORM_INPUT_GRACE
        ),
        [candidate(1, SleepReason::Inactive)]
    );
    assert_eq!(
        sleep_candidates(
            &[tab],
            SleepConfig::default(),
            MemoryPressure::Normal,
            now + BALANCED_SLEEP_TIMEOUT
        ),
        [candidate(1, SleepReason::Inactive)],
        "it may sleep after the timeout"
    );

    let selected = restored_clock(true, now);
    assert_eq!(
        selected.background_since, None,
        "the selected tab is active"
    );
}

#[test]
fn a_clock_that_goes_backwards_never_sleeps() {
    let now = clock();
    let future = now + Duration::from_secs(60);
    let tab = SleepInputs {
        background_since: Some(future),
        last_input: Some(future),
        ..active(1)
    };

    assert_eq!(tab.exemption(now), Some(SleepExemption::FormInput));
    assert!(
        sleep_candidates(&[tab], SleepConfig::default(), MemoryPressure::Normal, now).is_empty()
    );
    let quiet = SleepInputs {
        background_since: Some(future),
        ..active(1)
    };
    assert!(
        sleep_candidates(
            &[quiet],
            SleepConfig::default(),
            MemoryPressure::Normal,
            now
        )
        .is_empty()
    );
}
