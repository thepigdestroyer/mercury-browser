// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The Safari "Export Browsing Data to File" ZIP: the layout Apple documents (localized file
//! names; bookmarks HTML, passwords CSV, and JSON history/extensions/payment cards). Every
//! fixture is built here by the test; no real Safari data is ever read.

use std::io::{Cursor, Write};

use mercury_import::{
    ImportError, ImportedNode, ImportedVisit, ReadContext, SafariExport, parse_netscape_bookmarks,
    read_safari_export,
};
use zip::write::SimpleFileOptions;

const BOOKMARKS: &str = include_str!("fixtures/safari_export.html");

const PASSWORDS: &str = "Title,URL,Username,Password,Notes,OTPAuth\n\
Example,https://example.com/,me,secret,,\n\
Bank,https://bank.example/,me,longer,\"note, with comma\",\n";

fn history_file(entries: &str) -> String {
    format!(
        r#"{{"metadata":{{"browser_name":"Safari","browser_version":"18.2","data_type":"history","export_time_usec":1722367302951213,"schema_version":1}},"history":[{entries}]}}"#
    )
}

fn extensions_file() -> String {
    r#"{"metadata":{"browser_name":"Safari","browser_version":"18.2","data_type":"extensions","export_time_usec":1722367302951213,"schema_version":1},"extensions":[{"composed_identifier":"com.example.great-app.browser-extension (AB67HSA2XZ)","developer_name":"Example","display_name":"Great App","marketplace_lookup":{"store_identifier":"123456"}}]}"#.to_owned()
}

fn payment_cards_file() -> String {
    r#"{"metadata":{"browser_name":"Safari","browser_version":"18.2","data_type":"payment_cards","export_time_usec":1722367302951213,"schema_version":1},"payment_cards":[{"card_number":"0000000000000000","card_name":"My Bank Card","cardholder_name":"Mei Chen","card_expiration_month":11,"card_expiration_year":2027,"card_last_used_time_usec":1722730594744987}]}"#.to_owned()
}

