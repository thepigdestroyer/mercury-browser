// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `Settings.protection` (protections-ui): the protection model's settings in `settings.json`.

use std::fs;

use mercury_protection::{
    Categories, Category, LnaPolicy, ProtectionLevel, ProtectionSettings, Setting,
};
use mercury_settings::{Loaded, Settings, SettingsStore};

fn profile() -> tempfile::TempDir {
    tempfile::tempdir().expect("a temporary directory")
}

#[test]
fn a_file_without_the_protection_block_loads_the_default_without_repairs() {
    let dir = profile();
    fs::write(
        dir.path().join("settings.json"),
        br#"{"format_version": 1, "homepage": "https://example.org/"}"#,
    )
    .expect("seed the file");

    let loaded = SettingsStore::new(dir.path()).load().expect("load");

    let Loaded::Ok { value, repairs } = loaded else {
        panic!("expected Ok, got {loaded:?}");
    };
    assert!(repairs.is_empty(), "{repairs:?}");
    assert_eq!(value.protection, ProtectionSettings::default());
    assert_eq!(value.homepage, "https://example.org/");
}

#[test]
fn the_protection_block_round_trips() {
    let dir = profile();
    let store = SettingsStore::new(dir.path());
    let protection = ProtectionSettings {
        level: ProtectionLevel::Custom,
        custom: Categories::all(Setting::Standard)
            .with(Category::CrossSiteCookies, Setting::Off)
            .with(Category::Fingerprinting, Setting::Strict),
        gpc: false,
        compat_baseline: true,
        compat_convenience: true,
        lna: LnaPolicy::Ask,
        migrated_from_legacy: true,
    };
    let settings = Settings {
        protection: protection.clone(),
        ..Settings::default()
    };

    store.save(&settings).expect("save");
    let loaded = store.load().expect("load");

    let Loaded::Ok { value, repairs } = loaded else {
        panic!("expected Ok, got {loaded:?}");
    };
    assert!(repairs.is_empty(), "{repairs:?}");
    assert_eq!(value.protection, protection);
    assert_eq!(value, settings);
}

#[test]
fn an_unknown_setting_id_loads_as_its_default() {
    let dir = profile();
    fs::write(
        dir.path().join("settings.json"),
        br#"{"format_version": 1,
             "protection": {"level": "paranoid",
                            "custom": {"ads_and_trackers": "hyper", "cookie_banners": "off"}}}"#,
    )
    .expect("seed the file");

    let loaded = SettingsStore::new(dir.path()).load().expect("load");

    let Loaded::Ok { value, .. } = loaded else {
        panic!("expected Ok, got {loaded:?}");
    };
    // A level this build does not know is the default; a known category keeps its known value.
    assert_eq!(value.protection.level, ProtectionLevel::Standard);
    assert_eq!(
        value.protection.custom.get(Category::CookieBanners),
        Setting::Off
    );
    assert_eq!(
        value.protection.custom.get(Category::AdsAndTrackers),
        Setting::Standard
    );
}
