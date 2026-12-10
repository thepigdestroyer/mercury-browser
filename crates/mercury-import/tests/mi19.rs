// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! MI19 readers: open tabs and search engines from a browser profile. The Firefox files are
//! compressed with the test's own literal-only LZ4 encoder (the decoder is what is under
//! test); no real profile is ever read.

use std::path::{Path, PathBuf};

use mercury_import::{
    ImportError, ImportedEngine, ReadContext, read_chromium_search_engines, read_firefox_open_tabs,
    read_firefox_search_engines,
};

/// Wraps `data` as a `mozLz40` file holding one LZ4 sequence of literals only.
fn mozlz4(data: &[u8]) -> Vec<u8> {
    let mut out = b"mozLz40\0".to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    let mut remaining = data.len();
    let literals = remaining.min(15);
    remaining -= literals;
    out.push((literals as u8) << 4);
    if literals == 15 {
        while remaining >= 255 {
            out.push(255);
            remaining -= 255;
        }
        out.push(remaining as u8);
    }
    out.extend_from_slice(data);
    out
}

fn profile(root: &Path) -> PathBuf {
    let profile = root.join("Firefox/Profiles/abcd1234.default-release");
    std::fs::create_dir_all(&profile).unwrap();
    profile
}

fn write_mozlz4(path: &Path, json: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, mozlz4(json.as_bytes())).unwrap();
}

fn session_json() -> String {
    r#"{
      "version": ["sessionrestore", 1],
      "windows": [
        {
          "tabs": [
            { "entries": [ { "url": "https://one.example/", "title": "One" } ], "index": 1, "pinned": true },
            { "entries": [
                { "url": "https://first.example/", "title": "First" },
                { "url": "https://second.example/", "title": "Second" }
              ], "index": 2 },
            { "entries": [ { "url": "about:newtab" } ], "index": 1 },
            { "entries": [ { "url": "javascript:alert(1)" } ], "index": 1 },
            { "entries": [ { "url": "https://hidden.example/" } ], "index": 1, "hidden": true }
          ],
          "_closedTabs": [ { "entries": [ { "url": "https://closed.example/" } ], "index": 1 } ]
        },
        {
          "tabs": [
            { "entries": [ { "url": "https://two.example/" } ], "index": 1 }
          ]
        }
      ]
    }"#
    .to_owned()
}

#[test]
fn firefox_open_tabs_keep_the_selected_entry_window_and_pinned_state() {
    let root = tempfile::tempdir().unwrap();
    let profile = profile(root.path());
    write_mozlz4(
        &profile.join("sessionstore-backups/recovery.jsonlz4"),
        &session_json(),
    );

    let tabs = read_firefox_open_tabs(&profile, 100).unwrap();

    let rows = tabs
        .iter()
        .map(|tab| (tab.url.as_str(), tab.window, tab.pinned))
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        vec![
            ("https://one.example/", 0, true),
            ("https://second.example/", 0, false),
            ("https://hidden.example/", 0, false),
            ("https://two.example/", 1, false),
        ]
    );
    assert_eq!(tabs[0].title.as_deref(), Some("One"));
    assert_eq!(tabs[1].title.as_deref(), Some("Second"));
}

#[test]
fn the_running_browsers_recovery_file_wins_over_the_clean_shutdown_one() {
    let root = tempfile::tempdir().unwrap();
    let profile = profile(root.path());
    write_mozlz4(
        &profile.join("sessionstore.jsonlz4"),
        r#"{"windows":[{"tabs":[{"entries":[{"url":"https://stale.example/"}],"index":1}]}]}"#,
    );
    write_mozlz4(
        &profile.join("sessionstore-backups/recovery.jsonlz4"),
        r#"{"windows":[{"tabs":[{"entries":[{"url":"https://fresh.example/"}],"index":1}]}]}"#,
    );

    let tabs = read_firefox_open_tabs(&profile, 100).unwrap();
    assert_eq!(tabs[0].url, "https://fresh.example/");
}

#[test]
fn a_damaged_recovery_file_falls_back_to_the_clean_shutdown_one() {
    let root = tempfile::tempdir().unwrap();
    let profile = profile(root.path());
    std::fs::create_dir_all(profile.join("sessionstore-backups")).unwrap();
    std::fs::write(
        profile.join("sessionstore-backups/recovery.jsonlz4"),
        b"not mozlz4",
    )
    .unwrap();
    write_mozlz4(
        &profile.join("sessionstore.jsonlz4"),
        r#"{"windows":[{"tabs":[{"entries":[{"url":"https://clean.example/"}],"index":1}]}]}"#,
    );

    let tabs = read_firefox_open_tabs(&profile, 100).unwrap();

    assert_eq!(tabs[0].url, "https://clean.example/");
}

