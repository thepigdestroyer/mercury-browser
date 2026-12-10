// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `new_tab` and `startup_pages`: their defaults, the repair of hand-edited values, and the
//! bounded decode of a start-up list longer than the limit.

use std::fs;

use mercury_settings::{
    Loaded, MAX_STARTUP_PAGES, NewTabSettings, Repair, Settings, SettingsStore, background_colour,
};

fn load_text(text: &str) -> Loaded<Settings> {
    let dir = tempfile::tempdir().expect("a temporary directory");
    fs::write(dir.path().join("settings.json"), text).expect("seed the file");
    SettingsStore::new(dir.path())
        .load()
        .expect("loading should not fail")
}

fn ok(loaded: Loaded<Settings>) -> (Settings, Vec<Repair>) {
    match loaded {
        Loaded::Ok { value, repairs } => (value, repairs),
        other => panic!("expected the file to load, got {other:?}"),
    }
}

fn fields(repairs: &[Repair]) -> Vec<&str> {
    repairs.iter().map(|repair| repair.field).collect()
}

#[test]
fn the_defaults_are_the_start_page_with_no_start_up_pages() {
    let settings = Settings::default();
    assert!(settings.startup_pages.is_empty());
    assert_eq!(settings.new_tab, NewTabSettings::default());
    assert_eq!(settings.new_tab.custom_url, "");
    assert_eq!(settings.new_tab.background_colour, "");
    assert_eq!(settings.new_tab.background_image, None);
}

#[test]
fn a_file_without_the_new_fields_keeps_their_defaults() {
    let (settings, repairs) = ok(load_text(
        r#"{"format_version": 1, "homepage": "https://a.test/"}"#,
    ));
    assert_eq!(settings.homepage, "https://a.test/");
    assert_eq!(settings.new_tab, NewTabSettings::default());
    assert!(settings.startup_pages.is_empty());
    assert!(repairs.is_empty(), "{repairs:?}");
}

#[test]
fn the_new_tab_settings_are_written_and_read_back() {
    let mut settings = Settings::default();
    settings.new_tab.custom_url = "about:blank".to_owned();
    settings.new_tab.background_colour = "#aabbcc".to_owned();
    settings.new_tab.background_image = Some(std::path::PathBuf::from("/tmp/bg.png"));
    settings.startup_pages = vec!["https://a.test/".to_owned()];

    let json = serde_json::to_string(&settings).expect("serialise");
    let back: Settings = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(back, settings);
}

#[test]
fn refused_values_are_cleared_and_canonical_ones_rewritten() {
    let (settings, repairs) = ok(load_text(
        r##"{"new_tab": {"custom_url": "https://A.test", "background_colour": "#AABBCC",
                        "background_image": "relative.png"},
            "startup_pages": ["https://a.test", "nonsense", "https://a.test", "https://b.test/"]}"##,
    ));
    assert_eq!(settings.new_tab.custom_url, "https://a.test/");
    assert_eq!(settings.new_tab.background_colour, "#aabbcc");
    assert_eq!(settings.new_tab.background_image, None);
    assert_eq!(
        settings.startup_pages,
        ["https://a.test/", "https://b.test/"]
    );
    let repaired = fields(&repairs);
    for field in [
        "new_tab.custom_url",
        "new_tab.background_colour",
        "new_tab.background_image",
        "startup_pages",
    ] {
        assert!(repaired.contains(&field), "{field} in {repaired:?}");
    }
}

#[test]
fn a_start_up_list_longer_than_the_limit_is_bounded_at_decode() {
    let pages: Vec<String> = (0..500)
        .map(|i| format!("\"https://p{i}.test/\""))
        .collect();
    let text = format!(
        r#"{{"format_version": 1, "startup_pages": [{}]}}"#,
        pages.join(",")
    );
    let (settings, repairs) = ok(load_text(&text));
    assert_eq!(settings.startup_pages.len(), MAX_STARTUP_PAGES);
    assert_eq!(settings.startup_pages[0], "https://p0.test/");
    let repair = repairs
        .iter()
        .find(|repair| repair.field == "startup_pages")
        .expect("a counted repair");
    assert!(
        repair.reason.contains("490"),
        "the skipped pages are counted: {}",
        repair.reason
    );
}

#[test]
fn an_empty_start_up_page_is_dropped_so_it_cannot_open_a_blank_tab() {
    let (settings, repairs) = ok(load_text(
        r#"{"startup_pages": ["", "https://a.test/", ""]}"#,
    ));
    assert_eq!(settings.startup_pages, ["https://a.test/"]);
    let repair = repairs
        .iter()
        .find(|repair| repair.field == "startup_pages")
        .expect("a counted repair");
    assert!(repair.reason.contains("dropped 2"), "{}", repair.reason);
}

#[test]
fn a_javascript_custom_url_is_refused() {
    let (settings, repairs) = ok(load_text(
        r#"{"new_tab": {"custom_url": "javascript:alert(1)"}}"#,
    ));
    assert_eq!(settings.new_tab.custom_url, "");
    assert!(fields(&repairs).contains(&"new_tab.custom_url"));
}

#[test]
fn only_a_hex_colour_is_kept() {
    assert_eq!(background_colour(""), Some(String::new()));
    assert_eq!(background_colour("#AABBCC"), Some("#aabbcc".to_owned()));
    assert_eq!(background_colour("#aabbcc"), Some("#aabbcc".to_owned()));
    assert_eq!(background_colour("aabbcc"), None);
    assert_eq!(background_colour("#abc"), None);
    assert_eq!(background_colour("#gggggg"), None);
    assert_eq!(background_colour("blue"), None);
}
