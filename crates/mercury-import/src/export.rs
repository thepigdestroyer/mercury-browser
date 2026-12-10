// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Writing Mercury's history out for another browser or a spreadsheet.
//!
//! Two shapes: a plain CSV (`url,title,visited_at_ms`) that any spreadsheet or database tool
//! reads, and the `History.json` Safari documents for its own import ("Importing data exported
//! from Safari"), so a Safari user can take their history back. The JSON writer is the mirror
//! of [`crate::read_safari_export`]'s history reader.

use serde_json::{Map, Value};

use crate::model::ImportedVisit;

/// `url,title,visited_at_ms`, one visit per line, RFC 4180 quoting, `\r\n` line endings, and an
/// empty title for a visit without one. A field that begins `=`, `+`, `-` or `@` is prefixed
/// with `'` so a spreadsheet shows it as text instead of running it as a formula.
pub fn write_history_csv(visits: &[ImportedVisit]) -> String {
    let mut out = String::from("url,title,visited_at_ms\r\n");
    for visit in visits {
        push_csv_field(&mut out, &visit.url);
        out.push(',');
        push_csv_field(&mut out, visit.title.as_deref().unwrap_or(""));
        out.push(',');
        out.push_str(&visit.visited_at_ms.to_string());
        out.push_str("\r\n");
    }
    out
}

/// One field: quoted when it holds a comma, a quote or a line break; quotes doubled. A field a
/// spreadsheet would take as a formula is prefixed with a quote, the usual spreadsheet escape.
fn push_csv_field(out: &mut String, field: &str) {
    let formula = field.starts_with(['=', '+', '-', '@', '\t', '\r']);
    if field.contains([',', '"', '\n', '\r']) {
        out.push('"');
        if formula {
            out.push('\'');
        }
        for character in field.chars() {
            if character == '"' {
                out.push('"');
            }
            out.push(character);
        }
        out.push('"');
    } else {
        if formula {
            out.push('\'');
        }
        out.push_str(field);
    }
}

/// The `History.json` shape Apple documents: a `metadata` object (`browser_name`,
/// `browser_version`, `data_type: "history"`, `export_time_usec`, `schema_version`) and a
/// `history` array with one entry per visit (`url`, `title` when there is one, `time_usec`,
/// `visits_count: 1`). `export_time_usec` is the caller's clock, so the writer stays pure.
pub fn write_safari_history_json(visits: &[ImportedVisit], export_time_usec: i64) -> String {
    let metadata = Value::Object(Map::from_iter([
        ("browser_name".into(), Value::from("Mercury")),
        (
            "browser_version".into(),
            Value::from(env!("CARGO_PKG_VERSION")),
        ),
        ("data_type".into(), Value::from("history")),
        ("export_time_usec".into(), Value::from(export_time_usec)),
        ("schema_version".into(), Value::from(1)),
    ]));
    let history = visits
        .iter()
        .map(|visit| {
            let mut entry = Map::from_iter([
                ("url".into(), Value::from(visit.url.as_str())),
                (
                    "time_usec".into(),
                    Value::from(visit.visited_at_ms.saturating_mul(1_000)),
                ),
                ("visits_count".into(), Value::from(1)),
            ]);
            if let Some(title) = &visit.title {
                entry.insert("title".into(), Value::from(title.as_str()));
            }
            Value::Object(entry)
        })
        .collect::<Vec<_>>();
    let document = Value::Object(Map::from_iter([
        ("metadata".into(), metadata),
        ("history".into(), Value::Array(history)),
    ]));
    document.to_string()
}