/// A ZIP of `entries`, stored (and one deflated entry to prove the reader handles both).
fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (index, (name, data)) in entries.iter().enumerate() {
        let method = if index % 2 == 0 {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        writer
            .start_file(
                *name,
                SimpleFileOptions::default().compression_method(method),
            )
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// Writes the archive to a temporary file and reads it back.
fn read_zip(entries: &[(&str, &[u8])]) -> Result<SafariExport, ImportError> {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Safari export.zip");
    std::fs::write(&path, zip_bytes(entries)).unwrap();
    let copies = root.path().join("copies");
    std::fs::create_dir_all(&copies).unwrap();
    read_safari_export(&path, 1_000, &ReadContext::new(copies))
}

fn read_path(path: &std::path::Path) -> Result<SafariExport, ImportError> {
    let root = tempfile::tempdir().unwrap();
    let copies = root.path().join("copies");
    std::fs::create_dir_all(&copies).unwrap();
    read_safari_export(path, 1_000, &ReadContext::new(copies))
}

#[test]
fn an_en_us_export_is_read() {
    let history = history_file(
        r#"{"url":"https://www.apple.com/maps/","title":"Maps - Apple","time_usec":1722367302951310,"source_url":"https://maps.apple.com/","source_time_usec":1722367302951213,"visits_count":1},
           {"url":"https://maps.apple.com/","time_usec":1722367302951213,"destination_url":"https://www.apple.com/maps/","destination_time_usec":1722367302951310,"visits_count":1}"#,
    );
    let export = read_zip(&[
        ("Bookmarks.html", BOOKMARKS.as_bytes()),
        ("History.json", history.as_bytes()),
        ("Passwords.csv", PASSWORDS.as_bytes()),
        ("Extensions.json", extensions_file().as_bytes()),
        ("PaymentCards.json", payment_cards_file().as_bytes()),
    ])
    .expect("a full export should read");

    assert_eq!(
        export.bookmarks,
        parse_netscape_bookmarks(BOOKMARKS).unwrap()
    );
    assert_eq!(
        export.history,
        vec![
            ImportedVisit {
                url: "https://www.apple.com/maps/".to_owned(),
                title: Some("Maps - Apple".to_owned()),
                visited_at_ms: 1_722_367_302_951,
            },
            ImportedVisit {
                url: "https://maps.apple.com/".to_owned(),
                title: None,
                visited_at_ms: 1_722_367_302_951,
            },
        ]
    );
    assert_eq!(
        export.passwords_csv.as_ref().map(|csv| csv.as_str()),
        Some(PASSWORDS)
    );
    assert_eq!(export.extensions, vec!["Great App".to_owned()]);
    assert_eq!(export.payment_cards, 1);
}

#[test]
fn debug_output_names_no_password() {
    let export = read_zip(&[("Passwords.csv", PASSWORDS.as_bytes())]).unwrap();

    let shown = format!("{export:?}");

    assert!(!shown.contains("secret"), "{shown}");
    assert!(!shown.contains("longer"), "{shown}");
    assert!(shown.contains("<redacted"), "{shown}");
}

#[test]
fn localized_names_are_classified_by_extension_and_json_metadata() {
    let history =
        history_file(r#"{"url":"https://example.com/eins","time_usec":1700000000000000}"#);
    let export = read_zip(&[
        ("Lesezeichen.html", BOOKMARKS.as_bytes()),
        ("Verlauf.json", history.as_bytes()),
        ("Passwörter.csv", PASSWORDS.as_bytes()),
        ("Erweiterungen.json", extensions_file().as_bytes()),
        ("Zahlungskarten.json", payment_cards_file().as_bytes()),
    ])
    .expect("localized names should read");

    assert!(!export.bookmarks.is_empty());
    assert_eq!(export.history.len(), 1);
    assert_eq!(export.history[0].url, "https://example.com/eins");
    assert!(export.passwords_csv.is_some());
    assert_eq!(export.extensions.len(), 1);
    assert_eq!(export.payment_cards, 1);
}

#[test]
fn history_files_of_several_profiles_are_merged_newest_first() {
    let older = history_file(r#"{"url":"https://old.example/","time_usec":1600000000000000}"#);
    let newer = history_file(r#"{"url":"https://new.example/","time_usec":1700000000000000}"#);
    let middle = history_file(r#"{"url":"https://middle.example/","time_usec":1650000000000000}"#);

    let export = read_zip(&[
        ("History.json", older.as_bytes()),
        ("History - Work.json", newer.as_bytes()),
        ("History - School.json", middle.as_bytes()),
    ])
    .unwrap();

    let urls = export
        .history
        .iter()
        .map(|visit| visit.url.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        urls,
        vec![
            "https://new.example/",
            "https://middle.example/",
            "https://old.example/"
        ]
    );
}

#[test]
fn a_history_array_without_metadata_still_reads_as_history() {
    let file = r#"{"history":[{"url":"https://example.com/","time_usec":1700000000000000}]}"#;
    let export = read_zip(&[("Something.json", file.as_bytes())]).unwrap();
    assert_eq!(export.history.len(), 1);
}

#[test]
fn refused_and_unusable_history_rows_are_skipped() {
    let history = history_file(
        r#"{"url":"javascript:alert(1)","time_usec":1700000000000000},
           {"url":"https://ok.example/","title":"","time_usec":1700000000000000},
           {"url":"https://zero.example/","time_usec":0},
           {"url":"https://negative.example/","time_usec":-5},
           {"url":"not a url","time_usec":1700000000000000},
           {"url":"https://no-time.example/"},
           {"url":"HTTPS://Example.COM/Path?q=1","time_usec":1700000000000000}"#,
    );
    let export = read_zip(&[("History.json", history.as_bytes())]).unwrap();

    assert_eq!(
        export.history,
        vec![
            ImportedVisit {
                url: "https://ok.example/".to_owned(),
                title: None,
                visited_at_ms: 1_700_000_000_000,
            },
            ImportedVisit {
                url: "https://example.com/Path?q=1".to_owned(),
                title: None,
                visited_at_ms: 1_700_000_000_000,
            },
        ]
    );
}

#[test]
fn the_visit_limit_keeps_the_newest() {
    let history = history_file(
        r#"{"url":"https://one.example/","time_usec":1000000},
           {"url":"https://three.example/","time_usec":3000000},
           {"url":"https://two.example/","time_usec":2000000}"#,
    );
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("export.zip");
    std::fs::write(&path, zip_bytes(&[("History.json", history.as_bytes())])).unwrap();
    let copies = root.path().join("copies");
    std::fs::create_dir_all(&copies).unwrap();

    let export = read_safari_export(&path, 2, &ReadContext::new(copies)).unwrap();

    assert_eq!(
        export
            .history
            .iter()
            .map(|visit| visit.url.as_str())
            .collect::<Vec<_>>(),
        vec!["https://three.example/", "https://two.example/"]
    );
}

#[test]
fn each_history_file_is_trimmed_before_the_next_is_merged() {
    // Sixteen history files, each with more visits than the limit. Trimming only once, at the
    // end, would let the merged list hold 16 * limit visits and grow its capacity with them;
    // trimming after every file keeps it near the limit.
    let limit = 10;
    let files: Vec<(String, Vec<u8>)> = (0..16)
        .map(|file| {
            let entries = (0..limit)
                .map(|index| {
                    format!(
                        r#"{{"url":"https://example.com/{file}/{index}","time_usec":{}}}"#,
                        1_700_000_000_000_000u64 + (file * limit + index) as u64
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            (
                format!("History {file}.json"),
                history_file(&entries).into_bytes(),
            )
        })
        .collect();
    let entries: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("export.zip");
    std::fs::write(&path, zip_bytes(&entries)).unwrap();
    let copies = root.path().join("copies");
    std::fs::create_dir_all(&copies).unwrap();

    let export = read_safari_export(&path, limit, &ReadContext::new(copies)).unwrap();

    assert_eq!(export.history.len(), limit);
    assert!(
        export.history.capacity() <= 4 * limit,
        "the merged history kept room for {} visits; it should be trimmed after each file",
        export.history.capacity()
    );
}

#[test]
fn bookmarks_keep_their_tree_and_refused_addresses_are_left_out() {
    let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<DL><p>
  <DT><A HREF="https://kept.example/">Kept</A>
  <DT><A HREF="javascript:alert(1)">Refused</A>
</DL><p>"#;
    let export = read_zip(&[("Bookmarks.html", html.as_bytes())]).unwrap();
    assert_eq!(
        export.bookmarks,
        vec![ImportedNode::Bookmark {
            title: "Kept".to_owned(),
            url: "https://kept.example/".to_owned(),
            added_at_ms: None,
        }]
    );
}

#[test]
fn metadata_junk_and_directories_are_ignored() {
    let history = history_file(r#"{"url":"https://example.com/","time_usec":1700000000000000}"#);
    let export = read_zip(&[
        ("__MACOSX/._History.json", b"\x00\x05junk"),
        ("History.json", history.as_bytes()),
        (".DS_Store", b"junk"),
        ("folder/", b""),
    ])
    .unwrap();
    assert_eq!(export.history.len(), 1);
}

#[test]
fn a_missing_file_is_reported() {
    let root = tempfile::tempdir().unwrap();
    assert!(matches!(
        read_path(&root.path().join("nothing.zip")),
        Err(ImportError::NotFound(_))
    ));
}

#[test]
fn something_that_is_not_a_zip_is_malformed() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("not.zip");
    std::fs::write(&path, b"this is not a zip at all").unwrap();
    assert!(matches!(read_path(&path), Err(ImportError::Malformed(_))));
}

#[test]
fn a_zip_without_safari_files_is_malformed() {
    let result = read_zip(&[("readme.txt", b"hello")]);
    assert!(matches!(result, Err(ImportError::Malformed(_))));
}

#[test]
fn a_cancelled_read_stops() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("export.zip");
    std::fs::write(
        &path,
        zip_bytes(&[("History.json", history_file("").as_bytes())]),
    )
    .unwrap();
    let context = ReadContext::new(root.path().join("copies"));
    context.cancel();
    assert!(matches!(
        read_safari_export(&path, 10, &context),
        Err(ImportError::Cancelled)
    ));
}

#[test]
fn an_unreadable_bookmarks_entry_fails_the_read() {
    let result = read_zip(&[("Bookmarks.html", b"not html at all")]);
    assert!(matches!(result, Err(ImportError::Malformed(_))));
}
