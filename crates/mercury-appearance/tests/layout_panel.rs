// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Appearance section's pure half (brief decisions D4 to D8): what each control shows for the
//! stored settings, and what a switch or a choice does to them. Every value a control can reach
//! must survive `Settings::validated()` untouched.

use mercury_appearance::panels::layout_panel::{
    Choice, Control, LayoutPanel, layout_panel, set_choice, set_switch,
};
use mercury_settings::{AppearanceSettings, DockStart, LAYOUT_CLASSIC, LAYOUT_MERCURY, Settings};

/// The note of D4, word for word.
use mercury_appearance::panels::INTERFACE_NOTE as NOTE;

const MERCURY_DOCK_NOTE: &str = "A planet for each tab group, at the bottom of the page. It gets smaller while you scroll or type.";
const CLASSIC_DOCK_NOTE: &str =
    "Optional in Classic, which has the tab strip. Off unless you turn it on.";

/// Settings that chose Classic and nothing else.
fn classic() -> AppearanceSettings {
    let mut settings = AppearanceSettings::default();
    assert!(set_choice(&mut settings, Choice::Layout, 1));
    settings
}

/// What `Settings::validated()` makes of `appearance`: it must report nothing and change nothing.
fn assert_survives_validation(appearance: &AppearanceSettings, what: &str) {
    let settings = Settings {
        appearance: appearance.clone(),
        ..Settings::default()
    };
    let (validated, repairs) = settings.validated();
    assert!(repairs.is_empty(), "{what}: repaired {repairs:?}");
    assert_eq!(&validated.appearance, appearance, "{what}");
}

// --- What the defaults show ---

#[test]
fn the_defaults_show_mercury_with_every_control_on() {
    let panel = layout_panel(&AppearanceSettings::default(), true);

    assert_eq!(panel.layout_index, 0);
    assert!(panel.dock);
    assert_eq!(panel.dock_note, MERCURY_DOCK_NOTE);
    assert_eq!(
        panel.dock_starts_index, 0,
        "the tab bar starts at its full size"
    );
    assert!(panel.keys);
}

#[test]
fn the_note_is_the_one_of_d4_and_empty_exactly_when_the_interface_is_live() {
    let appearance = AppearanceSettings::default();
    assert_eq!(layout_panel(&appearance, false).note, NOTE);
    assert_eq!(layout_panel(&appearance, true).note, "");

    // Whatever the settings are, nothing else decides it.
    let mut other = classic();
    set_switch(&mut other, Control::Keys, false);
    assert_eq!(layout_panel(&other, false).note, NOTE);
    assert_eq!(layout_panel(&other, true).note, "");
}

#[test]
fn the_live_flag_changes_the_note_and_nothing_else() {
    let appearance = classic();
    let mut live = layout_panel(&appearance, true);
    let not_live = layout_panel(&appearance, false);
    assert_ne!(live, not_live);
    live.note.clone_from(&not_live.note);
    assert_eq!(live, not_live);
}

// --- The tab bar, per layout (D5) ---

#[test]
fn under_classic_the_dock_switch_shows_its_own_field_off_by_default_with_the_classic_note() {
    let panel = layout_panel(&classic(), true);

    assert_eq!(panel.layout_index, 1);
    assert!(!panel.dock, "dock_in_classic is off by default");
    assert_eq!(panel.dock_note, CLASSIC_DOCK_NOTE);
    // Everything but the tab bar reads as it does under Mercury.
    let mercury = layout_panel(&AppearanceSettings::default(), true);
    assert_eq!(
        LayoutPanel {
            layout_index: 0,
            dock: true,
            dock_note: MERCURY_DOCK_NOTE.to_owned(),
            ..panel
        },
        mercury
    );
}

#[test]
fn the_dock_switch_writes_only_the_field_of_the_layout_that_is_chosen() {
    // Mercury: `dock`.
    let mut settings = AppearanceSettings::default();
    set_switch(&mut settings, Control::Dock, false);
    assert!(!settings.tab_groups.dock);
    assert!(
        !settings.tab_groups.dock_in_classic,
        "Classic's field is untouched"
    );
    let mut expected = AppearanceSettings::default();
    expected.tab_groups.dock = false;
    assert_eq!(settings, expected, "nothing else changed");

    // Classic: `dock_in_classic`.
    let mut settings = classic();
    set_switch(&mut settings, Control::Dock, true);
    assert!(settings.tab_groups.dock_in_classic);
    assert!(settings.tab_groups.dock, "Mercury's field is untouched");
    let mut expected = classic();
    expected.tab_groups.dock_in_classic = true;
    assert_eq!(settings, expected, "nothing else changed");
}

