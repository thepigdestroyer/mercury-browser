// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use talaria_core::{MAX_QUERY_CHARS, PaletteItem, fuzzy_match, rank_items};

fn item(id: &str, title: &str) -> PaletteItem {
    PaletteItem::new(id, title)
}

fn keyword_item(id: &str, title: &str, keywords: &[&str]) -> PaletteItem {
    PaletteItem {
        id: id.to_owned(),
        title: title.to_owned(),
        keywords: keywords
            .iter()
            .map(|keyword| (*keyword).to_owned())
            .collect(),
    }
}

#[test]
fn a_query_matches_as_a_subsequence_ignoring_case() {
    for (query, candidate) in [
        ("nt", "New Tab"),
        ("NEW", "new tab"),
        ("zt", "Zoom Tool"),
        ("é", "Café Élite"),
    ] {
        assert!(
            fuzzy_match(query, candidate).is_some(),
            "{query} should match {candidate}"
        );
    }
}

#[test]
fn a_query_whose_characters_are_missing_or_out_of_order_does_not_match() {
    for (query, candidate) in [
        ("tn", "New Tab"),
        ("xz", "New Tab"),
        ("ab", ""),
        ("new tab!", "New Tab"),
    ] {
        assert_eq!(
            fuzzy_match(query, candidate),
            None,
            "{query} should not match {candidate}"
        );
    }
}

#[test]
fn words_must_appear_in_the_order_they_were_typed() {
    assert!(fuzzy_match("new tab", "New Tab").is_some());
    assert!(fuzzy_match("tab new", "New Tab").is_none());
    assert!(fuzzy_match("newtab", "New Tab").is_some());
    // The space is matched like any other character, so it needs one in the candidate.
    assert!(fuzzy_match("new tab", "NewTab").is_none());
}

#[test]
fn runs_of_whitespace_in_the_query_count_as_one_space() {
    assert!(fuzzy_match("  new   tab ", "New Tab").is_some());
    assert!(fuzzy_match("new\ntab", "New Tab").is_some());
}

#[test]
fn an_empty_query_matches_everything_with_no_positions() {
    for candidate in ["", "New Tab"] {
        let matched = fuzzy_match("   ", candidate).expect("an empty query matches");
        assert_eq!(matched.positions, Vec::new());
        assert_eq!(matched.score, 0);
    }
}

#[test]
fn positions_are_character_indices_of_the_candidate() {
    let matched = fuzzy_match("cf", "Café").expect("C, a, f, é holds c then f");
    assert_eq!(matched.positions, vec![0, 2]);
    // é is two bytes, so a byte index after it would not be 3.
    let matched = fuzzy_match("fé", "Café").expect("f then é");
    assert_eq!(matched.positions, vec![2, 3]);
}

#[test]
fn the_match_starts_at_a_word_start_when_one_can_hold_it() {
    let matched = fuzzy_match("refresh", "Hard Refresh").expect("matches");
    assert_eq!(matched.positions.first(), Some(&5));
    let matched = fuzzy_match("tab", "Notable Tab").expect("matches");
    assert_eq!(matched.positions, vec![8, 9, 10]);
    // When the word start cannot hold the rest of the query, the earliest match is kept.
    let matched = fuzzy_match("ab", "xa b a").expect("matches");
    assert_eq!(matched.positions, vec![1, 3]);
}

#[test]
fn an_exact_match_scores_above_a_prefix_which_scores_above_the_rest() {
    let exact = fuzzy_match("reload", "Reload").expect("exact").score;
    let prefix = fuzzy_match("reload", "Reload Page").expect("prefix").score;
    let scattered = fuzzy_match("reload", "Reopen Last Download")
        .expect("subsequence")
        .score;
    assert!(exact > prefix, "{exact} > {prefix}");
    assert!(prefix > scattered, "{prefix} > {scattered}");
}

#[test]
fn a_match_at_a_word_start_scores_above_one_inside_a_word() {
    let start = fuzzy_match("tab", "Tab Group").expect("word start").score;
    let inside = fuzzy_match("tab", "Notable").expect("inside a word").score;
    assert!(start > inside, "{start} > {inside}");
}

