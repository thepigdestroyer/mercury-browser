// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! History export: a plain CSV for spreadsheets and a `History.json` in the shape Safari
//! imports.

use std::io::{Cursor, Write};

use mercury_import::{
    ImportedVisit, ReadContext, read_safari_export, write_history_csv, write_safari_history_json,
};
use zip::write::SimpleFileOptions;

fn visit(url: &str, title: Option<&str>, visited_at_ms: i64) -> ImportedVisit {
    ImportedVisit {
        url: url.to_owned(),
        title: title.map(str::to_owned),
        visited_at_ms,
    }
}

#[test]
fn a_csv_quotes_titles_with_commas_quotes_and_newlines() {
    let visits = vec![
        visit("https://one.example/", Some("plain"), 1_000),
        visit("https://two.example/", Some("a, b"), 2_000),
        visit("https://three.example/", Some("say \"hi\""), 3_000),
        visit("https://four.example/", Some("line\nbreak"), 4_000),
        visit("https://five.example/", None, 5_000),
    ];

    assert_eq!(
        write_history_csv(&visits),
        "url,title,visited_at_ms\r\n\
         https://one.example/,plain,1000\r\n\
         https://two.example/,\"a, b\",2000\r\n\
         https://three.example/,\"say \"\"hi\"\"\",3000\r\n\
         https://four.example/,\"line\nbreak\",4000\r\n\
         https://five.example/,,5000\r\n"
    );
}

#[test]
fn an_empty_csv_is_just_the_header() {
    assert_eq!(write_history_csv(&[]), "url,title,visited_at_ms\r\n");
}

#[test]
fn a_csv_field_that_looks_like_a_formula_is_neutralized() {
    let visits = vec![
        visit("https://one.example/", Some("=1+1"), 1_000),
        visit("https://two.example/", Some("+2"), 2_000),
        visit("https://three.example/", Some("-3"), 3_000),
        visit("https://four.example/", Some("@x"), 4_000),
        visit("https://five.example/", Some("=a,b"), 5_000),
        visit("https://six.example/", Some("plain"), 6_000),
    ];

    assert_eq!(
        write_history_csv(&visits),
        "url,title,visited_at_ms\r\n\
         https://one.example/,'=1+1,1000\r\n\
         https://two.example/,'+2,2000\r\n\
         https://three.example/,'-3,3000\r\n\
         https://four.example/,'@x,4000\r\n\
         https://five.example/,\"'=a,b\",5000\r\n\
         https://six.example/,plain,6000\r\n"
    );
}

#[test]
fn the_safari_json_round_trips_through_the_safari_reader() {
    let visits = vec![
        visit("https://new.example/", Some("New"), 1_700_000_002_000),
        visit("https://old.example/", None, 1_600_000_001_000),
    ];
    let json = write_safari_history_json(&visits, 1_722_367_302_951_213);

    let metadata: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(metadata["metadata"]["data_type"], "history");
    assert_eq!(
        metadata["metadata"]["export_time_usec"],
        1_722_367_302_951_213_i64
    );
    assert_eq!(metadata["metadata"]["schema_version"], 1);
    assert_eq!(
        metadata["history"][0]["time_usec"],
        1_700_000_002_000_000_i64
    );
    assert!(metadata["history"][1].get("title").is_none());

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("export.zip");
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("History.json", SimpleFileOptions::default())
        .unwrap();
    writer.write_all(json.as_bytes()).unwrap();
    std::fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
    let copies = root.path().join("copies");
    std::fs::create_dir_all(&copies).unwrap();

    let read = read_safari_export(&path, 100, &ReadContext::new(copies)).unwrap();

    assert_eq!(read.history, visits);
}

#[test]
fn an_empty_safari_history_has_an_empty_array() {
    let json = write_safari_history_json(&[], 0);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["history"], serde_json::json!([]));
}
