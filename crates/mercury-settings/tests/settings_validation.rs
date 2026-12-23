// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use std::path::PathBuf;

use mercury_settings::{
    DEFAULT_ENGINE_ID, FileAction, FileActionRule, KeepFinished, MAX_CUSTOM_ENGINES,
    MAX_DEVICE_NAME_BYTES, MAX_NEVER_SAVE_ORIGINS, MAX_QUOTED_BYTES, MAX_SITE_DATA_RULES,
    MAX_URL_BYTES, Repair, SearchEngine, Settings, canonical_mime, canonical_origin, homepage_url,
    is_plausible_language_tag,
};

fn custom(id: &str, keyword: &str) -> SearchEngine {
    SearchEngine {
        id: id.to_owned(),
        name: format!("Engine {id}"),
        keyword: keyword.to_owned(),
        url_template: format!("https://{id}.example/search?q={{searchTerms}}"),
        suggest_template: None,
    }
}

fn fields(repairs: &[Repair]) -> Vec<&'static str> {
    repairs.iter().map(|repair| repair.field).collect()
}

#[test]
fn valid_settings_need_no_repairs() {
    let mut settings = Settings {
        homepage: "https://example.org/".to_owned(),
        ..Settings::default()
    };
    settings.search.custom_engines = vec![custom("mine", "m")];
    settings.search.default_engine = "mine".to_owned();
    settings.downloads.directory = Some(PathBuf::from("/Users/someone/Desktop"));
    settings.appearance.default_zoom_percent = 30;
    // The new appearance fields at their edges: a later layout is not valid, but Classic, a
    // palette this version has never heard of, the smallest hold and the largest cap are.
    settings.appearance.layout = "classic".to_owned();
    settings.appearance.palette_light = "a-palette-from-the-future-2".to_owned();
    settings.appearance.palette_dark = "0".to_owned();
    settings.appearance.tab_groups.snapshot_cap_mb = 1024;
    settings.appearance.tab_groups.keys.hold_ms = 250;
    settings.appearance.tab_groups.keys.default_sequence = "QWERTYUIOPASDFGHJKLZXCVBNM".to_owned();
    settings.passwords.never_save_origins = vec![
        "https://bank.example".to_owned(),
        "http://localhost:8080".to_owned(),
    ];
    settings.language = Some("zh-Hant-TW".to_owned());

    let (validated, repairs) = settings.clone().validated();

    assert_eq!(repairs, Vec::new());
    assert_eq!(validated, settings);
}

#[test]
fn the_defaults_need_no_repairs() {
    let (validated, repairs) = Settings::default().validated();
    assert!(repairs.is_empty(), "{repairs:?}");
    assert_eq!(validated, Settings::default());
}

#[test]
fn a_zoom_outside_30_to_500_becomes_100() {
    for (zoom, expected) in [
        (0, 100),
        (29, 100),
        (30, 30),
        (500, 500),
        (501, 100),
        (u16::MAX, 100),
    ] {
        let mut settings = Settings::default();
        settings.appearance.default_zoom_percent = zoom;

        let (validated, repairs) = settings.validated();

        assert_eq!(
            validated.appearance.default_zoom_percent, expected,
            "{zoom}"
        );
        let expected_fields: Vec<&str> = if zoom == expected {
            Vec::new()
        } else {
            vec!["appearance.default_zoom_percent"]
        };
        assert_eq!(fields(&repairs), expected_fields, "{zoom}");
    }
}

#[test]
fn a_homepage_that_is_not_http_https_file_or_about_is_cleared() {
    let too_long = format!("https://example.org/{}", "a".repeat(MAX_URL_BYTES));
    for bad in [
        "javascript:alert(1)",
        "data:text/html,<p>hi",
        "blob:https://example.org/1234",
        "ftp://example.org/",
        "not a url at all",
        "example.org",
        too_long.as_str(),
    ] {
        let settings = Settings {
            homepage: bad.to_owned(),
            ..Settings::default()
        };

        let (validated, repairs) = settings.validated();

        assert_eq!(validated.homepage, "", "{bad}");
        assert_eq!(fields(&repairs), vec!["homepage"], "{bad}");
    }

    for good in [
        "",
        "http://example.org/",
        "https://example.org/start?x=1",
        "file:///Users/someone/start.html",
        "about:blank",
    ] {
        let settings = Settings {
            homepage: good.to_owned(),
            ..Settings::default()
        };

        let (validated, repairs) = settings.validated();

        assert_eq!(validated.homepage, good);
        assert!(repairs.is_empty(), "{good}: {repairs:?}");
    }
}