#[test]
fn each_layout_remembers_its_own_dock_choice_when_the_layouts_are_switched() {
    let mut settings = AppearanceSettings::default();
    set_switch(&mut settings, Control::Dock, false); // Mercury: off
    assert!(set_choice(&mut settings, Choice::Layout, 1));
    assert!(
        !layout_panel(&settings, true).dock,
        "Classic shows its own (off)"
    );
    set_switch(&mut settings, Control::Dock, true); // Classic: on
    assert!(layout_panel(&settings, true).dock);

    assert!(set_choice(&mut settings, Choice::Layout, 0));
    let panel = layout_panel(&settings, true);
    assert!(
        !panel.dock,
        "back in Mercury, its choice (off) is unchanged"
    );
    assert_eq!(panel.dock_note, MERCURY_DOCK_NOTE);

    assert!(set_choice(&mut settings, Choice::Layout, 1));
    assert!(layout_panel(&settings, true).dock, "and Classic's (on) too");
}

#[test]
fn an_unknown_stored_layout_reads_and_writes_as_mercury() {
    // Settings that did not come through `validated()` (a later version's layout).
    let mut settings = AppearanceSettings {
        layout: "future".to_owned(),
        ..AppearanceSettings::default()
    };
    let panel = layout_panel(&settings, true);
    assert_eq!(panel.layout_index, 0);
    assert!(panel.dock);
    assert_eq!(panel.dock_note, MERCURY_DOCK_NOTE);

    set_switch(&mut settings, Control::Dock, false);
    assert!(!settings.tab_groups.dock);
    assert!(!settings.tab_groups.dock_in_classic);
    assert_eq!(
        settings.layout, "future",
        "a switch never rewrites the layout"
    );
}

// --- Names ---

#[test]
fn control_names_round_trip_and_are_the_strings_the_slint_side_sends() {
    let names: Vec<&str> = Control::ALL.iter().map(|control| control.name()).collect();
    assert_eq!(names, ["dock", "keys"]);
    for control in Control::ALL {
        assert_eq!(Control::from_name(control.name()), Some(control));
    }
}

#[test]
fn choice_names_round_trip_and_are_the_strings_the_slint_side_sends() {
    let names: Vec<&str> = Choice::ALL.iter().map(|choice| choice.name()).collect();
    assert_eq!(names, ["layout", "dock-starts", "palette"]);
    for choice in Choice::ALL {
        assert_eq!(Choice::from_name(choice.name()), Some(choice));
    }
}

#[test]
fn unknown_names_are_none_and_a_name_of_the_other_kind_is_not_taken() {
    for name in [
        "",
        " ",
        "Dock",
        "DOCK",
        " dock",
        "dock ",
        "ring",
        "orbit",
        "dial",
        "dial-corner",
        "dock_starts",
        "show-home-button",
        "layouts",
        "dock\0",
        "doc",
        "keys ",
    ] {
        assert_eq!(Control::from_name(name), None, "{name:?}");
        assert_eq!(Choice::from_name(name), None, "{name:?}");
    }
    // A switch's name is not a choice's and the other way round.
    for control in Control::ALL {
        assert_eq!(Choice::from_name(control.name()), None);
    }
    for choice in Choice::ALL {
        assert_eq!(Control::from_name(choice.name()), None);
    }
}

// --- Switches ---

#[test]
fn the_keys_switch_writes_its_own_field_and_nothing_else() {
    let before = AppearanceSettings::default();
    assert!(before.tab_groups.keys.enabled, "the keys start on");

    let mut settings = before.clone();
    set_switch(&mut settings, Control::Keys, false);
    let mut expected = before.clone();
    expected.tab_groups.keys.enabled = false;
    assert_eq!(settings, expected);

    set_switch(&mut settings, Control::Keys, true);
    assert_eq!(settings, before);
    // Turning on what is on changes nothing.
    set_switch(&mut settings, Control::Keys, true);
    assert_eq!(settings, before);
}

#[test]
fn a_switch_never_touches_the_page_zoom_theme_or_palettes() {
    let mut settings = AppearanceSettings {
        default_zoom_percent: 125,
        show_home_button: true,
        ..AppearanceSettings::default()
    };
    let before = settings.clone();
    for control in Control::ALL {
        set_switch(&mut settings, control, false);
        set_switch(&mut settings, control, true);
    }
    assert_eq!(settings.default_zoom_percent, before.default_zoom_percent);
    assert_eq!(settings.show_home_button, before.show_home_button);
    assert_eq!(settings.theme, before.theme);
    assert_eq!(settings.palette_light, before.palette_light);
    assert_eq!(settings.palette_dark, before.palette_dark);
    assert_eq!(
        settings.tab_groups.keys.hold_ms,
        before.tab_groups.keys.hold_ms
    );
}