#[test]
fn consecutive_characters_score_above_scattered_ones() {
    let together = fuzzy_match("abc", "xabcx").expect("together").score;
    let apart = fuzzy_match("abc", "axbxc").expect("apart").score;
    assert!(together > apart, "{together} > {apart}");
}

#[test]
fn matching_folds_case_for_non_ascii_titles_too() {
    assert!(fuzzy_match("CAFÉ", "café").is_some());
    // One lowercase character per character: ß stays ß, it is not ss.
    assert!(fuzzy_match("straße", "STRASSE").is_none());
    assert!(fuzzy_match("straße", "STRAẞE").is_some());
}

#[test]
fn a_query_over_the_cap_is_refused() {
    let at_cap = "a".repeat(MAX_QUERY_CHARS);
    let over = "a".repeat(MAX_QUERY_CHARS + 1);
    assert!(fuzzy_match(&at_cap, &at_cap).is_some());
    assert_eq!(fuzzy_match(&over, &over), None);
    assert!(rank_items(&over, &[item("a", "anything")], 10).is_empty());
}

#[test]
fn any_input_returns_instead_of_panicking() {
    for byte in 0..=127u8 {
        let text = String::from_utf8(vec![byte]).unwrap_or_default();
        let _ = fuzzy_match(&text, &text);
        let _ = fuzzy_match(&text, "New Tab");
        let _ = rank_items(&text, &[item("x", &text)], 5);
    }
    let long_query = "a".repeat(10_000);
    let long_title = "ab".repeat(5_000);
    assert_eq!(fuzzy_match(&long_query, &long_title), None);
    let started = std::time::Instant::now();
    assert!(fuzzy_match(&"ab".repeat(128), &long_title).is_some());
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

fn items() -> Vec<PaletteItem> {
    vec![
        item("new-tab", "New Tab"),
        item("new-window", "New Window"),
        item("close-tab", "Close Tab"),
        item("zoom-in", "Zoom In"),
        item("tab-search", "Search Tabs"),
        item("new-tab-page", "New Tab Page"),
    ]
}

#[test]
fn a_more_specific_title_ranks_first() {
    let items = items();
    let ranked = rank_items("new tab", &items, 10);
    let ids: Vec<&str> = ranked
        .iter()
        .map(|matched| items[matched.index].id.as_str())
        .collect();
    assert_eq!(ids, ["new-tab", "new-tab-page"]);
}

#[test]
fn equal_scores_keep_the_order_the_caller_gave() {
    let items = vec![item("first", "Alpha Beta"), item("second", "Alpha Gamma")];
    let ranked = rank_items("alpha", &items, 10);
    assert_eq!(
        ranked
            .iter()
            .map(|matched| matched.index)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
}

#[test]
fn a_keyword_matches_but_a_title_match_comes_first() {
    let items = vec![
        keyword_item("reload", "Reload", &["refresh"]),
        item("hard-refresh", "Hard Refresh"),
    ];
    let ranked = rank_items("refresh", &items, 10);
    assert_eq!(
        ranked
            .iter()
            .map(|matched| matched.index)
            .collect::<Vec<_>>(),
        vec![1, 0]
    );
    assert_eq!(ranked[0].title_positions.first(), Some(&5));
    assert!(ranked[1].title_positions.is_empty());
}

#[test]
fn an_empty_query_lists_items_in_order_up_to_the_limit() {
    let ranked = rank_items("", &items(), 3);
    assert_eq!(
        ranked
            .iter()
            .map(|matched| matched.index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert!(
        ranked
            .iter()
            .all(|matched| matched.score == 0 && matched.title_positions.is_empty())
    );
    assert!(rank_items("   ", &items(), 0).is_empty());
    assert_eq!(rank_items("", &items(), usize::MAX).len(), items().len());
}

#[test]
fn the_limit_caps_the_rows_after_ranking() {
    let items = items();
    assert_eq!(rank_items("", &items, 1).len(), 1);
    assert_eq!(rank_items("tab", &items, 2).len(), 2);
    assert!(rank_items("tab", &items, 0).is_empty());
}

#[test]
fn no_item_matching_gives_no_rows() {
    assert!(rank_items("qqq", &items(), 10).is_empty());
    assert!(rank_items("zzzz", &[], 10).is_empty());
}
