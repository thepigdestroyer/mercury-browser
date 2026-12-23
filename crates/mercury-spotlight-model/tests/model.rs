// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The model the Spotlight glue applies: eligibility, items, snapshots and diffs.

use mercury_spotlight_model::{
    Changes, Domain, MAX_HISTORY_ITEMS, MAX_ITEMS, MAX_TITLE_CHARS, Page, ProfileKey, Snapshot,
    diff, domain_identifier, index_name, is_indexable, profile_domains, profile_key, snapshot,
    stable_id,
};

fn titled<'a>(url: &'a str, title: &'a str) -> Page<'a> {
    Page::with_title(url, title)
}

/// A fixed profile for the tests that do not care which one.
fn profile() -> ProfileKey {
    profile_key("/tmp/mercury-spotlight-model-test")
}

fn urls(snapshot: &Snapshot) -> Vec<&str> {
    snapshot
        .items()
        .iter()
        .map(|item| item.url.as_str())
        .collect()
}

#[test]
fn only_web_pages_are_indexable() {
    for url in [
        "https://a.test/x",
        "http://a.test",
        "https://a.test/",
        "http://a.test:8080/path?q=1#f",
        "HTTPS://A.TEST/X",
        "https://a.test/@user",
        "https://a.test/?next=@x",
        "https://[::1]:8080/x",
    ] {
        assert!(is_indexable(url), "{url}");
    }
    for url in [
        "",
        "   ",
        "not a url",
        "mercury://settings",
        "about:blank",
        "file:///etc/hosts",
        "data:text/html,x",
        "blob:https://a.test/1",
        "javascript:alert(1)",
        "ftp://a.test/",
        "https://",
        "https:///path",
        "https://user:pw@a.test/",
        "https://user@a.test/",
        "https://a.test/x\u{0}y",
        "https://a.test/\ny",
        // Non-empty authorities that do not name a host.
        "https://:8080/",
        "https:// a.test/",
        "https://[::1",
        "https://[::1]x/",
        "https://./",
        "https://a.test:/",
        "https://a.test:abc/",
    ] {
        assert!(!is_indexable(url), "{url:?}");
    }
    let longest = format!("https://a.test/{}", "x".repeat(2_048 - 15));
    assert_eq!(longest.chars().count(), 2_048);
    assert!(is_indexable(&longest));
    assert!(!is_indexable(&format!("{longest}x")));
}

#[test]
fn a_page_becomes_an_item() {
    let snapshot = snapshot(&profile(), &[titled("https://a.test/x", "  A page  ")], &[]);
    let [item] = snapshot.items() else {
        panic!("one item");
    };
    assert_eq!(item.domain, Domain::Bookmarks);
    assert_eq!(item.url, "https://a.test/x");
    assert_eq!(item.title, "A page");
    assert_eq!(item.description, "https://a.test/x");
    assert_eq!(
        item.identifier,
        format!("{}.{}", profile().as_str(), stable_id("https://a.test/x"))
    );
}

#[test]
fn the_identifier_does_not_change_with_the_title_or_the_domain() {
    let first = snapshot(&profile(), &[titled("https://a.test/x", "One")], &[]);
    let renamed = snapshot(&profile(), &[titled("https://a.test/x", "Two")], &[]);
    let history = snapshot(&profile(), &[], &[titled("https://a.test/x", "One")]);
    assert_eq!(first.items()[0].identifier, renamed.items()[0].identifier);
    assert_eq!(first.items()[0].identifier, history.items()[0].identifier);
    assert_ne!(
        first.items()[0].identifier,
        snapshot(&profile(), &[titled("https://a.test/y", "One")], &[]).items()[0].identifier
    );
}

#[test]
fn two_profiles_never_share_an_item_identifier() {
    // Apple documents `uniqueIdentifier` as unique to the application group, not to the index
    // name, so the profile key is part of it: one profile's delete cannot name the other's item.
    let one = snapshot(
        &profile_key("/tmp/profile-one"),
        &[titled("https://a.test/x", "A")],
        &[],
    );
    let two = snapshot(
        &profile_key("/tmp/profile-two"),
        &[titled("https://a.test/x", "A")],
        &[],
    );
    let first = &one.items()[0].identifier;
    let second = &two.items()[0].identifier;
    assert_ne!(first, second);
    let changes = diff(&one, &snapshot(&profile_key("/tmp/profile-one"), &[], &[]));
    assert_eq!(changes.remove.as_slice(), std::slice::from_ref(first));
    assert!(!changes.remove.contains(second));
}

