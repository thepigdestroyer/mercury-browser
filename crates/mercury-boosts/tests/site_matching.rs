// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Which host a Boosts record applies to.

use mercury_boosts::{Site, SiteError};

#[test]
fn a_site_matches_its_own_host_and_not_a_lookalike() {
    let site = Site::new("example.com").expect("a valid site");

    assert!(site.matches("example.com"));
    assert!(site.matches("EXAMPLE.COM"));
    assert!(site.matches("example.com."));
    assert!(
        !site.matches("www.example.com"),
        "subdomains are off by default"
    );
    assert!(!site.matches("notexample.com"));
    assert!(!site.matches("example.com.evil"));
    assert!(!site.matches("example.co"));
}

#[test]
fn subdomains_are_matched_on_a_label_boundary_when_asked() {
    let site = Site::with_subdomains("example.com").expect("a valid site");

    assert!(site.matches("example.com"));
    assert!(site.matches("www.example.com"));
    assert!(site.matches("a.b.example.com"));
    assert!(!site.matches("notexample.com"));
    assert!(!site.matches("example.com.evil"));
    assert!(!site.matches("example.co"));
}

#[test]
fn an_address_matches_exactly_even_with_subdomains_on() {
    let site = Site::with_subdomains("127.0.0.1").expect("a valid site");

    assert!(site.matches("127.0.0.1"));
    assert!(!site.matches("x.127.0.0.1"));
}

#[test]
fn a_site_keeps_its_normalised_host() {
    assert_eq!(
        Site::new("ExAmPle.COM.").expect("a valid site").host(),
        "example.com"
    );
    assert!(
        !Site::new("example.com")
            .expect("a valid site")
            .include_subdomains()
    );
    assert!(
        Site::with_subdomains("example.com")
            .expect("a valid site")
            .include_subdomains()
    );
}

#[test]
fn bad_sites_are_refused() {
    for bad in [
        "",
        " ",
        "exa mple.com",
        "https://example.com",
        "example.com/path",
        "example.com:8080",
        "-example.com",
        "example-.com",
        "a..b",
    ] {
        assert!(Site::new(bad).is_err(), "{bad:?} should be refused");
    }
    assert_eq!(Site::new("").unwrap_err(), SiteError::Empty);
}

#[test]
fn an_overlong_host_is_refused() {
    let too_long = format!("{}.com", "a".repeat(250));
    assert!(matches!(Site::new(&too_long), Err(SiteError::TooLong)));
}

#[test]
fn sites_are_ordered_by_host_then_subdomains() {
    let mut sites = [
        Site::with_subdomains("example.com").expect("valid"),
        Site::new("b.example").expect("valid"),
        Site::new("example.com").expect("valid"),
    ];
    sites.sort();

    assert_eq!(
        sites.map(|site| (site.host().to_owned(), site.include_subdomains())),
        [
            ("b.example".to_owned(), false),
            ("example.com".to_owned(), false),
            ("example.com".to_owned(), true),
        ]
    );
}
