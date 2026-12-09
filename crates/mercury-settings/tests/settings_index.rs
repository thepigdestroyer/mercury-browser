// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use std::collections::HashSet;

use mercury_settings::settings_index::{
    self, MAX_QUERY_BYTES, MAX_RESULTS, SettingsHit, SettingsSection,
};

fn first(query: &str) -> SettingsHit {
    *settings_index::search(query)
        .first()
        .unwrap_or_else(|| panic!("no hit for {query:?}"))
}

fn ids(query: &str) -> Vec<&'static str> {
    settings_index::search(query)
        .iter()
        .map(|hit| hit.entry.id)
        .collect()
}

#[test]
fn every_id_is_unique_and_every_section_has_a_row() {
    let mut seen = HashSet::new();
    for entry in settings_index::entries() {
        assert!(seen.insert(entry.id), "duplicate id {:?}", entry.id);
        assert!(!entry.title.trim().is_empty(), "{} has no title", entry.id);
        assert!(
            !entry
                .keywords
                .iter()
                .any(|keyword| keyword.trim().is_empty()),
            "{} has an empty keyword",
            entry.id
        );
    }
    for section in SettingsSection::ALL {
        assert!(
            settings_index::entries()
                .iter()
                .any(|entry| entry.section == section),
            "{section:?} has no row"
        );
    }
}

#[test]
fn the_sections_are_in_the_windows_order() {
    for (index, section) in SettingsSection::ALL.iter().enumerate() {
        assert_eq!(section.index(), index, "{section:?}");
    }
    assert_eq!(SettingsSection::General.title(), "General");
    assert_eq!(SettingsSection::Privacy.title(), "Privacy and security");
}

#[test]
fn an_empty_query_finds_nothing() {
    assert!(settings_index::search("").is_empty());
    assert!(settings_index::search("   ").is_empty());
    assert!(settings_index::search("\t\n ").is_empty());
}

#[test]
fn a_title_finds_its_row() {
    assert_eq!(first("home page").entry.id, "homepage");
    assert_eq!(first("https").entry.id, "https-only");
    assert_eq!(first("password generator").entry.id, "passwords.generator");
}

#[test]
fn matching_ignores_case() {
    assert_eq!(first("HOME PAGE").entry.id, first("home page").entry.id);
    assert_eq!(first("ThEmE").entry.id, "theme");
}

#[test]
fn every_word_must_match() {
    assert!(settings_index::search("home https").is_empty());
    assert!(settings_index::search("cookies orbit dial").is_empty());
}

#[test]
fn synonyms_find_rows() {
    assert_eq!(first("start page").entry.id, "homepage");
    assert_eq!(first("dark mode").entry.id, "theme");
    assert_eq!(first("autocomplete").entry.id, "search-suggestions");
}

#[test]
fn a_title_match_ranks_above_a_keyword_match() {
    let search = ids("search");
    let engine = search
        .iter()
        .position(|id| *id == "search-engine")
        .expect("the search engine row");
    let logins = search
        .iter()
        .position(|id| *id == "passwords.saved-logins")
        .expect("saved logins, which names search as a keyword");
    assert!(engine < logins, "{search:?}");
}

#[test]
fn the_section_title_finds_its_rows() {
    let privacy = ids("privacy");
    for id in [
        "block-ads-and-trackers",
        "https-only",
        "clear-browsing-data",
    ] {
        assert!(privacy.contains(&id), "{id} missing from {privacy:?}");
    }
}

#[test]
fn an_id_word_finds_its_rows() {
    for id in [
        "clear-history-on-exit",
        "clear-cookies-on-exit",
        "clear-cache-on-exit",
    ] {
        assert!(ids("exit").contains(&id), "{id} missing");
    }
}

#[test]
fn hits_are_ordered_by_score_and_capped() {
    assert!(
        settings_index::entries().len() > MAX_RESULTS,
        "the cap needs more rows than it keeps"
    );
    let hits = settings_index::search("e");
    assert_eq!(hits.len(), MAX_RESULTS);
    assert!(hits.windows(2).all(|pair| pair[0].score >= pair[1].score));
}

#[test]
fn a_long_query_is_cut_at_a_character_boundary() {
    // "é" is two bytes: a byte cut would land inside it.
    let accented = "é".repeat(MAX_QUERY_BYTES);
    assert!(settings_index::search(&accented).is_empty());
    assert!(settings_index::search(&"a".repeat(MAX_QUERY_BYTES * 4)).is_empty());
    assert!(settings_index::search(&"🦀".repeat(MAX_QUERY_BYTES)).is_empty());
}

#[test]
fn an_entry_is_found_by_id() {
    assert_eq!(
        settings_index::entry("https-only").map(|entry| entry.title),
        Some("Load pages over HTTPS only")
    );
    assert!(settings_index::entry("not-a-setting").is_none());
}
