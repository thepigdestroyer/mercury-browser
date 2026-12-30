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

/// The score a query gives one row, or 0 if the row is not among its hits.
fn score(query: &str, id: &str) -> u32 {
    settings_index::search(query)
        .iter()
        .find(|hit| hit.entry.id == id)
        .map_or(0, |hit| hit.score)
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
    let source = include_str!("../../mercury-ui/ui/settings/settings-window.slint");
    let mut remaining = source
        .split_once("sections: [")
        .expect("sidebar names")
        .1
        .split_once("];")
        .expect("sidebar end")
        .0;
    for (index, section) in SettingsSection::ALL.iter().enumerate() {
        assert_eq!(section.index(), index, "{section:?}");
        let (before, after) = remaining
            .split_once(&format!("\"{}\"", section.title()))
            .expect("section title");
        assert!(
            !before.contains('"'),
            "unindexed section before {section:?}"
        );
        remaining = after;
    }
    assert!(!remaining.contains('"'), "unindexed final section");
    assert_eq!(SettingsSection::General.title(), "General");
    assert_eq!(SettingsSection::Privacy.title(), "Privacy and security");
}

/// The ids one window file sends in `toggled(...)`/`chosen(...)`, in source order, without
/// repeats. Read from the .slint source so a renamed control fails here, not in a real window.
fn window_ids(file: &str) -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mercury-ui/ui/settings")
        .join(file);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let mut ids: Vec<String> = Vec::new();
    for line in source.lines() {
        for marker in [".toggled(\"", ".chosen(\""] {
            if let Some(at) = line.find(marker) {
                let rest = &line[at + marker.len()..];
                let id = &rest[..rest.find('"').expect("a closing quote")];
                if !ids.iter().any(|seen| seen == id) {
                    ids.push(id.to_owned());
                }
            }
        }
    }
    assert!(!ids.is_empty(), "no ids parsed from {file}");
    ids
}

#[test]
fn the_catalog_ids_are_the_windows_ids_in_the_windows_order() {
    let appearance = window_ids("appearance.slint");
    let tab_groups = window_ids("tab-groups.slint");
    let dispatched = || appearance.iter().chain(&tab_groups);

    // Every id the window sends names a row a search can find.
    for id in dispatched() {
        assert!(
            settings_index::entry(id).is_some(),
            "{id:?} is dispatched by the window but has no catalog row"
        );
    }

    // Every catalog row in these sections is one the window sends, except the appearance
    // rows settings-window.slint dispatches itself.
    let elsewhere = window_ids("settings-window.slint");
    for entry in settings_index::entries().iter().filter(|entry| {
        matches!(
            entry.section,
            SettingsSection::Appearance | SettingsSection::TabGroups
        )
    }) {
        assert!(
            dispatched().any(|id| id == entry.id) || elsewhere.iter().any(|id| id == entry.id),
            "catalog id {:?} names no control in the window",
            entry.id
        );
    }

    // The catalog lists those rows in the order the window draws them.
    for window in [&appearance, &tab_groups] {
        let catalog: Vec<&str> = settings_index::entries()
            .iter()
            .map(|entry| entry.id)
            .filter(|id| window.iter().any(|seen| seen == id))
            .collect();
        let expected: Vec<&str> = window.iter().map(String::as_str).collect();
        assert_eq!(catalog, expected);
    }
}

#[test]
fn the_limits_are_literal() {
    assert_eq!(MAX_QUERY_BYTES, 200);
    assert_eq!(MAX_RESULTS, 20);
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
    assert!(settings_index::search("cookies palette zoom").is_empty());
}

#[test]
fn synonyms_find_rows() {
    assert_eq!(first("start page").entry.id, "homepage");
    assert_eq!(first("dark mode").entry.id, "theme");
    assert_eq!(first("autocomplete").entry.id, "search-suggestions");
}

#[test]
fn hardware_acceleration_finds_the_gpu_switch() {
    assert_eq!(first("hardware acceleration").entry.id, "gpu-canvas");
    assert!(ids("hardware").contains(&"gpu-canvas"));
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
fn the_fields_rank_title_then_keyword_then_section_then_id() {
    // Each query matches its row through one field only: theme's title, a keyword of the
    // suggestions row, the Privacy section title, and auto-close-after's id part.
    let title = first("theme").score;
    let keyword = first("autocomplete").score;
    let section = first("privacy").score;
    let id = first("after").score;
    assert!(title > keyword, "title {title} <= keyword {keyword}");
    assert!(keyword > section, "keyword {keyword} <= section {section}");
    assert!(section > id, "section {section} <= id {id}");
}

#[test]
fn a_phrase_beats_the_same_words_scattered() {
    // Without the phrase bonus "start page" ties the start-up row (a title word plus a
    // keyword word) and catalog order would put start-up first.
    assert_eq!(first("start page").entry.id, "homepage");
    let scattered = score("start", "homepage") + score("page", "homepage");
    assert_eq!(first("start page").score - scattered, 40, "keyword phrase");

    assert_eq!(first("home page").entry.id, "homepage");
    let scattered = score("home", "homepage") + score("page", "homepage");
    assert_eq!(first("home page").score - scattered, 80, "title phrase");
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
fn an_id_part_matches_alone() {
    // "after" is in auto-close-after's id only: not its title, keywords or section. A query
    // that also matched a keyword would stay green with the id branch removed.
    assert_eq!(ids("after"), ["auto-close-after"]);
    assert_eq!(ids("aft"), ["auto-close-after"]);
}

#[test]
fn hits_are_ordered_by_score_and_capped() {
    assert!(
        settings_index::entries().len() > MAX_RESULTS,
        "the cap needs more rows than it keeps"
    );
    let hits = settings_index::search("e");
    // The exact 20, best first: an unstable sort would reorder the equal scores, and
    // truncating before sorting would keep the first 20 rows of the catalog instead (it
    // would drop experimental-web-features, the best hit, which is near the end).
    assert_eq!(
        hits.iter().map(|hit| hit.entry.id).collect::<Vec<_>>(),
        [
            "experimental-web-features",
            "search-engine",
            "ask-where-to-save",
            "site-data.exceptions",
            "startup",
            "homepage",
            "open-at-login",
            "default-zoom",
            "search-suggestions",
            "theme",
            "show-home-button",
            "show-bookmarks-bar",
            "command-click-opens-tab",
            "new-tab-becomes-active",
            "warn-before-quitting",
            "palette",
            "keys",
            "show-beside-names",
            "capture",
            "hold",
        ]
    );
    assert!(hits.windows(2).all(|pair| pair[0].score >= pair[1].score));
}

#[test]
fn a_long_query_is_cut_at_a_character_boundary() {
    // 'a' is one byte and "é" is two, so byte 200 falls inside an é: a naive
    // `&query[..200]` would panic here.
    let mid_character = format!("a{}", "é".repeat(MAX_QUERY_BYTES));
    assert!(settings_index::search(&mid_character).is_empty());
    assert!(settings_index::search(&"é".repeat(MAX_QUERY_BYTES)).is_empty());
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