#[test]
fn an_unknown_default_engine_becomes_the_default_one() {
    let mut settings = Settings::default();
    settings.search.default_engine = "altavista".to_owned();

    let (validated, repairs) = settings.validated();

    assert_eq!(validated.search.default_engine, DEFAULT_ENGINE_ID);
    assert_eq!(fields(&repairs), vec!["search.default_engine"]);
}

#[test]
fn a_default_engine_that_was_dropped_becomes_the_default_one() {
    let mut settings = Settings::default();
    let mut broken = custom("broken", "b");
    broken.url_template = "ftp://broken.example/{searchTerms}".to_owned();
    settings.search.custom_engines = vec![broken];
    settings.search.default_engine = "broken".to_owned();

    let (validated, repairs) = settings.validated();

    assert!(validated.search.custom_engines.is_empty());
    assert_eq!(validated.search.default_engine, DEFAULT_ENGINE_ID);
    assert_eq!(
        fields(&repairs),
        vec!["search.custom_engines", "search.default_engine"]
    );
}

#[test]
fn unusable_custom_engines_are_dropped() {
    let mut no_placeholder = custom("noplace", "np");
    no_placeholder.url_template = "https://noplace.example/search".to_owned();
    let mut bad_id = custom("ok", "bad");
    bad_id.id = "Has Spaces".to_owned();

    let mut settings = Settings::default();
    settings.search.custom_engines = vec![
        custom("first", "f"),
        no_placeholder,
        bad_id,
        custom("first", "other"),       // duplicate id
        custom("second", "F"),          // duplicate keyword, case-insensitively
        custom("duckduckgo", "dd"),     // shadows a built-in id
        custom("third", "@DuckDuckGo"), // a built-in's keyword
        custom("fourth", ""),
        custom("fifth", ""), // no keyword is not a duplicate keyword
    ];

    let (validated, repairs) = settings.validated();

    let kept: Vec<&str> = validated
        .search
        .custom_engines
        .iter()
        .map(|engine| engine.id.as_str())
        .collect();
    assert_eq!(kept, vec!["first", "fourth", "fifth"]);
    assert_eq!(
        fields(&repairs),
        vec!["search.custom_engines"],
        "one repair for the list"
    );
    assert!(
        repairs[0].reason.contains("dropped 6"),
        "{}",
        repairs[0].reason
    );
}

#[test]
fn custom_engines_beyond_the_limit_are_dropped() {
    let mut settings = Settings::default();
    settings.search.custom_engines = (0..MAX_CUSTOM_ENGINES + 3)
        .map(|n| custom(&format!("e{n}"), &format!("k{n}")))
        .collect();

    let (validated, repairs) = settings.validated();

    assert_eq!(validated.search.custom_engines.len(), MAX_CUSTOM_ENGINES);
    assert_eq!(repairs.len(), 1);
    assert!(
        repairs[0].reason.contains("dropped 3 beyond"),
        "{}",
        repairs[0].reason
    );
}

#[test]
fn a_camera_or_microphone_name_is_trimmed_and_kept_short() {
    let long = "x".repeat(MAX_DEVICE_NAME_BYTES + 20);
    let settings = Settings {
        web: mercury_settings::WebSettings {
            media_device_camera: "  FaceTime\u{7} HD Camera \n".to_owned(),
            media_device_microphone: long.clone(),
            ..mercury_settings::WebSettings::default()
        },
        ..Settings::default()
    };

    let (validated, repairs) = settings.validated();

    assert_eq!(validated.web.media_device_camera, "FaceTime HD Camera");
    assert_eq!(
        validated.web.media_device_microphone,
        "x".repeat(MAX_DEVICE_NAME_BYTES)
    );
    assert_eq!(
        fields(&repairs),
        vec!["web.media_device_camera", "web.media_device_microphone"]
    );
    // A name that is already plain is left alone.
    let settings = Settings {
        web: mercury_settings::WebSettings {
            media_device_camera: "USB Camera".to_owned(),
            ..mercury_settings::WebSettings::default()
        },
        ..Settings::default()
    };
    assert!(settings.validated().1.is_empty());
}

