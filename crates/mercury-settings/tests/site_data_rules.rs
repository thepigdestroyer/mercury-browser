// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The two per-site data rule lists of the settings: canonical origins, a cap, and the
//! matching that the engine's clearing uses (an origin covers its host, its subdomains and,
//! because site data is stored per site, the parent domain of its host).

use mercury_settings::{MAX_SITE_DATA_RULES, Settings};

#[test]
fn the_rules_start_empty_and_round_trip_through_json() {
    let settings = Settings::default();
    assert!(settings.privacy.site_data_keep_on_exit.is_empty());
    assert!(settings.privacy.site_data_forget_on_close.is_empty());

    let text = serde_json::to_string(&settings).expect("serialise");
    let back: Settings = serde_json::from_str(&text).expect("deserialise");

    assert_eq!(back, settings);
}

#[test]
fn a_file_with_origins_is_canonicalised_and_says_so() {
    let settings: Settings = serde_json::from_str(
        r#"{"privacy": {
            "site_data_keep_on_exit": ["https://Example.com", "http://localhost:8080/"],
            "site_data_forget_on_close": ["https://Bank.example"]
        }}"#,
    )
    .expect("deserialise");

    let (validated, repairs) = settings.validated();

    assert_eq!(
        validated.privacy.site_data_keep_on_exit,
        vec![
            "https://example.com".to_owned(),
            "http://localhost:8080".to_owned()
        ]
    );
    assert_eq!(
        validated.privacy.site_data_forget_on_close,
        vec!["https://bank.example".to_owned()]
    );
    let fields = repairs
        .iter()
        .map(|repair| repair.field)
        .collect::<Vec<_>>();
    assert_eq!(
        fields,
        vec![
            "privacy.site_data_keep_on_exit",
            "privacy.site_data_forget_on_close"
        ]
    );
    assert!(
        repairs[0].reason.contains("canonical form"),
        "{}",
        repairs[0].reason
    );
}

#[test]
fn nonsense_and_duplicates_are_dropped() {
    let mut settings = Settings::default();
    settings.privacy.site_data_keep_on_exit = [
        "https://bank.example",
        "https://Bank.Example/",
        "bank.example",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://user:secret@bank.example",
    ]
    .map(str::to_owned)
    .to_vec();

    let (validated, repairs) = settings.validated();

    assert_eq!(
        validated.privacy.site_data_keep_on_exit,
        vec!["https://bank.example".to_owned()]
    );
    assert_eq!(repairs.len(), 1);
    assert_eq!(repairs[0].field, "privacy.site_data_keep_on_exit");
    assert!(
        repairs[0].reason.contains("dropped 1 listed twice"),
        "{}",
        repairs[0].reason
    );
}

#[test]
fn more_than_the_cap_is_cut() {
    let mut settings = Settings::default();
    settings.privacy.site_data_forget_on_close = (0..MAX_SITE_DATA_RULES + 5)
        .map(|n| format!("https://site{n}.example"))
        .collect();

    let (validated, repairs) = settings.validated();

    assert_eq!(
        validated.privacy.site_data_forget_on_close.len(),
        MAX_SITE_DATA_RULES
    );
    assert_eq!(
        validated.privacy.site_data_forget_on_close[0],
        "https://site0.example"
    );
    assert_eq!(repairs.len(), 1, "one repair for the cut");
    assert_eq!(repairs[0].field, "privacy.site_data_forget_on_close");
}
