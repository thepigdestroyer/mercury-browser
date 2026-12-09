// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Which background tabs may sleep, and when (energy-2 lane). The clock is the `now`
//! argument: every test adds `Duration`s to one `Instant`, so none sleeps.

use std::time::{Duration, Instant};

use talaria_core::{
    BALANCED_SLEEP_TIMEOUT, ENERGY_BALANCED_SLEEP_TIMEOUT, ENERGY_MAXIMUM_SLEEP_TIMEOUT,
    EnergySaverLevel, FORM_INPUT_GRACE, MAXIMUM_SLEEP_TIMEOUT, MODERATE_SLEEP_TIMEOUT,
    MemoryPressure, MemorySaverLevel, PRESSURE_SLEEP_AGE, SleepCandidate, SleepConfig,
    SleepExemption, SleepInputs, SleepReason, TabId, next_sleep_due, sleep_candidates,
};

const LONG: Duration = Duration::from_secs(10 * 60 * 60);

fn active(id: u64) -> SleepInputs {
    SleepInputs {
        tab: TabId::new(id),
        background_since: None,
        sleeping: false,
        pinned: false,
        playing_audio: false,
        capturing: false,
        downloading: false,
        last_input: None,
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
    let now = Instant::now();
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
    let now = Instant::now();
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
    let now = Instant::now();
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
    let now = Instant::now();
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
    let now = Instant::now();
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

    for (tab, exemption) in [
        (pinned, SleepExemption::Pinned),
        (audio, SleepExemption::PlayingAudio),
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
    let now = Instant::now();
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
    let now = Instant::now();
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
fn the_energy_cap_shortens_the_timer() {
    let now = Instant::now();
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
    let now = Instant::now();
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
    let now = Instant::now();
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
    let now = Instant::now();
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
    let now = Instant::now();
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
    let now = Instant::now();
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
fn a_clock_that_goes_backwards_never_sleeps() {
    let now = Instant::now();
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