#[test]
fn an_implausible_language_tag_becomes_none() {
    for bad in [
        "",
        "e",
        "english please",
        "en_US",
        "123",
        "en-",
        "-en",
        "en--US",
        "en-toolongsubtag",
        "x-private",
        "en-US-\u{e9}",
        "a-very-long-but-otherwise-plausible-tag-x",
    ] {
        let settings = Settings {
            language: Some(bad.to_owned()),
            ..Settings::default()
        };

        let (validated, repairs) = settings.validated();

        assert_eq!(validated.language, None, "{bad:?}");
        assert_eq!(fields(&repairs), vec!["language"], "{bad:?}");
    }

    for good in [
        "en",
        "pt-BR",
        "zh-Hant-TW",
        "de-CH-1996",
        "es-419",
        "sr-Latn",
    ] {
        let settings = Settings {
            language: Some(good.to_owned()),
            ..Settings::default()
        };

        let (validated, repairs) = settings.validated();

        assert_eq!(validated.language.as_deref(), Some(good));
        assert!(repairs.is_empty(), "{good}: {repairs:?}");
    }
}

#[test]
fn never_save_origins_keep_only_distinct_origins() {
    let mut settings = Settings::default();
    settings.passwords.never_save_origins = [
        "https://bank.example",
        "https://bank.example/login",
        "bank.example",
        "javascript:alert(1)",
        "https://user:secret@bank.example",
        "https://bank.example?x=1",
        "file:///etc/passwd",
        "http://localhost:8080",
        "https://bank.example",
        "https://Bank.Example/",
        "https://shop.example:443",
    ]
    .map(str::to_owned)
    .to_vec();

    let (validated, repairs) = settings.validated();

    assert_eq!(
        validated.passwords.never_save_origins,
        vec![
            "https://bank.example".to_owned(),
            "http://localhost:8080".to_owned(),
            "https://shop.example".to_owned(),
        ]
    );
    assert_eq!(fields(&repairs), vec!["passwords.never_save_origins"]);
    let reason = &repairs[0].reason;
    assert!(reason.contains("dropped 6 not of the form"), "{reason}");
    assert!(reason.contains("dropped 2 listed twice"), "{reason}");
    assert!(reason.contains("wrote 1 in canonical form"), "{reason}");
}

#[test]
fn never_save_origins_beyond_the_limit_are_dropped() {
    let mut settings = Settings::default();
    settings.passwords.never_save_origins = (0..MAX_NEVER_SAVE_ORIGINS + 5)
        .map(|n| format!("https://site{n}.example"))
        .collect();

    let (validated, repairs) = settings.validated();

    assert_eq!(
        validated.passwords.never_save_origins.len(),
        MAX_NEVER_SAVE_ORIGINS
    );
    assert_eq!(
        repairs.len(),
        1,
        "one repair for the cut, not one per origin"
    );
}

#[test]
fn a_relative_download_directory_becomes_none() {
    for bad in ["Downloads", "./Downloads", "~/Downloads", ""] {
        let mut settings = Settings::default();
        settings.downloads.directory = Some(PathBuf::from(bad));

        let (validated, repairs) = settings.validated();

        assert_eq!(validated.downloads.directory, None, "{bad}");
        assert_eq!(fields(&repairs), vec!["downloads.directory"], "{bad}");
    }
}