#[test]
fn open_tabs_are_capped_and_a_missing_or_damaged_file_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let profile = profile(root.path());
    assert!(matches!(
        read_firefox_open_tabs(&profile, 10),
        Err(ImportError::NotFound(_))
    ));

    std::fs::write(profile.join("sessionstore.jsonlz4"), b"not mozlz4").unwrap();
    assert!(matches!(
        read_firefox_open_tabs(&profile, 10),
        Err(ImportError::Malformed(_))
    ));

    write_mozlz4(&profile.join("sessionstore.jsonlz4"), &session_json());
    assert_eq!(read_firefox_open_tabs(&profile, 2).unwrap().len(), 2);
}

#[test]
fn firefox_search_engines_take_the_search_template_and_the_alias() {
    let root = tempfile::tempdir().unwrap();
    let profile = profile(root.path());
    write_mozlz4(
        &profile.join("search.json.mozlz4"),
        r#"{
          "version": 1,
          "metaData": { "aliasMap": { "@ddg": "duckduckgo" } },
          "engines": [
            { "id": "duckduckgo", "name": "DuckDuckGo", "hidden": false, "alias": "",
              "urls": [
                { "template": "https://duckduckgo.com/", "rels": ["searchform"] },
                { "template": "https://duckduckgo.com/?q={searchTerms}", "rels": [] }
              ] },
            { "id": "bad", "name": "Bad Engine",
              "urls": [ { "template": "javascript:alert({searchTerms})" } ] },
            { "id": "hidden", "name": "Hidden Engine", "hidden": true,
              "urls": [ { "template": "https://hidden.example/?q={searchTerms}" } ] },
            { "id": "wiki", "name": "Wikipedia", "alias": "@wiki",
              "urls": [ { "template": "https://en.wikipedia.org/?search={searchTerms}" } ] },
            { "id": "broken", "name": "Broken", "urls": [ { "template": "https://broken.example/" } ] }
          ]
        }"#,
    );

    let engines = read_firefox_search_engines(&profile).unwrap();

    assert_eq!(
        engines,
        vec![
            ImportedEngine {
                name: "DuckDuckGo".to_owned(),
                keyword: Some("@ddg".to_owned()),
                url_template: "https://duckduckgo.com/?q={searchTerms}".to_owned(),
            },
            ImportedEngine {
                name: "Wikipedia".to_owned(),
                keyword: Some("@wiki".to_owned()),
                url_template: "https://en.wikipedia.org/?search={searchTerms}".to_owned(),
            },
        ]
    );
}

#[test]
fn a_missing_or_damaged_firefox_search_file_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let profile = profile(root.path());
    assert!(matches!(
        read_firefox_search_engines(&profile),
        Err(ImportError::NotFound(_))
    ));
    std::fs::write(profile.join("search.json.mozlz4"), b"garbage").unwrap();
    assert!(matches!(
        read_firefox_search_engines(&profile),
        Err(ImportError::Malformed(_))
    ));
}

fn web_data(path: &Path, rows: &str) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE keywords(
             id INTEGER PRIMARY KEY,
             short_name VARCHAR NOT NULL,
             keyword VARCHAR NOT NULL,
             url VARCHAR NOT NULL,
             prepopulate_id INTEGER DEFAULT 0
         );
         {rows}"
    ))
    .unwrap();
}

#[test]
fn chromium_search_engines_come_from_the_keywords_table() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("Chrome/Default");
    std::fs::create_dir_all(&profile).unwrap();
    web_data(
        &profile.join("Web Data"),
        "INSERT INTO keywords (short_name, keyword, url) VALUES
           ('DuckDuckGo', 'ddg', 'https://duckduckgo.com/?q={searchTerms}'),
           ('No Template', '', 'https://plain.example/'),
           ('Script', '', 'javascript:alert({searchTerms})'),
           ('', '', 'https://nameless.example/?q={searchTerms}');",
    );
    let copies = root.path().join("copies");
    std::fs::create_dir_all(&copies).unwrap();

    let engines = read_chromium_search_engines(&profile, &ReadContext::new(copies)).unwrap();

    assert_eq!(
        engines,
        vec![ImportedEngine {
            name: "DuckDuckGo".to_owned(),
            keyword: Some("ddg".to_owned()),
            url_template: "https://duckduckgo.com/?q={searchTerms}".to_owned(),
        }]
    );
}

#[test]
fn a_missing_web_data_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let copies = root.path().join("copies");
    std::fs::create_dir_all(&copies).unwrap();
    assert!(matches!(
        read_chromium_search_engines(root.path(), &ReadContext::new(copies)),
        Err(ImportError::NotFound(_))
    ));
}
