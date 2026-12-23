/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane. Add types here only, never in a shared file.

use url::Url;

use crate::mercury::ext::{GlobSet, InjectionOptions, MatchPatternSet};

/// The hosts where an extension cannot be injected into the page (the stores): the host, and the
/// path prefix when the store lives under one.
const BLOCKED_STORE_HOSTS: &[(&str, &str)] = &[
    ("chromewebstore.google.com", "/"),
    ("chrome.google.com", "/webstore"),
    ("addons.mozilla.org", "/"),
    ("microsoftedge.microsoft.com", "/addons"),
];

/// WHAT a document is, for injection filtering (EE20). Pure data: the script thread builds it
/// from the load and calls [`select_injections`] once per load.
#[derive(Clone, Copy, Debug)]
pub struct DocumentFacts<'a> {
    /// The document's URL.
    pub url: &'a Url,
    /// The document's origin as `scheme://host:port/`, for documents whose URL is not their
    /// origin (`about:blank`, `data:`, `srcdoc`).
    pub origin_url: Option<&'a Url>,
    /// The parent's (or opener's) URL when it is known.
    pub creator_url: Option<&'a Url>,
    pub is_top_frame: bool,
    /// Whether this is the initial `about:blank` of a new frame.
    pub is_initial_about_blank: bool,
}

/// Whether a document is one of the surfaces where extension content is never injected
/// (spec D10, R14e section 2.33): Mercury's internal schemes, `about:` (except the blank and
/// srcdoc documents the caller decides about through `match_about_blank`), `view-source:`,
/// `chrome:`, `resource:`, `servo:`, another extension's `mercury-extension:` pages, and the
/// extension stores.
///
/// `own_extension` is the host of the extension that asks, if any: its own pages are not
/// blocked.
pub fn is_blocked_surface(url: &Url, own_extension: Option<&str>) -> bool {
    match url.scheme() {
        "mercury" | "view-source" | "chrome" | "resource" | "servo" => true,
        "about" => !matches!(url.path(), "blank" | "srcdoc"),
        "mercury-extension" => own_extension != url.host_str(),
        _ => {
            let host = url.host_str().unwrap_or("");
            BLOCKED_STORE_HOSTS.iter().any(|(blocked_host, path)| {
                host.eq_ignore_ascii_case(blocked_host) && url.path().starts_with(path)
            })
        }
    }
}

/// Whether a document's URL is one whose injection is decided by its creator or origin
/// (`about:blank`, `about:srcdoc`, `data:` and `blob:`).
fn is_opaque_document(url: &Url) -> bool {
    match url.scheme() {
        "about" => matches!(url.path(), "blank" | "srcdoc"),
        "data" | "blob" => true,
        _ => false,
    }
}

/// Which of `options` apply to this document, in input order (EE20, spec section 3.1).
///
/// `None` entries are legacy scripts or sheets: they always apply. For a `Some` entry, in order:
/// `all_frames == false` and not the top frame: no. A blocked surface: no. An `about:blank`,
/// `srcdoc`, `data:` or `blob:` document: matched against the creator's URL when
/// `match_about_blank`, against the origin only when `match_origin_as_fallback`, otherwise no.
/// Otherwise: some `matches` pattern must match, no `exclude_matches` may, `include_globs` (if
/// any) must match the URL string, no `exclude_globs` may. `file:` needs `allow_file_access`.
/// An empty `matches` list matches nothing.
pub fn select_injections(
    options: &[Option<&InjectionOptions>],
    facts: &DocumentFacts<'_>,
) -> Vec<usize> {
    let mut selected = Vec::new();
    for (index, option) in options.iter().enumerate() {
        let Some(options) = option else {
            selected.push(index);
            continue;
        };
        if !options.all_frames && !facts.is_top_frame {
            continue;
        }
        if is_blocked_surface(facts.url, options.extension_id.as_deref()) {
            continue;
        }
        if options.matches.is_empty() {
            continue;
        }

        if is_opaque_document(facts.url) {
            if options.match_about_blank {
                let Some(creator_url) = facts.creator_url else {
                    continue;
                };
                if is_blocked_surface(creator_url, options.extension_id.as_deref()) {
                    continue;
                }
                if !matches_url(options, creator_url) {
                    continue;
                }
                selected.push(index);
            } else if options.match_origin_as_fallback {
                let Some(origin_url) = facts.origin_url else {
                    continue;
                };
                if is_blocked_surface(origin_url, options.extension_id.as_deref()) {
                    continue;
                }
                if !matches_origin(options, origin_url) {
                    continue;
                }
                selected.push(index);
            }
            continue;
        }

        if matches_url(options, facts.url) {
            selected.push(index);
        }
    }
    selected
}

