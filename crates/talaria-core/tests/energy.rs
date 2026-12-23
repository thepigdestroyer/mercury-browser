// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Energy saver level and the App Nap activity decision (energy-2 lane).

use talaria_core::{
    ActivityReason, AppNapInputs, ENERGY_BALANCED_SLEEP_TIMEOUT, ENERGY_MAXIMUM_SLEEP_TIMEOUT,
    EnergySaverInputs, EnergySaverLevel, WindowCover,
};

#[test]
fn the_energy_level_follows_power_and_the_switch() {
    let cases = [
        (
            EnergySaverInputs {
                enabled: false,
                low_power_mode: true,
                on_battery: true,
            },
            EnergySaverLevel::Off,
        ),
        (
            EnergySaverInputs {
                enabled: true,
                low_power_mode: true,
                on_battery: false,
            },
            EnergySaverLevel::Maximum,
        ),
        (
            EnergySaverInputs {
                enabled: true,
                low_power_mode: true,
                on_battery: true,
            },
            EnergySaverLevel::Maximum,
        ),
        (
            EnergySaverInputs {
                enabled: true,
                low_power_mode: false,
                on_battery: true,
            },
            EnergySaverLevel::Balanced,
        ),
        (
            EnergySaverInputs {
                enabled: true,
                low_power_mode: false,
                on_battery: false,
            },
            EnergySaverLevel::Off,
        ),
    ];

    for (inputs, level) in cases {
        assert_eq!(inputs.level(), level, "{inputs:?}");
    }
}

#[test]
fn the_sleep_cap_by_level() {
    assert_eq!(EnergySaverLevel::Off.sleep_cap(), None);
    assert_eq!(
        EnergySaverLevel::Balanced.sleep_cap(),
        Some(ENERGY_BALANCED_SLEEP_TIMEOUT)
    );
    assert_eq!(
        EnergySaverLevel::Maximum.sleep_cap(),
        Some(ENERGY_MAXIMUM_SLEEP_TIMEOUT)
    );
    let inputs = EnergySaverInputs {
        enabled: true,
        low_power_mode: true,
        on_battery: true,
    };
    assert_eq!(inputs.sleep_cap(), Some(ENERGY_MAXIMUM_SLEEP_TIMEOUT));
}

#[test]
fn audio_capture_or_download_keeps_a_hidden_app_active() {
    for cover in [WindowCover::Occluded, WindowCover::Minimised] {
        for (inputs, reason) in [
            (
                AppNapInputs {
                    cover,
                    playing_audio: true,
                    ..AppNapInputs::default()
                },
                ActivityReason::PlayingAudio,
            ),
            (
                AppNapInputs {
                    cover,
                    capturing: true,
                    ..AppNapInputs::default()
                },
                ActivityReason::Capture,
            ),
            (
                AppNapInputs {
                    cover,
                    downloading: true,
                    ..AppNapInputs::default()
                },
                ActivityReason::Download,
            ),
        ] {
            assert_eq!(inputs.activity(), Some(reason), "{cover:?}");
        }
    }
}

#[test]
fn a_visible_window_needs_no_activity_assertion() {
    let inputs = AppNapInputs {
        cover: WindowCover::Uncovered,
        playing_audio: true,
        capturing: true,
        downloading: true,
    };

    assert_eq!(inputs.activity(), None);
}

#[test]
fn a_covered_quiet_window_may_nap() {
    let inputs = AppNapInputs {
        cover: WindowCover::Occluded,
        ..AppNapInputs::default()
    };

    assert_eq!(inputs.activity(), None);
}

#[test]
fn audio_wins_over_capture_and_download() {
    let inputs = AppNapInputs {
        cover: WindowCover::Minimised,
        playing_audio: true,
        capturing: true,
        downloading: true,
    };

    assert_eq!(inputs.activity(), Some(ActivityReason::PlayingAudio));
}