#[test]
fn titles_are_trimmed_collapsed_and_capped() {
    let item = |title: Option<&str>, url: &str| {
        snapshot(&profile(), &[Page { url, title }], &[]).items()[0]
            .title
            .clone()
    };
    assert_eq!(item(Some("  a \n\t b  "), "https://a.test/"), "a b");
    assert_eq!(item(Some("a\u{0}b"), "https://a.test/"), "a b");
    assert_eq!(item(None, "https://a.test/"), "a.test");
    assert_eq!(item(Some("   "), "https://a.test/x"), "a.test");
    assert_eq!(item(None, "http://a.test:8080/x"), "a.test:8080");

    let long = "é".repeat(300);
    let capped = item(Some(&long), "https://a.test/");
    assert_eq!(capped.chars().count(), MAX_TITLE_CHARS);
    assert!(capped.ends_with('…'));

    // The cap counts grapheme clusters: a combining mark and a ZWJ emoji stay whole.
    let combining = "e\u{301}";
    let capped = item(Some(&combining.repeat(300)), "https://a.test/");
    assert_eq!(
        capped,
        format!("{}…", combining.repeat(MAX_TITLE_CHARS - 1))
    );
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}";
    let capped = item(Some(&family.repeat(300)), "https://a.test/");
    assert_eq!(capped, format!("{}…", family.repeat(MAX_TITLE_CHARS - 1)));
}

#[test]
fn bookmarks_come_first_and_a_url_appears_once() {
    let snapshot = snapshot(
        &profile(),
        &[
            titled("https://a.test/x", "Bookmark"),
            titled("https://a.test/x", "Again"),
        ],
        &[
            titled("https://a.test/x", "History"),
            titled("https://b.test/", "B"),
        ],
    );
    assert_eq!(urls(&snapshot), ["https://a.test/x", "https://b.test/"]);
    assert_eq!(snapshot.items()[0].domain, Domain::Bookmarks);
    assert_eq!(snapshot.items()[0].title, "Bookmark");
    assert_eq!(snapshot.items()[1].domain, Domain::History);
}

#[test]
fn history_is_capped_at_a_thousand() {
    let history_urls: Vec<String> = (0..MAX_HISTORY_ITEMS + 5)
        .map(|index| format!("https://h.test/{index}"))
        .collect();
    let history: Vec<Page> = history_urls.iter().map(|url| Page::new(url)).collect();
    let snapshot = snapshot(&profile(), &[], &history);
    assert_eq!(snapshot.len(), MAX_HISTORY_ITEMS);
    assert_eq!(snapshot.items()[0].url, "https://h.test/0");
}

#[test]
fn bookmarks_can_fill_the_total_cap() {
    // Bookmarks are filled first, so a full bookmark list leaves no room for history (the spec
    // allows it; the name says what actually happens).
    let bookmark_urls: Vec<String> = (0..MAX_ITEMS + 5)
        .map(|index| format!("https://b.test/{index}"))
        .collect();
    let bookmarks: Vec<Page> = bookmark_urls.iter().map(|url| Page::new(url)).collect();
    let history_urls: Vec<String> = (0..MAX_HISTORY_ITEMS)
        .map(|index| format!("https://h.test/{index}"))
        .collect();
    let history: Vec<Page> = history_urls.iter().map(|url| Page::new(url)).collect();
    let snapshot = snapshot(&profile(), &bookmarks, &history);
    assert_eq!(snapshot.len(), MAX_ITEMS);
    assert!(
        snapshot
            .items()
            .iter()
            .all(|item| item.domain == Domain::Bookmarks)
    );
}

#[test]
fn history_uses_the_room_bookmarks_leave() {
    let bookmark_urls: Vec<String> = (0..10)
        .map(|index| format!("https://b.test/{index}"))
        .collect();
    let bookmarks: Vec<Page> = bookmark_urls.iter().map(|url| Page::new(url)).collect();
    let history_urls: Vec<String> = (0..MAX_HISTORY_ITEMS + 5)
        .map(|index| format!("https://h.test/{index}"))
        .collect();
    let history: Vec<Page> = history_urls.iter().map(|url| Page::new(url)).collect();
    let snapshot = snapshot(&profile(), &bookmarks, &history);
    assert_eq!(snapshot.len(), 10 + MAX_HISTORY_ITEMS);
    assert_eq!(
        snapshot
            .items()
            .iter()
            .filter(|item| item.domain == Domain::History)
            .count(),
        MAX_HISTORY_ITEMS
    );
}

#[test]
fn a_snapshot_finds_items_by_identifier() {
    let indexed = snapshot(&profile(), &[titled("https://a.test/x", "A")], &[]);
    let identifier = &indexed.items()[0].identifier;
    assert_eq!(
        indexed.find(identifier).map(|item| item.url.as_str()),
        Some("https://a.test/x")
    );
    assert!(indexed.find("unknown").is_none());
    assert_eq!(indexed.len(), 1);
    assert!(!indexed.is_empty());
    assert!(snapshot(&profile(), &[], &[]).is_empty());
}

