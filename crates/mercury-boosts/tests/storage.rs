// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The JSON form: round trip, and one refusal per kind of bad document.

use mercury_boosts::{Boosts, BoostsError, FontSetting, RunAt, Scope, Site, UserScript, UserStyle};

fn site(host: &str) -> Site {
    Site::new(host).expect("a valid site")
}

fn sample() -> Boosts {
    let mut boosts = Boosts::new();
    boosts
        .set_css(&site("example.com"), ".ad { display: none; }")
        .expect("valid");
    boosts
        .add_zap(&site("example.com"), ".banner")
        .expect("valid");
    boosts
        .set_font(
            &site("example.com"),
            Some(FontSetting::new(Some("Inter".to_owned()), Some(120)).expect("valid")),
        )
        .expect("valid");
    boosts
        .add_user_style(UserStyle::everywhere("p { line-height: 1.6; }"))
        .expect("valid");
    boosts
        .add_user_script(UserScript {
            scope: Scope::Site(site("example.com")),
            name: "tweak".to_owned(),
            source: "document.body.dataset.tweaked = '1';".to_owned(),
            run_at: RunAt::Idle,
        })
        .expect("valid");
    boosts
}

#[test]
fn a_saved_document_reads_back_the_same() {
    let boosts = sample();
    let text = boosts.to_json().expect("a Boosts document serialises");
    assert!(text.starts_with("{\"version\":1"), "{text}");

    assert_eq!(Boosts::from_json(&text).expect("a valid document"), boosts);
}

#[test]
fn an_empty_document_is_empty_boosts() {
    assert_eq!(
        Boosts::from_json(r#"{"version":1}"#).expect("valid"),
        Boosts::new()
    );
}

#[test]
fn a_document_of_another_version_is_refused() {
    assert!(matches!(
        Boosts::from_json(r#"{"version":2}"#),
        Err(BoostsError::UnsupportedVersion(2))
    ));
    assert!(matches!(
        Boosts::from_json(r#"{}"#),
        Err(BoostsError::UnsupportedVersion(0))
    ));
}

#[test]
fn two_records_for_the_same_site_are_refused() {
    let document = r#"{"version":1,"records":[
        {"site":{"host":"example.com","include_subdomains":false},"css":".a { }","zapped":[],"font":null},
        {"site":{"host":"example.com","include_subdomains":false},"css":".b { }","zapped":[],"font":null}
    ]}"#;
    assert!(matches!(
        Boosts::from_json(document),
        Err(BoostsError::DuplicateSite(ref site)) if site.host() == "example.com"
    ));

    // A different subdomain setting is a different site.
    let document = r#"{"version":1,"records":[
        {"site":{"host":"example.com","include_subdomains":false},"css":".a { }","zapped":[],"font":null},
        {"site":{"host":"example.com","include_subdomains":true},"css":".b { }","zapped":[],"font":null}
    ]}"#;
    assert!(Boosts::from_json(document).is_ok());
}

#[test]
fn a_record_with_a_bad_field_is_refused_by_name() {
    let bad_selector = r#"{"version":1,"records":[
        {"site":{"host":"example.com","include_subdomains":false},"css":"","zapped":[".a { }"],"font":null}
    ]}"#;
    assert!(matches!(
        Boosts::from_json(bad_selector),
        Err(BoostsError::Record(
            mercury_boosts::RecordError::InvalidSelector(_)
        ))
    ));

    let bad_site = r#"{"version":1,"records":[
        {"site":{"host":"not a host","include_subdomains":false},"css":"","zapped":[],"font":null}
    ]}"#;
    assert!(matches!(
        Boosts::from_json(bad_site),
        Err(BoostsError::Site(_))
    ));

    let bad_font = r#"{"version":1,"records":[
        {"site":{"host":"example.com","include_subdomains":false},"css":"",
         "zapped":[],"font":{"family":"a;b","size_percent":null}}
    ]}"#;
    assert!(Boosts::from_json(bad_font).is_err());
}

#[test]
fn malformed_and_unknown_documents_are_refused() {
    assert!(Boosts::from_json("not json").is_err());
    assert!(Boosts::from_json(r#"{"version":1,"surprise":true}"#).is_err());
}

#[test]
fn the_total_css_is_bounded_across_records_and_user_styles() {
    // The spec's MAX_CSS_BYTES is per record and total: two records cannot hold 2 MiB.
    let half = "a".repeat(mercury_boosts::MAX_CSS_BYTES / 2 + 1);
    let mut boosts = Boosts::new();
    assert!(boosts.set_css(&site("one.example"), &half).is_ok());
    assert!(matches!(
        boosts.set_css(&site("two.example"), &half),
        Err(BoostsError::Record(
            mercury_boosts::RecordError::CssTooLarge
        ))
    ));

    // One record and one user style share the same total.
    let mut boosts = Boosts::new();
    assert!(boosts.set_css(&site("one.example"), &half).is_ok());
    assert!(boosts.add_user_style(UserStyle::everywhere(&half)).is_err());
}

#[test]
fn a_document_the_writer_builds_is_one_the_reader_reads() {
    // 31 scripts at the per-script limit stay under the stored document limit.
    let mut boosts = Boosts::new();
    let source = "a".repeat(mercury_boosts::MAX_SCRIPT_BYTES);
    for index in 0..31 {
        boosts
            .add_user_script(UserScript {
                scope: Scope::Everywhere,
                name: format!("s{index}"),
                source: source.clone(),
                run_at: RunAt::Idle,
            })
            .expect("under the per-script limit");
    }
    let text = boosts.to_json().expect("under the stored limit");
    assert!(
        text.len() <= mercury_boosts::MAX_DOCUMENT_BYTES,
        "{}",
        text.len()
    );
    assert_eq!(
        Boosts::from_json(&text)
            .expect("a saved document reads back")
            .user_scripts()
            .count(),
        31
    );

    // Two more cross the stored limit: the writer refuses what the reader refuses.
    for index in 31..33 {
        boosts
            .add_user_script(UserScript {
                scope: Scope::Everywhere,
                name: format!("s{index}"),
                source: source.clone(),
                run_at: RunAt::Idle,
            })
            .expect("the collection itself has no document limit");
    }
    assert!(matches!(boosts.to_json(), Err(BoostsError::TooLarge)));
}

#[test]
fn an_oversized_document_is_refused_without_being_parsed() {
    let big = format!(
        r#"{{"version":1,"user_styles":[{{"scope":"everywhere","css":"{}"}}]}}"#,
        "a".repeat(mercury_boosts::MAX_DOCUMENT_BYTES)
    );
    assert!(matches!(
        Boosts::from_json(&big),
        Err(BoostsError::TooLarge)
    ));
}
