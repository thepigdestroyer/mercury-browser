// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use std::fs;

use mercury_settings::{
    ClearOnExit, DEFAULT_ENGINE_ID, KeepFinished, Loaded, Settings, SettingsStore, StartupBehavior,
    Theme,
};

const DEFAULT_FILE: &str = r#"{
  "format_version": 1,
  "startup": "new_tab",
  "startup_pages": [],
  "homepage": "",
  "new_tab": {
    "custom_url": "",
    "background_colour": "",
    "background_image": null
  },
  "search": {
    "default_engine": "duckduckgo",
    "custom_engines": [],
    "suggestions": false
  },
  "downloads": {
    "directory": null,
    "ask_where_to_save": false,
    "keep_finished": "manual",
    "file_actions": []
  },
  "appearance": {
    "theme": "system",
    "default_zoom_percent": 100,
    "show_bookmarks_bar": true,
    "show_home_button": false,
    "layout": "mercury",
    "palette_light": "signal",
    "palette_dark": "signal",
    "tab_groups": {
      "dock": true,
      "dock_in_classic": false,
      "dock_starts": "open",
      "ring": true,
      "orbit": true,
      "orbit_pinch": true,
      "dial": true,
      "dial_corner": "bottom_right",
      "snapshot_cap_mb": 128,
      "keys": {
        "enabled": true,
        "capture": "outside_text_or_hold",
        "hold_ms": 400,
        "show_beside_names": true,
        "default_sequence": "ASDFGHJKL"
      }
    }
  },
  "privacy": {
    "block_ads_and_trackers": true,
    "update_filter_lists": true,
    "https_only": false,
    "block_popups": true,
    "global_privacy_control": true,
    "block_third_party_cookies": true,
    "strip_tracking_params": true,
    "debounce_redirects": true,
    "de_amp": true,
    "clear_on_exit": {
      "history": false,
      "cookies": false,
      "cache": false
    },
    "site_data_keep_on_exit": [],
    "site_data_forget_on_close": []
  },
  "protection": {
    "level": "standard",
    "custom": {
      "ads_and_trackers": "standard",
      "social_trackers": "standard",
      "cross_site_cookies": "standard",
      "fingerprinting": "standard",
      "cryptominers": "standard",
      "cookie_banners": "standard",
      "bounce_tracking": "standard",
      "url_cleaning": "standard",
      "local_network": "standard"
    },
    "gpc": true,
    "compat_baseline": true,
    "compat_convenience": false,
    "lna": "block",
    "migrated_from_legacy": false
  },
  "passwords": {
    "offer_to_save": true,
    "never_save_origins": []
  },
  "web": {
    "experimental_web_features": true,
    "gpu_canvas": true,
    "pdf": "open_in_mercury",
    "swipe_navigation": true,
    "media_device_camera": "",
    "media_device_microphone": ""
  },
  "navigation": {
    "command_click_opens_tab": true,
    "new_tab_becomes_active": false,
    "warn_before_quitting": true
  },
  "developer": {
    "remote_debugging": false
  },
  "language": null,
  "tabs": {
    "new_tab_position": "end",
    "switch_to_new_tab": false,
    "return_to_opener": false,
    "auto_close_after": null,
    "saved_group_presets": []
  }
}
"#;

fn load_text(text: &str) -> Loaded<Settings> {
    let dir = tempfile::tempdir().expect("a temporary directory");
    fs::write(dir.path().join("settings.json"), text).expect("seed the file");
    SettingsStore::new(dir.path())
        .load()
        .expect("loading should not fail")
}

#[test]
fn the_defaults_are_the_documented_ones() {
    let settings = Settings::default();

    assert_eq!(settings.startup, StartupBehavior::NewTab);
    assert_eq!(settings.homepage, "");
    assert_eq!(settings.search.default_engine, DEFAULT_ENGINE_ID);
    assert!(settings.search.custom_engines.is_empty());
    assert!(!settings.search.suggestions, "suggestions leak keystrokes");
    assert_eq!(settings.downloads.directory, None);
    assert!(!settings.downloads.ask_where_to_save);
    assert_eq!(settings.downloads.keep_finished, KeepFinished::Manual);
    assert!(settings.downloads.file_actions.is_empty());
    assert_eq!(settings.appearance.theme, Theme::System);
    assert_eq!(settings.appearance.default_zoom_percent, 100);
    assert!(settings.appearance.show_bookmarks_bar);
    assert!(!settings.appearance.show_home_button);
    assert_eq!(settings.appearance.layout, "mercury");
    assert_eq!(settings.appearance.palette_light, "signal");
    assert_eq!(settings.appearance.palette_dark, "signal");
    // The tab-group defaults are listed one by one in appearance_settings.rs.
    assert!(settings.appearance.tab_groups.dial);
    assert!(settings.privacy.block_ads_and_trackers);
    assert!(settings.privacy.update_filter_lists);
    assert!(!settings.privacy.https_only);
    assert!(settings.privacy.block_popups);
    assert!(settings.privacy.global_privacy_control);
    // Owner decision O-18: "Standard + GPC on + third-party cookies blocked".
    assert!(settings.privacy.block_third_party_cookies);
    assert!(settings.privacy.strip_tracking_params);
    assert!(settings.privacy.debounce_redirects);
    assert!(settings.privacy.de_amp);
    assert_eq!(
        settings.privacy.clear_on_exit,
        ClearOnExit {
            history: false,
            cookies: false,
            cache: false
        }
    );
    assert!(settings.passwords.offer_to_save);
    assert!(settings.passwords.never_save_origins.is_empty());
    assert!(settings.web.experimental_web_features);
    assert!(settings.web.gpu_canvas);
    assert_eq!(settings.web.media_device_camera, "");
    assert_eq!(settings.web.media_device_microphone, "");
    assert!(
        !settings.developer.remote_debugging,
        "remote debugging is opt-in"
    );
    assert_eq!(settings.language, None);
}