#[test]
fn every_repair_is_reported_in_field_order() {
    let mut settings = Settings {
        homepage: "javascript:void(0)".to_owned(),
        ..Settings::default()
    };
    settings.search.default_engine = "gone".to_owned();
    settings.downloads.directory = Some(PathBuf::from("relative"));
    settings.appearance.default_zoom_percent = 1000;
    settings.appearance.layout = "sidebar".to_owned();
    settings.appearance.palette_light = "Not Well Formed".to_owned();
    settings.appearance.palette_dark = String::new();
    settings.appearance.tab_groups.snapshot_cap_mb = 31;
    settings.appearance.tab_groups.keys.hold_ms = 1001;
    settings.appearance.tab_groups.keys.default_sequence = "123".to_owned();
    settings.passwords.never_save_origins = vec!["nonsense".to_owned()];
    settings.language = Some("??".to_owned());

    let (validated, repairs) = settings.validated();

    assert_eq!(
        fields(&repairs),
        vec![
            "homepage",
            "search.default_engine",
            "downloads.directory",
            "appearance.default_zoom_percent",
            "appearance.layout",
            "appearance.palette_light",
            "appearance.palette_dark",
            "appearance.tab_groups.snapshot_cap_mb",
            "appearance.tab_groups.keys.hold_ms",
            "appearance.tab_groups.keys.default_sequence",
            "passwords.never_save_origins",
            "language",
        ]
    );
    assert!(repairs.iter().all(|repair| !repair.reason.is_empty()));
    let (_, again) = validated.validated();
    assert!(again.is_empty(), "validating twice repairs nothing more");
}

#[test]
fn the_home_page_is_stored_as_the_parser_reads_it() {
    let settings = Settings {
        homepage: "  https://exa\tmple.org/a b\n".to_owned(),
        ..Settings::default()
    };

    let (validated, repairs) = settings.validated();

    assert_eq!(validated.homepage, "https://example.org/a%20b");
    assert_eq!(fields(&repairs), vec!["homepage"]);
    let (_, again) = validated.validated();
    assert!(again.is_empty());
}

#[test]
fn a_home_page_with_credentials_is_refused() {
    for bad in [
        "https://user:secret@example.org/",
        "https://user@example.org/",
        "http://:secret@example.org/",
    ] {
        let settings = Settings {
            homepage: bad.to_owned(),
            ..Settings::default()
        };

        let (validated, repairs) = settings.validated();

        assert_eq!(validated.homepage, "", "{bad}");
        assert_eq!(fields(&repairs), vec!["homepage"], "{bad}");
        assert!(!repairs[0].reason.contains("secret"));
    }
}

#[test]
fn the_validators_are_available_to_the_settings_window() {
    assert_eq!(homepage_url(""), Some(String::new()));
    assert_eq!(
        homepage_url("https://Example.org"),
        Some("https://example.org/".to_owned())
    );
    assert_eq!(homepage_url("javascript:alert(1)"), None);
    assert_eq!(homepage_url("https://a:b@example.org/"), None);

    assert!(is_plausible_language_tag("pt-BR"));
    assert!(!is_plausible_language_tag("pt_BR"));

    assert_eq!(
        canonical_origin("https://Bank.Example:443/"),
        Some("https://bank.example".to_owned())
    );
    assert_eq!(canonical_origin("https://bank.example/login"), None);
}

#[test]
fn repair_messages_quote_only_a_short_piece_of_the_file() {
    let long = "x".repeat(100_000);
    let settings = Settings {
        language: Some(long.clone()),
        search: mercury_settings::SearchSettings {
            default_engine: long.clone(),
            custom_engines: vec![SearchEngine {
                id: long.clone(),
                ..custom("ignored", "k")
            }],
            ..mercury_settings::SearchSettings::default()
        },
        passwords: mercury_settings::PasswordSettings {
            never_save_origins: vec![long.clone()],
            ..mercury_settings::PasswordSettings::default()
        },
        ..Settings::default()
    };

    let (_, repairs) = settings.validated();

    assert_eq!(repairs.len(), 4, "{repairs:?}");
    for repair in &repairs {
        assert!(
            repair.reason.len() < MAX_QUOTED_BYTES + 200,
            "{}: {} bytes",
            repair.field,
            repair.reason.len()
        );
    }
}

fn action(mime: &str, action: FileAction) -> FileActionRule {
    FileActionRule {
        mime: mime.to_owned(),
        action,
    }
}

