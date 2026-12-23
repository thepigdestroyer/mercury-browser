// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! W2-4: the Tabs settings section round trips, defaults, and caps its saved group presets.

use mercury_settings::{
    AutoCloseAfter, MAX_SAVED_GROUP_PRESETS, NewTabPosition, SavedGroupPreset, Settings,
    TabSettings,
};

#[test]
fn the_tabs_section_defaults_keep_todays_behaviour() {
    let tabs = TabSettings::default();
    assert_eq!(tabs.new_tab_position, NewTabPosition::End);
    assert!(!tabs.switch_to_new_tab);
    assert!(!tabs.return_to_opener);
    assert_eq!(tabs.auto_close_after, None);
    assert!(tabs.saved_group_presets.is_empty());
    // A settings file written before the section existed still loads.
    let old: Settings = serde_json::from_str("{}").expect("an empty file loads");
    assert_eq!(old.tabs, TabSettings::default());
}

#[test]
fn the_tabs_section_round_trips() {
    let mut settings = Settings::default();
    settings.tabs.new_tab_position = NewTabPosition::AfterOpener;
    settings.tabs.switch_to_new_tab = true;
    settings.tabs.return_to_opener = true;
    settings.tabs.auto_close_after = Some(AutoCloseAfter::Week);
    settings.tabs.saved_group_presets = vec![SavedGroupPreset {
        name: "Work".to_owned(),
        colour: "blue".to_owned(),
        key: Some("A".to_owned()),
    }];
    let text = serde_json::to_string(&settings).expect("serialises");
    let back: Settings = serde_json::from_str(&text).expect("reads");
    assert_eq!(back.tabs, settings.tabs);
    assert_eq!(AutoCloseAfter::Week.duration().as_secs(), 7 * 24 * 60 * 60);
}

#[test]
fn saved_group_presets_keep_a_full_length_name_and_bound_the_colour_and_key() {
    let mut settings = Settings::default();
    settings.tabs.saved_group_presets = vec![
        SavedGroupPreset {
            // Exactly the group book's 64-byte limit, in two-byte characters.
            name: "é".repeat(32),
            colour: "blue".to_owned(),
            key: Some("KeyA".to_owned()),
        },
        SavedGroupPreset {
            // Longer than a group name: cut at a character boundary, not dropped.
            name: "x".repeat(100),
            colour: "z".repeat(10_000),
            key: Some("not a key".to_owned()),
        },
    ];
    let (settings, _) = settings.validated();
    let presets = &settings.tabs.saved_group_presets;
    assert_eq!(presets.len(), 2);
    assert_eq!(presets[0].name.len(), 64);
    assert_eq!(presets[0].key.as_deref(), Some("A"));
    assert_eq!(presets[1].name.len(), 64);
    // A colour or key that is not of the stored shape is dropped, never kept unbounded.
    assert_eq!(presets[1].colour, "");
    assert_eq!(presets[1].key, None);
}

#[test]
fn saved_group_presets_are_capped_name_bounded_and_unique() {
    let mut settings = Settings::default();
    for index in 0..(MAX_SAVED_GROUP_PRESETS + 4) {
        settings.tabs.saved_group_presets.push(SavedGroupPreset {
            name: format!("Group {index}"),
            colour: "blue".to_owned(),
            key: None,
        });
    }
    // A duplicate and an empty name are dropped too.
    settings.tabs.saved_group_presets.push(SavedGroupPreset {
        name: "Group 0".to_owned(),
        colour: "red".to_owned(),
        key: None,
    });
    settings.tabs.saved_group_presets.push(SavedGroupPreset {
        name: "  ".to_owned(),
        colour: "red".to_owned(),
        key: None,
    });
    let (settings, repairs) = settings.validated();
    assert_eq!(
        settings.tabs.saved_group_presets.len(),
        MAX_SAVED_GROUP_PRESETS
    );
    assert!(
        repairs
            .iter()
            .any(|repair| repair.field == "tabs.saved_group_presets")
    );
}