/// `DEFAULT_FILE` as this crate wrote it before `developer.remote_debugging` existed: a real
/// file that is still on disks. It must load with the setting at its default (off) and need no
/// repair.
fn file_before_the_developer_setting() -> String {
    let old = DEFAULT_FILE.replace(
        "  \"developer\": {\n    \"remote_debugging\": false\n  },\n",
        "",
    );
    assert_ne!(
        old, DEFAULT_FILE,
        "the block to remove is in the golden file"
    );
    assert!(!old.contains("remote_debugging"));
    old
}

#[test]
fn a_file_from_before_the_developer_setting_loads_with_it_off() {
    let loaded = load_text(&file_before_the_developer_setting());

    assert_eq!(
        loaded,
        Loaded::Ok {
            value: Settings::default(),
            repairs: Vec::new()
        }
    );
    let Loaded::Ok { value, .. } = loaded else {
        panic!("loaded with repairs or reset: {loaded:?}");
    };
    assert!(!value.developer.remote_debugging);
}

#[test]
fn remote_debugging_round_trips() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let store = SettingsStore::new(dir.path());
    let mut settings = Settings::default();
    settings.developer.remote_debugging = true;

    store.save(&settings).expect("save");

    assert_eq!(
        store.load().expect("load"),
        Loaded::Ok {
            value: settings,
            repairs: Vec::new()
        }
    );
}

#[test]
fn the_defaults_survive_a_serde_round_trip() {
    let json = serde_json::to_string(&Settings::default()).expect("serialise");
    let back: Settings = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(back, Settings::default());
}

#[test]
fn the_default_file_is_pretty_stable_versioned_and_ends_with_a_newline() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let store = SettingsStore::new(dir.path());
    let path = dir.path().join("settings.json");

    store.save(&Settings::default()).expect("save");
    let first = fs::read_to_string(&path).expect("read");
    store.save(&Settings::default()).expect("save again");
    let second = fs::read_to_string(&path).expect("read again");

    assert_eq!(first, DEFAULT_FILE);
    assert_eq!(
        first, second,
        "saving the same settings twice gives the same bytes"
    );
}

#[test]
fn what_is_saved_is_what_is_loaded() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let store = SettingsStore::new(dir.path());
    let mut settings = Settings {
        startup: StartupBehavior::RestoreSession,
        ..Settings::default()
    };
    settings.homepage = "https://example.org/start".to_owned();
    settings.appearance.theme = Theme::Dark;
    settings.appearance.default_zoom_percent = 125;
    settings.privacy.https_only = true;
    settings.privacy.clear_on_exit.cookies = true;
    settings.passwords.never_save_origins = vec!["https://bank.example".to_owned()];
    settings.language = Some("pt-BR".to_owned());

    store.save(&settings).expect("save");

    assert_eq!(
        store.load().expect("load"),
        Loaded::Ok {
            value: settings,
            repairs: Vec::new()
        }
    );
}

#[test]
fn an_empty_object_gives_the_defaults() {
    assert_eq!(
        load_text("{}"),
        Loaded::Ok {
            value: Settings::default(),
            repairs: Vec::new()
        }
    );
}

#[test]
fn a_partial_file_keeps_what_it_has_and_defaults_the_rest() {
    let loaded = load_text(
        r#"{"format_version": 1, "homepage": "https://example.org/",
            "appearance": {"theme": "dark"}, "privacy": {"clear_on_exit": {"cache": true}}}"#,
    );

    let mut expected = Settings {
        homepage: "https://example.org/".to_owned(),
        ..Settings::default()
    };
    expected.appearance.theme = Theme::Dark;
    expected.privacy.clear_on_exit.cache = true;
    assert_eq!(
        loaded,
        Loaded::Ok {
            value: expected,
            repairs: Vec::new()
        }
    );
}