// --- Choices ---

#[test]
fn the_layout_choice_stores_the_layout_id() {
    let mut settings = AppearanceSettings::default();
    assert!(set_choice(&mut settings, Choice::Layout, 1));
    assert_eq!(settings.layout, LAYOUT_CLASSIC);
    assert_eq!(layout_panel(&settings, true).layout_index, 1);
    assert!(set_choice(&mut settings, Choice::Layout, 0));
    assert_eq!(settings.layout, LAYOUT_MERCURY);
    assert_eq!(settings, AppearanceSettings::default());
}

#[test]
fn the_dock_starts_choice_is_open_then_shrunk() {
    let mut settings = AppearanceSettings::default();
    assert!(set_choice(&mut settings, Choice::DockStarts, 1));
    assert_eq!(settings.tab_groups.dock_starts, DockStart::Shrunk);
    assert_eq!(layout_panel(&settings, true).dock_starts_index, 1);
    assert!(set_choice(&mut settings, Choice::DockStarts, 0));
    assert_eq!(settings.tab_groups.dock_starts, DockStart::Open);
    assert_eq!(layout_panel(&settings, true).dock_starts_index, 0);
}

#[test]
fn an_index_outside_the_list_returns_false_and_changes_nothing() {
    for start in [AppearanceSettings::default(), classic()] {
        for (choice, len) in [
            (Choice::Layout, 2),
            (Choice::DockStarts, 2),
            (
                Choice::Palette,
                mercury_appearance::palettes::selectable().count(),
            ),
        ] {
            for index in [len, len + 1, 100, usize::MAX] {
                let mut settings = start.clone();
                assert!(
                    !set_choice(&mut settings, choice, index),
                    "{choice:?} {index}"
                );
                assert_eq!(settings, start, "{choice:?} {index} changed something");
            }
        }
    }
}

// --- Every reachable value is valid ---

/// Settings to start from: the defaults, Classic, all off, another zoom, a small tab bar.
fn starting_points() -> Vec<AppearanceSettings> {
    let mut all_off = AppearanceSettings::default();
    for control in Control::ALL {
        set_switch(&mut all_off, control, false);
    }
    let mut zoomed = classic();
    zoomed.default_zoom_percent = 125;
    let mut small = AppearanceSettings::default();
    assert!(set_choice(&mut small, Choice::DockStarts, 1));
    vec![
        AppearanceSettings::default(),
        classic(),
        all_off,
        zoomed,
        small,
    ]
}

#[test]
fn every_switch_and_choice_from_every_starting_point_passes_validation_with_no_repair() {
    for start in starting_points() {
        assert_survives_validation(&start, "the starting point");
        for control in Control::ALL {
            for on in [false, true] {
                let mut settings = start.clone();
                set_switch(&mut settings, control, on);
                assert_survives_validation(&settings, &format!("{control:?} {on}"));
            }
        }
        for choice in Choice::ALL {
            for index in 0..8 {
                let mut settings = start.clone();
                let taken = set_choice(&mut settings, choice, index);
                assert_survives_validation(&settings, &format!("{choice:?} {index} ({taken})"));
            }
        }
    }
}

/// A small deterministic generator, so the walk below is the same on every run.
struct Walk(u64);

impl Walk {
    fn next(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(bound).expect("a small bound")).expect("fits")
    }
}

#[test]
fn a_long_random_walk_over_the_controls_never_leaves_a_value_validation_would_repair() {
    let mut walk = Walk(0x9E37_79B9_7F4A_7C15);
    let mut settings = AppearanceSettings::default();
    for step in 0..3000 {
        let before = settings.clone();
        if walk.next(2) == 0 {
            let control = Control::ALL[walk.next(Control::ALL.len())];
            set_switch(&mut settings, control, walk.next(2) == 0);
        } else {
            let choice = Choice::ALL[walk.next(Choice::ALL.len())];
            let taken = set_choice(&mut settings, choice, walk.next(8));
            if !taken {
                assert_eq!(
                    settings, before,
                    "step {step}: a refused choice changed things"
                );
            }
        }
        assert_survives_validation(&settings, &format!("step {step}"));

        // The panel always agrees with the settings, in both modes.
        let panel = layout_panel(&settings, walk.next(2) == 0);
        assert_eq!(panel.keys, settings.tab_groups.keys.enabled, "step {step}");
        let dock = if panel.layout_index == 0 {
            settings.tab_groups.dock
        } else {
            settings.tab_groups.dock_in_classic
        };
        assert_eq!(panel.dock, dock, "step {step}");
    }
}