fn matches_url(options: &InjectionOptions, url: &Url) -> bool {
    if url.scheme() == "file" && !options.allow_file_access {
        return false;
    }
    let (matches, _) = MatchPatternSet::parse(&options.matches);
    if !matches.matches(url) {
        return false;
    }
    let (exclude_matches, _) = MatchPatternSet::parse(&options.exclude_matches);
    if exclude_matches.matches(url) {
        return false;
    }
    let include_globs = GlobSet::parse(&options.include_globs);
    if !include_globs.is_empty() && !include_globs.matches(url.as_str()) {
        return false;
    }
    let exclude_globs = GlobSet::parse(&options.exclude_globs);
    if exclude_globs.matches(url.as_str()) {
        return false;
    }
    true
}

fn matches_origin(options: &InjectionOptions, url: &Url) -> bool {
    if url.scheme() == "file" && !options.allow_file_access {
        return false;
    }
    let (matches, _) = MatchPatternSet::parse(&options.matches);
    if !matches.matches_origin_only(url) {
        return false;
    }
    let (exclude_matches, _) = MatchPatternSet::parse(&options.exclude_matches);
    if exclude_matches.matches_origin_only(url) {
        return false;
    }
    let include_globs = GlobSet::parse(&options.include_globs);
    if !include_globs.is_empty() && !include_globs.matches(url.as_str()) {
        return false;
    }
    let exclude_globs = GlobSet::parse(&options.exclude_globs);
    if exclude_globs.matches(url.as_str()) {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mercury::ext::{RunAt, ScriptWorld};

    fn url(text: &str) -> Url {
        Url::parse(text).expect("the test URL parses")
    }

    fn options(matches: &[&str]) -> InjectionOptions {
        InjectionOptions {
            matches: matches.iter().map(|m| (*m).to_owned()).collect(),
            run_at: RunAt::DocumentStart,
            world: ScriptWorld::Isolated,
            ..Default::default()
        }
    }

    fn facts<'a>(url: &'a Url) -> DocumentFacts<'a> {
        DocumentFacts {
            url,
            origin_url: None,
            creator_url: None,
            is_top_frame: true,
            is_initial_about_blank: false,
        }
    }

    #[test]
    fn a_legacy_entry_always_applies() {
        let page = url("https://example.com/");
        assert_eq!(select_injections(&[None], &facts(&page)), vec![0],);
    }

    #[test]
    fn a_new_style_entry_needs_a_matching_url() {
        let page = url("https://example.com/");
        let injected = options(&["https://example.com/*"]);
        let elsewhere = options(&["https://other.com/*"]);
        assert_eq!(
            select_injections(&[Some(&injected), Some(&elsewhere)], &facts(&page)),
            vec![0]
        );
    }

    #[test]
    fn an_empty_match_list_matches_nothing() {
        let page = url("https://example.com/");
        let empty = options(&[]);
        assert!(select_injections(&[Some(&empty)], &facts(&page)).is_empty());
    }

    #[test]
    fn all_frames_false_skips_iframes_and_true_keeps_them() {
        let page = url("https://example.com/");
        let mut frame_facts = facts(&page);
        frame_facts.is_top_frame = false;

        let top_only = options(&["https://example.com/*"]);
        assert!(select_injections(&[Some(&top_only)], &frame_facts).is_empty());

        let mut everywhere = top_only.clone();
        everywhere.all_frames = true;
        assert_eq!(
            select_injections(&[Some(&everywhere)], &frame_facts),
            vec![0]
        );
    }

    #[test]
    fn exclude_matches_and_globs_take_an_entry_out_again() {
        let page = url("https://example.com/private/x");
        let mut excluded = options(&["https://example.com/*"]);
        excluded.exclude_matches = vec!["https://example.com/private/*".to_owned()];
        assert!(select_injections(&[Some(&excluded)], &facts(&page)).is_empty());

        let mut globbed = options(&["https://example.com/*"]);
        globbed.include_globs = vec!["*private*".to_owned()];
        assert_eq!(select_injections(&[Some(&globbed)], &facts(&page)), vec![0]);

        let mut excluded_by_glob = options(&["https://example.com/*"]);
        excluded_by_glob.exclude_globs = vec!["*private*".to_owned()];
        assert!(select_injections(&[Some(&excluded_by_glob)], &facts(&page)).is_empty());
    }

    #[test]
    fn blocked_surfaces_get_nothing() {
        let blocked = options(&["*://*/*"]);
        for text in [
            "mercury://settings/",
            "view-source:https://example.com/",
            "chrome://settings/",
            "resource://gre/",
            "servo://x/",
            "about:config",
            "about:blank", // not a blank document: the caller's about:blank path handles it
            "https://chromewebstore.google.com/detail/x",
            "https://chrome.google.com/webstore/category/extensions",
            "https://addons.mozilla.org/en-US/firefox/",
            "https://microsoftedge.microsoft.com/addons/Microsoft-Edge-Extensions-Home",
            "mercury-extension://someone-else/page.html",
        ] {
            let page = url(text);
            assert!(
                select_injections(&[Some(&blocked)], &facts(&page)).is_empty(),
                "{text} was injected"
            );
        }
    }

    #[test]
    fn an_extensions_own_pages_are_not_a_blocked_surface() {
        assert!(!is_blocked_surface(
            &url("mercury-extension://mine/page.html"),
            Some("mine")
        ));
        assert!(is_blocked_surface(
            &url("mercury-extension://mine/page.html"),
            Some("other")
        ));
    }

    #[test]
    fn the_initial_about_blank_uses_the_creator_url_only_with_match_about_blank() {
        let blank = url("about:blank");
        let creator = url("https://example.com/");
        let mut blank_facts = facts(&blank);
        blank_facts.creator_url = Some(&creator);
        blank_facts.origin_url = Some(&creator);
        blank_facts.is_initial_about_blank = true;

        let injected = options(&["https://example.com/*"]);
        assert!(select_injections(&[Some(&injected)], &blank_facts).is_empty());

        let mut about_blank = injected.clone();
        about_blank.match_about_blank = true;
        assert_eq!(
            select_injections(&[Some(&about_blank)], &blank_facts),
            vec![0]
        );

        // Origin fallback: the origin matches even when the creator's exact path would not.
        let mut origin_only = options(&["https://example.com/*"]);
        origin_only.match_origin_as_fallback = true;
        let mut other_page = facts(&blank);
        let origin = url("https://example.com/");
        let deep_path = url("https://example.com/some/deep/path");
        other_page.origin_url = Some(&origin);
        other_page.creator_url = Some(&deep_path);
        assert_eq!(
            select_injections(&[Some(&origin_only)], &other_page),
            vec![0]
        );
        // Without the creator URL there is nothing to match for about_blank.
        let mut no_creator = facts(&blank);
        no_creator.origin_url = Some(&creator);
        assert!(select_injections(&[Some(&about_blank)], &no_creator).is_empty());
    }

    #[test]
    fn a_data_document_follows_the_same_creator_rule() {
        let data = url("data:text/html,<p>x</p>");
        let creator = url("https://example.com/");
        let mut facts = facts(&data);
        facts.creator_url = Some(&creator);
        let mut injected = options(&["https://example.com/*"]);
        injected.match_about_blank = true;
        assert_eq!(select_injections(&[Some(&injected)], &facts), vec![0]);
    }

    #[test]
    fn file_urls_need_allow_file_access() {
        let file = url("file:///tmp/page.html");
        let injected = options(&["file:///*"]);
        assert!(select_injections(&[Some(&injected)], &facts(&file)).is_empty());
        let mut allowed = injected.clone();
        allowed.allow_file_access = true;
        assert_eq!(select_injections(&[Some(&allowed)], &facts(&file)), vec![0]);
    }

    #[test]
    fn the_blocked_surface_rule_is_the_documented_one() {
        assert!(is_blocked_surface(&url("mercury://settings/"), None));
        assert!(is_blocked_surface(&url("about:config"), None));
        assert!(!is_blocked_surface(&url("about:blank"), None));
        assert!(!is_blocked_surface(&url("about:srcdoc"), None));
        assert!(is_blocked_surface(
            &url("mercury-extension://a/x"),
            Some("b")
        ));
        assert!(!is_blocked_surface(
            &url("mercury-extension://a/x"),
            Some("a")
        ));
        assert!(is_blocked_surface(
            &url("https://addons.mozilla.org/"),
            None
        ));
        assert!(!is_blocked_surface(&url("https://example.com/"), None));
        // The store path prefix matters: chrome.google.com is only blocked under /webstore.
        assert!(!is_blocked_surface(
            &url("https://chrome.google.com/other"),
            None
        ));
    }
}