#[test]
fn unknown_fields_are_ignored() {
    let loaded = load_text(
        r#"{"format_version": 1, "sidebar_width": 240, "homepage": "about:blank",
            "appearance": {"accent": "lavender", "theme": "light"}}"#,
    );

    let mut expected = Settings {
        homepage: "about:blank".to_owned(),
        ..Settings::default()
    };
    expected.appearance.theme = Theme::Light;
    assert_eq!(
        loaded,
        Loaded::Ok {
            value: expected,
            repairs: Vec::new()
        }
    );
}

/// `DEFAULT_FILE` as this crate wrote it before `block_third_party_cookies` existed: a real file that is
/// still on disks. It must load with the new setting at its default (on) and need no repair.
fn file_before_the_third_party_cookie_setting() -> String {
    let old = DEFAULT_FILE.replace("    \"block_third_party_cookies\": true,\n", "");
    assert_ne!(
        old, DEFAULT_FILE,
        "the line to remove is in the golden file"
    );
    assert!(!old.contains("block_third_party_cookies"));
    old
}

#[test]
fn a_file_from_before_the_third_party_cookie_setting_loads_with_it_on() {
    let loaded = load_text(&file_before_the_third_party_cookie_setting());

    assert_eq!(
        loaded,
        Loaded::Ok {
            value: Settings::default(),
            repairs: Vec::new()
        }
    );
    let Loaded::Ok { value, .. } = loaded else {
        panic!("loaded with repairs or reset: {loaded:?}");
    };
    assert!(value.privacy.block_third_party_cookies);
}

#[test]
fn a_privacy_section_without_the_setting_gets_the_default_and_keeps_its_other_values() {
    let loaded = load_text(r#"{"format_version": 1, "privacy": {"https_only": true}}"#);

    let mut expected = Settings::default();
    expected.privacy.https_only = true;
    assert_eq!(
        loaded,
        Loaded::Ok {
            value: expected,
            repairs: Vec::new()
        }
    );
}

#[test]
fn the_third_party_cookie_setting_round_trips_in_both_positions() {
    for blocked in [true, false] {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = SettingsStore::new(dir.path());
        let mut settings = Settings::default();
        settings.privacy.block_third_party_cookies = blocked;
        // The other privacy switches stay independent of it.
        settings.privacy.global_privacy_control = !blocked;

        store.save(&settings).expect("save");
        let text = fs::read_to_string(dir.path().join("settings.json")).expect("read");
        assert!(
            text.contains(&format!("\"block_third_party_cookies\": {blocked}")),
            "{text}"
        );

        assert_eq!(
            store.load().expect("load"),
            Loaded::Ok {
                value: settings,
                repairs: Vec::new()
            }
        );
    }
}

#[test]
fn a_privacy_section_without_the_link_cleaning_settings_reads_them_on() {
    let loaded = load_text(r#"{"format_version": 1, "privacy": {"https_only": true}}"#);

    let Loaded::Ok { value, repairs } = loaded else {
        panic!("loaded with repairs or reset: {loaded:?}");
    };
    assert!(repairs.is_empty());
    assert!(value.privacy.strip_tracking_params);
    assert!(value.privacy.debounce_redirects);
    assert!(value.privacy.de_amp);
}

#[test]
fn the_link_cleaning_settings_round_trip_when_off() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let store = SettingsStore::new(dir.path());
    let mut settings = Settings::default();
    settings.privacy.strip_tracking_params = false;
    settings.privacy.debounce_redirects = false;
    settings.privacy.de_amp = false;

    store.save(&settings).expect("save");

    assert_eq!(
        store.load().expect("load"),
        Loaded::Ok {
            value: settings,
            repairs: Vec::new()
        }
    );
}

#[test]
fn turning_the_third_party_cookie_setting_off_in_a_file_is_kept() {
    let loaded =
        load_text(r#"{"format_version": 1, "privacy": {"block_third_party_cookies": false}}"#);

    let mut expected = Settings::default();
    expected.privacy.block_third_party_cookies = false;
    assert_eq!(
        loaded,
        Loaded::Ok {
            value: expected,
            repairs: Vec::new()
        }
    );
}

#[test]
fn the_downloads_table_is_cut_at_its_limit_when_read() {
    use mercury_settings::MAX_FILE_ACTIONS;

    let rows: Vec<String> = (0..MAX_FILE_ACTIONS + 5)
        .map(|n| format!(r#"{{"mime": "type{n}/sub", "action": "save"}}"#))
        .collect();
    let loaded = load_text(&format!(
        r#"{{"format_version": 1, "downloads": {{"file_actions": [{}]}}}}"#,
        rows.join(",")
    ));
    let Loaded::Ok { value, repairs } = loaded else {
        panic!("expected a repaired file, got {loaded:?}");
    };
    assert_eq!(value.downloads.file_actions.len(), MAX_FILE_ACTIONS);
    assert!(
        repairs
            .iter()
            .any(|repair| repair.field == "downloads.file_actions"),
        "{repairs:?}"
    );
}