#[test]
fn an_unchanged_snapshot_changes_nothing() {
    let pages = [
        titled("https://a.test/x", "A"),
        titled("https://b.test/", "B"),
    ];
    let one = snapshot(&profile(), &pages, &[]);
    let two = snapshot(&profile(), &pages, &[]);
    assert_eq!(diff(&one, &two), Changes::default());
    assert!(diff(&one, &two).is_empty());
}

#[test]
fn a_new_page_is_upserted() {
    let before = snapshot(&profile(), &[titled("https://a.test/x", "A")], &[]);
    let after = snapshot(
        &profile(),
        &[
            titled("https://a.test/x", "A"),
            titled("https://b.test/", "B"),
        ],
        &[],
    );
    let changes = diff(&before, &after);
    assert_eq!(changes.upsert.len(), 1);
    assert_eq!(changes.upsert[0].url, "https://b.test/");
    assert!(changes.remove.is_empty());
}

#[test]
fn a_removed_page_is_deleted_in_identifier_order() {
    let key = profile();
    let first = format!("{}.{}", key.as_str(), stable_id("https://a.test/x"));
    let second = format!("{}.{}", key.as_str(), stable_id("https://b.test/"));
    let before = snapshot(
        &profile(),
        &[
            titled("https://b.test/", "B"),
            titled("https://a.test/x", "A"),
        ],
        &[],
    );
    let after = snapshot(&profile(), &[], &[]);
    let changes = diff(&before, &after);
    assert!(changes.upsert.is_empty());
    let mut expected = [first, second];
    expected.sort();
    assert_eq!(changes.remove, expected);
}

#[test]
fn a_renamed_bookmark_is_one_upsert() {
    let before = snapshot(&profile(), &[titled("https://a.test/x", "Old")], &[]);
    let after = snapshot(&profile(), &[titled("https://a.test/x", "New")], &[]);
    let changes = diff(&before, &after);
    assert_eq!(changes.upsert.len(), 1);
    assert_eq!(changes.upsert[0].title, "New");
    assert!(changes.remove.is_empty());
}

#[test]
fn a_url_moving_from_history_to_bookmarks_is_an_upsert_of_one_identifier() {
    let before = snapshot(&profile(), &[], &[titled("https://a.test/x", "A")]);
    let after = snapshot(&profile(), &[titled("https://a.test/x", "A")], &[]);
    let changes = diff(&before, &after);
    assert_eq!(changes.upsert.len(), 1);
    assert_eq!(changes.upsert[0].domain, Domain::Bookmarks);
    assert_eq!(changes.upsert[0].identifier, before.items()[0].identifier);
    assert!(changes.remove.is_empty());
}

#[test]
fn a_profile_key_is_short_stable_and_path_specific() {
    let one = profile_key("/Users/a/Library/Application Support/Mercury");
    let two = profile_key("/Users/a/Library/Application Support/Mercury");
    let other = profile_key("/Users/a/Library/Application Support/Mercury-work");
    assert_eq!(one, two);
    assert_ne!(one, other);
    assert_eq!(one.as_str().len(), 16);
    assert!(
        one.as_str()
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );
}

#[test]
fn domains_are_per_profile_and_never_bare() {
    let key = profile_key("/tmp/profile");
    assert_eq!(
        profile_domains(&key),
        [
            format!("bookmarks.{}", key.as_str()),
            format!("history.{}", key.as_str())
        ]
    );
    for domain in profile_domains(&key) {
        assert_ne!(domain, "bookmarks");
        assert_ne!(domain, "history");
    }
}

#[test]
fn a_domain_key_is_a_fixed_width_profile_key() {
    // The key type is the contract: it is always 16 hex digits, so no key can carry a dot or be
    // a prefix of another profile's key, however the caller spells the directory.
    let key = profile_key("/tmp/profile");
    assert_eq!(key.as_str().len(), 16);
    assert!(
        key.as_str()
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );
    assert_eq!(
        domain_identifier(Domain::History, &key),
        format!("history.{}", key.as_str())
    );
    assert_eq!(
        domain_identifier(Domain::Bookmarks, &key),
        format!("bookmarks.{}", key.as_str())
    );
    let other = profile_key("/tmp/profile-2");
    assert_ne!(key, other);
    for domain in [Domain::History, Domain::Bookmarks] {
        let one = domain_identifier(domain, &key);
        let two = domain_identifier(domain, &other);
        assert!(!one.starts_with(&two));
        assert!(!two.starts_with(&one));
    }
}

#[test]
fn the_index_name_carries_the_bundle_and_the_profile() {
    let key = profile_key("/tmp/profile");
    assert_eq!(
        index_name("io.github.thepigdestroyer.mercury-browser", &key),
        format!("io.github.thepigdestroyer.mercury-browser.{}", key.as_str())
    );
}
