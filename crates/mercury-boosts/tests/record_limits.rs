// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Limits and validation of the strings that end up in a generated stylesheet or in a script.

use mercury_boosts::{
    Boosts, FontSetting, MAX_CSS_BYTES, MAX_FONT_SIZE_PERCENT, MAX_SELECTOR_LEN, MAX_SELECTORS,
    MIN_FONT_SIZE_PERCENT, RecordError, Site, check_selector,
};

fn site(host: &str) -> Site {
    Site::new(host).expect("a valid site")
}

#[test]
fn a_selector_is_checked_before_it_can_reach_a_stylesheet() {
    assert!(check_selector(".ad").is_ok());
    assert!(check_selector("div[title=\"x\"] > .ad").is_ok());

    for bad in [
        "",
        "   ",
        ".ad { display: none }",
        ".ad\n.other",
        ".ad@import",
        // A comment would swallow every rule after it, and a trailing escape the newline.
        ".ad/*",
        ".ad */",
        ".ad\\",
    ] {
        assert!(check_selector(bad).is_err(), "{bad:?} should be refused");
    }

    let too_long = "a".repeat(MAX_SELECTOR_LEN + 1);
    assert!(check_selector(&too_long).is_err());
}

#[test]
fn a_zapped_selector_is_validated_and_deduplicated() {
    let mut boosts = Boosts::new();
    let example = site("example.com");

    assert!(matches!(boosts.add_zap(&example, ".ad"), Ok(true)));
    assert!(
        matches!(boosts.add_zap(&example, ".ad"), Ok(false)),
        "already zapped"
    );
    assert!(boosts.add_zap(&example, ".bad { }").is_err());
    assert_eq!(boosts.zapped_for("example.com"), vec![".ad".to_owned()]);
    assert!(boosts.remove_zap(&example, ".ad"));
    assert!(!boosts.remove_zap(&example, ".ad"));
    assert!(boosts.zapped_for("example.com").is_empty());
}

#[test]
fn one_record_holds_a_bounded_number_of_selectors() {
    let mut boosts = Boosts::new();
    let example = site("example.com");
    for index in 0..MAX_SELECTORS {
        assert!(matches!(
            boosts.add_zap(&example, &format!(".ad{index}")),
            Ok(true)
        ));
    }
    assert!(matches!(
        boosts.add_zap(&example, ".one-too-many"),
        Err(mercury_boosts::BoostsError::Record(
            RecordError::TooManySelectors
        ))
    ));
}

#[test]
fn css_is_bounded() {
    let mut boosts = Boosts::new();
    let example = site("example.com");
    let big = format!("/*{}*/", "a".repeat(MAX_CSS_BYTES));
    assert!(boosts.set_css(&example, &big).is_err());
}

#[test]
fn a_font_is_a_family_and_a_percentage_in_range() {
    assert!(FontSetting::new(Some("Inter".to_owned()), Some(120)).is_ok());
    assert!(FontSetting::new(None, None).is_ok());
    for percent in [MIN_FONT_SIZE_PERCENT - 1, MAX_FONT_SIZE_PERCENT + 1] {
        assert!(FontSetting::new(None, Some(percent)).is_err(), "{percent}");
    }
    for family in [
        "",
        "Inter; body { x: y }",
        "Inter\n",
        "Inter@import",
        "a\"b",
    ] {
        assert!(
            FontSetting::new(Some(family.to_owned()), None).is_err(),
            "{family:?}"
        );
    }
}

#[test]
fn a_record_with_a_bad_field_is_refused_by_the_collection() {
    let mut boosts = Boosts::new();
    let example = site("example.com");
    assert!(boosts.set_css(&example, ".ad { color: red }").is_ok());
    assert!(
        boosts
            .set_font(&example, Some(FontSetting::new(None, Some(120)).unwrap()))
            .is_ok()
    );
    assert_eq!(
        boosts
            .record(&example)
            .expect("a record")
            .font
            .as_ref()
            .and_then(|font| font.size_percent),
        Some(120)
    );
}