#[test]
fn a_mime_type_is_type_slash_subtype_lower_case_and_never_a_pdf() {
    assert_eq!(canonical_mime(" Image/PNG "), Some("image/png".into()));
    assert_eq!(canonical_mime("text/*"), Some("text/*".into()));
    assert_eq!(
        canonical_mime("application/x-msdownload"),
        Some("application/x-msdownload".into())
    );
    assert_eq!(canonical_mime("image/png; q=1"), None);
    assert_eq!(canonical_mime("image"), None);
    assert_eq!(canonical_mime("/png"), None);
    assert_eq!(canonical_mime("image/"), None);
    assert_eq!(canonical_mime("image/ png"), None);
    assert_eq!(canonical_mime(&format!("image/{}", "x".repeat(300))), None);
}

#[test]
fn the_downloads_table_keeps_canonical_usable_rows_only() {
    let mut settings = Settings::default();
    settings.downloads.keep_finished = KeepFinished::AfterADay;
    settings.downloads.file_actions = vec![
        action("Image/PNG", FileAction::Save),
        action("image/png", FileAction::Open), // a duplicate after canonicalising
        action("application/pdf", FileAction::Open), // the PDF setting owns PDFs
        action("not a mime", FileAction::Ask),
        action("text/*", FileAction::Ask),
    ];

    let (validated, repairs) = settings.validated();

    assert_eq!(
        validated.downloads.file_actions,
        vec![
            action("image/png", FileAction::Save),
            action("text/*", FileAction::Ask),
        ]
    );
    assert_eq!(validated.downloads.keep_finished, KeepFinished::AfterADay);
    assert_eq!(fields(&repairs), vec!["downloads.file_actions"]);
}
// site-data
#[test]
fn site_data_rules_keep_only_distinct_origins() {
    let mut settings = Settings::default();
    settings.privacy.site_data_keep_on_exit = [
        "https://keep.example",
        "https://keep.example/path",
        "not an origin",
        "https://Keep.Example/",
        "https://keep.example",
    ]
    .map(str::to_owned)
    .to_vec();
    settings.privacy.site_data_forget_on_close = [
        "http://localhost:8080",
        "http://localhost:8080",
        "file:///etc/passwd",
    ]
    .map(str::to_owned)
    .to_vec();

    let (validated, repairs) = settings.validated();

    assert_eq!(
        validated.privacy.site_data_keep_on_exit,
        vec!["https://keep.example".to_owned()]
    );
    assert_eq!(
        validated.privacy.site_data_forget_on_close,
        vec!["http://localhost:8080".to_owned()]
    );
    assert_eq!(
        fields(&repairs),
        vec![
            "privacy.site_data_keep_on_exit",
            "privacy.site_data_forget_on_close"
        ]
    );
    let keep = &repairs[0].reason;
    assert!(keep.contains("dropped 2 not of the form"), "{keep}");
    assert!(keep.contains("dropped 2 listed twice"), "{keep}");
}

#[test]
fn site_data_rules_beyond_the_limit_are_dropped() {
    let mut settings = Settings::default();
    settings.privacy.site_data_keep_on_exit = (0..MAX_SITE_DATA_RULES + 5)
        .map(|n| format!("https://site{n}.example"))
        .collect();

    let (validated, repairs) = settings.validated();

    assert_eq!(
        validated.privacy.site_data_keep_on_exit.len(),
        MAX_SITE_DATA_RULES
    );
    assert_eq!(fields(&repairs), vec!["privacy.site_data_keep_on_exit"]);
}

#[test]
fn an_old_file_without_site_data_rules_loads_empty() {
    let settings: Settings = serde_json::from_str(r#"{"privacy": {"https_only": true}}"#).unwrap();

    assert!(settings.privacy.site_data_keep_on_exit.is_empty());
    assert!(settings.privacy.site_data_forget_on_close.is_empty());
    assert!(settings.privacy.https_only);
}

#[test]
fn site_data_rules_round_trip() {
    let mut settings = Settings::default();
    settings.privacy.site_data_keep_on_exit = vec!["https://keep.example".to_owned()];
    settings.privacy.site_data_forget_on_close = vec!["https://forget.example".to_owned()];

    let text = serde_json::to_string(&settings).unwrap();
    let back: Settings = serde_json::from_str(&text).unwrap();

    assert_eq!(back, settings);
}
