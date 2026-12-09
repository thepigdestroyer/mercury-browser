// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The reader-page shelf and the `mercury-reader:` URLs.

use mercury_reader::shelf::{
    READER_SCHEME, ReaderPageId, ReaderShelf, open_reader_page, parse_reader_url, reader_shelf,
};
use mercury_reader::{Article, ReaderStyle};

#[test]
fn pages_round_trip() {
    let shelf = ReaderShelf::new();
    let first = shelf.insert("<p>one</p>".to_owned());
    let second = shelf.insert("<p>two</p>".to_owned());
    assert_ne!(first, second);
    assert_eq!(shelf.get(first).as_deref(), Some("<p>one</p>"));
    assert_eq!(shelf.get(second).as_deref(), Some("<p>two</p>"));
    assert_eq!(shelf.len(), 2);
    assert!(!shelf.is_empty());
}

#[test]
fn an_unknown_id_has_no_page() {
    let shelf = ReaderShelf::new();
    assert_eq!(shelf.get(ReaderPageId(99)), None);
    assert!(shelf.is_empty());
}

#[test]
fn a_page_url_names_its_id() {
    assert_eq!(ReaderPageId(7).url(), "mercury-reader:7");
    assert_eq!(
        parse_reader_url(&ReaderPageId(7).url()),
        Some(ReaderPageId(7))
    );
}

#[test]
fn urls_parse_with_a_query_or_a_hash() {
    assert_eq!(parse_reader_url("mercury-reader:3"), Some(ReaderPageId(3)));
    assert_eq!(
        parse_reader_url("mercury-reader:3?x=1"),
        Some(ReaderPageId(3))
    );
    assert_eq!(
        parse_reader_url("mercury-reader:3#top"),
        Some(ReaderPageId(3))
    );
    assert_eq!(parse_reader_url("mercury-reader:/3"), Some(ReaderPageId(3)));
    assert_eq!(parse_reader_url("3"), Some(ReaderPageId(3)));
}

#[test]
fn bad_urls_parse_to_nothing() {
    for url in [
        "mercury-reader:",
        "mercury-reader:0",
        "mercury-reader:abc",
        "mercury-reader:-1",
        "https://example.com/3",
        "",
    ] {
        assert_eq!(parse_reader_url(url), None, "{url:?}");
    }
}

fn article() -> Article {
    Article {
        url: "https://example.com/a".to_owned(),
        title: "A Title".to_owned(),
        byline: None,
        site_name: None,
        excerpt: None,
        language: Some("en".to_owned()),
        content_html: "<p>hello</p>".to_owned(),
        text: "hello".to_owned(),
        word_count: 1,
        toc: Vec::new(),
    }
}

#[test]
fn opening_a_page_renders_it_and_keeps_it_on_the_run_shelf() {
    let url = open_reader_page(&article(), ReaderStyle::new());
    assert!(url.starts_with(&format!("{READER_SCHEME}:")), "{url}");
    let id = parse_reader_url(&url).expect("the id");
    let page = reader_shelf().get(id).expect("the page");
    assert!(page.contains("<title>A Title</title>"), "{page}");
    assert!(page.contains("<p>hello</p>"), "{page}");
}
