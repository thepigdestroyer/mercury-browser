// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What a page receives: CSS from broadest to narrowest, zapped selectors from narrowest to
//! broadest, and the scripts that run on the site.

use mercury_boosts::{Boosts, FontSetting, RunAt, Scope, Site, UserScript, UserStyle};

fn site(host: &str) -> Site {
    Site::new(host).expect("a valid site")
}

fn subdomains(host: &str) -> Site {
    Site::with_subdomains(host).expect("a valid site")
}

fn position(css: &str, needle: &str) -> usize {
    css.find(needle)
        .unwrap_or_else(|| panic!("{needle:?} is not in {css:?}"))
}

#[test]
fn css_runs_from_the_broadest_rule_to_the_narrowest() {
    let mut boosts = Boosts::new();
    boosts
        .add_user_style(UserStyle::everywhere("body { color: red; }"))
        .expect("valid");
    boosts
        .add_user_style(UserStyle::for_site(
            subdomains("example.com"),
            ".nav { color: blue; }",
        ))
        .expect("valid");
    boosts
        .set_css(&subdomains("example.com"), ".ad { display: none; }")
        .expect("valid");
    boosts
        .set_css(&site("www.example.com"), ".ad2 { display: none; }")
        .expect("valid");
    boosts
        .set_font(
            &subdomains("example.com"),
            Some(FontSetting::new(Some("Inter".to_owned()), Some(120)).expect("valid")),
        )
        .expect("valid");

    let css = boosts.css_for("www.example.com");

    assert!(position(&css, "body { color: red; }") < position(&css, ".nav { color: blue; }"));
    assert!(position(&css, ".nav { color: blue; }") < position(&css, ".ad { display: none; }"));
    assert!(position(&css, ".ad { display: none; }") < position(&css, ".ad2 { display: none; }"));
    assert!(position(&css, ".ad2 { display: none; }") < position(&css, "font-family"));
    assert!(css.contains(r#"font-family: "Inter" !important"#), "{css}");
    assert!(css.contains("font-size: 120% !important"), "{css}");
}

#[test]
fn a_site_only_gets_its_own_css_and_the_everywhere_styles() {
    let mut boosts = Boosts::new();
    boosts
        .add_user_style(UserStyle::everywhere("body { color: red; }"))
        .expect("valid");
    boosts
        .set_css(&site("example.com"), ".ad { display: none; }")
        .expect("valid");

    let css = boosts.css_for("other.example");

    assert!(css.contains("body { color: red; }"));
    assert!(!css.contains(".ad"), "{css}");
}

#[test]
fn zapped_selectors_come_from_the_narrowest_record_first_and_once() {
    let mut boosts = Boosts::new();
    boosts
        .add_zap(&subdomains("example.com"), ".broad")
        .expect("valid");
    boosts
        .add_zap(&site("www.example.com"), ".narrow")
        .expect("valid");
    boosts
        .add_zap(&subdomains("example.com"), ".narrow")
        .expect("valid");
    boosts
        .add_zap(&site("example.com"), ".elsewhere")
        .expect("valid");

    assert_eq!(
        boosts.zapped_for("www.example.com"),
        vec![".narrow".to_owned(), ".broad".to_owned()]
    );
}

#[test]
fn scripts_are_chosen_by_scope_and_run_at() {
    let mut boosts = Boosts::new();
    boosts
        .add_user_script(UserScript {
            scope: Scope::Everywhere,
            name: "everywhere".to_owned(),
            source: "void 1;".to_owned(),
            run_at: RunAt::DocumentStart,
        })
        .expect("valid");
    boosts
        .add_user_script(UserScript {
            scope: Scope::Site(subdomains("example.com")),
            name: "example".to_owned(),
            source: "void 2;".to_owned(),
            run_at: RunAt::DocumentStart,
        })
        .expect("valid");
    boosts
        .add_user_script(UserScript {
            scope: Scope::Site(site("example.com")),
            name: "example at the end".to_owned(),
            source: "void 3;".to_owned(),
            run_at: RunAt::DocumentEnd,
        })
        .expect("valid");

    let names = |boosts: &Boosts, host: &str, when| {
        boosts
            .scripts_for(host, when)
            .map(|script| script.name.clone())
            .collect::<Vec<_>>()
    };

    assert_eq!(
        names(&boosts, "www.example.com", RunAt::DocumentStart),
        ["everywhere", "example"]
    );
    assert_eq!(
        names(&boosts, "example.com", RunAt::DocumentEnd),
        ["example at the end"]
    );
    assert!(names(&boosts, "other.example", RunAt::DocumentStart) == ["everywhere"]);
}

#[test]
fn removing_a_record_removes_its_css_and_zaps() {
    let mut boosts = Boosts::new();
    let example = site("example.com");
    boosts
        .set_css(&example, ".ad { display: none; }")
        .expect("valid");
    boosts.add_zap(&example, ".ad").expect("valid");

    assert!(boosts.remove_record(&example));
    assert!(!boosts.remove_record(&example));
    assert!(boosts.record(&example).is_none());
    assert!(boosts.css_for("example.com").is_empty());
    assert!(boosts.zapped_for("example.com").is_empty());
}
