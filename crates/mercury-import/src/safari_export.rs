// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The ZIP that Safari writes with File › Export Browsing Data to File, the route that needs
//! no Full Disk Access.
//!
//! The layout is Apple's, as the "Importing data exported from Safari" article in the Safari
//! Services documentation describes it (read 2026-12-09): the ZIP holds a bookmarks HTML file
//! (the Netscape format, with the Reading List as a `com.apple.ReadingList` folder), a
//! passwords CSV (`Title,URL,Username,Password,Notes,OTPAuth`), and JSON files for browser
//! history, extensions and payment cards. **The file names are localized**; in `en_US` they
//! are `Bookmarks.html`, `Passwords.csv`, `History.json`, `Extensions.json` and
//! `PaymentCards.json`, and a history or extensions file is written per Safari profile with
//! the profile name as a suffix. Entries are therefore classified by their extension and, for
//! JSON, by the `metadata.data_type` inside (`"history"`, `"extensions"` or
//! `"payment_cards"`), never by file name.
//!
//! A history file's top-level object holds `"history"`, an array of visits with `url`,
//! optional `title`, `time_usec` (UNIX microseconds), and redirect-chain fields that are
//! already separate entries, so every array item is one visit. Extensions and payment cards
//! cannot be imported today: their names are returned for the summary and their cards are
//! only counted. Passwords are returned as the CSV text; parsing and storing them belongs to
//! `mercury-passwords`.
//!
//! Nothing is written to disk: the archive is read in place, entry by entry, with declared
//! and read sizes bounded so that a hostile or damaged ZIP cannot exhaust memory.

use std::io::Read;
use std::path::Path;

use serde_json::Value;

use crate::model::{
    ImportError, ImportedNode, ImportedVisit, MAX_IMPORTED_VISITS, MAX_TITLE_CHARS, MAX_URL_BYTES,
    ReadContext, importable_url,
};
use crate::netscape::parse_netscape_bookmarks;
use crate::snapshot::file_name;

/// The most an exported archive file may weigh. A full export of a heavy user (history of
/// years plus passwords) is far below this; the bound is the same order as the database one.
pub const MAX_ARCHIVE_BYTES: u64 = 1 << 30;
/// The most one entry inside the archive may weigh, uncompressed.
pub const MAX_ENTRY_BYTES: u64 = 512 << 20;
/// The most all read entries together may weigh, uncompressed.
pub const MAX_TOTAL_UNCOMPRESSED: u64 = 1 << 30;
/// How many entries an archive may hold. Safari writes a handful per profile.
pub const MAX_ENTRIES: usize = 64;

const MAX_EXTENSIONS: usize = 256;
const MAX_EXTENSION_NAME_CHARS: usize = 200;
/// Rows between cancellation checks while walking a history file.
const CANCEL_CHECK_ROWS: usize = 4096;

/// Everything Safari's export offers, in Mercury's neutral values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SafariExport {
    pub bookmarks: Vec<ImportedNode>,
    /// Newest first, at most the caller's limit (and [`MAX_IMPORTED_VISITS`]).
    pub history: Vec<ImportedVisit>,
    /// The `Passwords.csv` text as exported, so `mercury-passwords` can parse it. Nothing in
    /// this crate stores or logs a password.
    pub passwords_csv: Option<String>,
    /// Display names of the exported Safari extensions. Extensions cannot be imported.
    pub extensions: Vec<String>,
    /// How many payment cards the export holds. Cards are not imported yet.
    pub payment_cards: usize,
}

/// Reads the Safari export at `path`. `limit` caps the history visits returned; `context`
/// lets the caller cancel a large archive and is checked between entries and while walking
/// history rows.
pub fn read_safari_export(
    path: &Path,
    limit: usize,
    context: &ReadContext,
) -> Result<SafariExport, ImportError> {
    read_with_limits(path, limit, context, Limits::default())
}

#[derive(Clone, Copy)]
struct Limits {
    archive: u64,
    entry: u64,
    total: u64,
    entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            archive: MAX_ARCHIVE_BYTES,
            entry: MAX_ENTRY_BYTES,
            total: MAX_TOTAL_UNCOMPRESSED,
            entries: MAX_ENTRIES,
        }
    }
}

fn read_with_limits(
    path: &Path,
    limit: usize,
    context: &ReadContext,
    limits: Limits,
) -> Result<SafariExport, ImportError> {
    context.check()?;
    // Links are never followed.
    let metadata = std::fs::symlink_metadata(path).map_err(|error| ImportError::io(path, error))?;
    if !metadata.file_type().is_file() {
        return Err(ImportError::NotARegularFile(path.to_owned()));
    }
    if metadata.len() > limits.archive {
        return Err(ImportError::TooLarge {
            path: path.to_owned(),
            limit: limits.archive,
        });
    }
    let file = std::fs::File::open(path).map_err(|error| ImportError::io(path, error))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| zip_error(path, error))?;
    if archive.len() > limits.entries {
        return Err(ImportError::Malformed(format!(
            "{}: {} entries, more than {}",
            file_name(path),
            archive.len(),
            limits.entries
        )));
    }

    let mut export = SafariExport::default();
    let mut total: u64 = 0;
    let mut recognised = false;
    for index in 0..archive.len() {
        context.check()?;
        let entry = archive
            .by_index(index)
            .map_err(|error| zip_error(path, error))?;
        let name = entry
            .name()
            .map_err(|error| zip_error(path, error))?
            .into_owned();
        if entry.is_dir() || is_metadata_junk(&name) {
            continue;
        }
        let entry_path = path.join(&name);
        let declared = entry.size();
        if declared > limits.entry {
            return Err(ImportError::TooLarge {
                path: entry_path,
                limit: limits.entry,
            });
        }
        if total.saturating_add(declared) > limits.total {
            return Err(ImportError::TooLarge {
                path: entry_path,
                limit: limits.total,
            });
        }
        let mut bytes = Vec::with_capacity(declared.min(1 << 20) as usize);
        // Bounded again while reading: a data descriptor can declare less than it gives.
        entry
            .take(limits.entry + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| ImportError::io(&entry_path, error))?;
        if bytes.len() as u64 > limits.entry {
            return Err(ImportError::TooLarge {
                path: entry_path,
                limit: limits.entry,
            });
        }
        total += bytes.len() as u64;

        recognised |= read_entry(&name, &bytes, &mut export, limit, context)?;
    }
    if !recognised {
        return Err(ImportError::Malformed(format!(
            "{}: no Safari export files inside (bookmarks, passwords or JSON data)",
            file_name(path)
        )));
    }
    // Each history file comes out newest first on its own; profiles are merged, so order the
    // whole list and cut it once more.
    newest_first(&mut export.history, limit.min(MAX_IMPORTED_VISITS));
    Ok(export)
}

fn zip_error(path: &Path, error: zip::result::ZipError) -> ImportError {
    match error {
        zip::result::ZipError::Io(source) => ImportError::io(path, source),
        zip::result::ZipError::FileNotFound => ImportError::NotFound(path.to_owned()),
        other => ImportError::Malformed(format!("{}: {other}", file_name(path))),
    }
}

fn malformed(name: &str, detail: &str) -> ImportError {
    ImportError::Malformed(format!("{}: {detail}", base_name(name)))
}

/// The file's own name, without the folders a ZIP may wrap it in.
fn base_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// Entries macOS adds beside the real files (`__MACOSX/._History.json`, `.DS_Store`), which
/// are not part of Safari's export.
fn is_metadata_junk(name: &str) -> bool {
    let base = base_name(name);
    base.starts_with("._") || base == ".DS_Store" || name.starts_with("__MACOSX/")
}

/// Reads one entry into `export`; returns whether it was a file this export knows.
fn read_entry(
    name: &str,
    bytes: &[u8],
    export: &mut SafariExport,
    limit: usize,
    context: &ReadContext,
) -> Result<bool, ImportError> {
    let lower = base_name(name).to_ascii_lowercase();
    if lower.ends_with(".html") || lower.ends_with(".htm") {
        let html = std::str::from_utf8(bytes).map_err(|_| malformed(name, "not UTF-8 text"))?;
        export.bookmarks.extend(parse_netscape_bookmarks(html)?);
        return Ok(true);
    }
    if lower.ends_with(".csv") {
        let text =
            String::from_utf8(bytes.to_vec()).map_err(|_| malformed(name, "not UTF-8 text"))?;
        if export.passwords_csv.is_none() {
            export.passwords_csv = Some(text);
        }
        return Ok(true);
    }
    if !lower.ends_with(".json") {
        return Ok(false);
    }
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| malformed(name, &error.to_string()))?;
    match json_kind(&value) {
        Some(Kind::History) => {
            export
                .history
                .extend(read_history(&value, name, limit, context)?);
            Ok(true)
        }
        Some(Kind::Extensions) => {
            read_extensions(&value, name, &mut export.extensions)?;
            Ok(true)
        }
        Some(Kind::PaymentCards) => {
            let cards = value
                .get("payment_cards")
                .and_then(Value::as_array)
                .ok_or_else(|| malformed(name, "no \"payment_cards\" array"))?;
            export.payment_cards = export.payment_cards.saturating_add(cards.len());
            Ok(true)
        }
        None => Ok(false),
    }
}

enum Kind {
    History,
    Extensions,
    PaymentCards,
}

/// What a JSON file holds: its documented `metadata.data_type` first, then, for a file
/// without metadata, the array it carries.
fn json_kind(value: &Value) -> Option<Kind> {
    match value
        .get("metadata")
        .and_then(|metadata| metadata.get("data_type"))
        .and_then(Value::as_str)
    {
        Some("history") => return Some(Kind::History),
        Some("extensions") => return Some(Kind::Extensions),
        Some("payment_cards") => return Some(Kind::PaymentCards),
        _ => {}
    }
    if value.get("history").is_some_and(Value::is_array) {
        Some(Kind::History)
    } else if value.get("extensions").is_some_and(Value::is_array) {
        Some(Kind::Extensions)
    } else if value.get("payment_cards").is_some_and(Value::is_array) {
        Some(Kind::PaymentCards)
    } else {
        None
    }
}

/// The visits in one history file, newest first and capped after the address policy, like the
/// other history readers.
fn read_history(
    value: &Value,
    name: &str,
    limit: usize,
    context: &ReadContext,
) -> Result<Vec<ImportedVisit>, ImportError> {
    let entries = value
        .get("history")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed(name, "no \"history\" array"))?;
    let cap = limit.min(MAX_IMPORTED_VISITS);
    let mut visits: Vec<ImportedVisit> = Vec::new();
    let mut refused = 0usize;
    let mut timeless = 0usize;
    let mut unreadable = 0usize;
    for (index, entry) in entries.iter().enumerate() {
        if index % CANCEL_CHECK_ROWS == 0 {
            context.check()?;
        }
        let Some(object) = entry.as_object() else {
            unreadable += 1;
            continue;
        };
        let Some(url) = object.get("url").and_then(Value::as_str) else {
            unreadable += 1;
            continue;
        };
        let Some(visited_at_ms) = object
            .get("time_usec")
            .and_then(Value::as_i64)
            .filter(|micros| *micros > 0)
            .map(|micros| micros / 1_000)
            .filter(|milliseconds| *milliseconds > 0)
        else {
            timeless += 1;
            continue;
        };
        if url.len() > MAX_URL_BYTES {
            refused += 1;
            continue;
        }
        let Some(url) = importable_url(url).filter(|url| url.len() <= MAX_URL_BYTES) else {
            refused += 1;
            continue;
        };
        let title = object
            .get("title")
            .and_then(Value::as_str)
            .filter(|title| !title.is_empty())
            .map(|title| title.chars().take(MAX_TITLE_CHARS).collect());
        visits.push(ImportedVisit {
            url,
            title,
            visited_at_ms,
        });
        // Keeps a hostile file with millions of rows from filling memory: only the newest
        // `cap` can survive, so sorting twice as many and cutting them is cheap and enough.
        if visits.len() >= cap.saturating_mul(2).max(1) {
            newest_first(&mut visits, cap);
        }
    }
    newest_first(&mut visits, cap);
    if refused > 0 {
        log::debug!("{name}: left out {refused} visits to addresses that cannot be imported");
    }
    if timeless > 0 {
        log::debug!("{name}: left out {timeless} visits without a usable time");
    }
    if unreadable > 0 {
        log::warn!("{name}: skipped {unreadable} history rows that could not be read");
    }
    Ok(visits)
}

fn newest_first(visits: &mut Vec<ImportedVisit>, cap: usize) {
    visits.sort_by_key(|visit| std::cmp::Reverse(visit.visited_at_ms));
    visits.truncate(cap);
}

fn read_extensions(value: &Value, name: &str, into: &mut Vec<String>) -> Result<(), ImportError> {
    let extensions = value
        .get("extensions")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed(name, "no \"extensions\" array"))?;
    for extension in extensions {
        if into.len() >= MAX_EXTENSIONS {
            break;
        }
        if let Some(display) = extension.get("display_name").and_then(Value::as_str) {
            into.push(display.chars().take(MAX_EXTENSION_NAME_CHARS).collect());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::write::SimpleFileOptions;

    use super::*;

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn read_with(entries: &[(&str, &[u8])], limits: Limits) -> Result<SafariExport, ImportError> {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("export.zip");
        std::fs::write(&path, archive(entries)).unwrap();
        let context = ReadContext::new(root.path().join("copies"));
        read_with_limits(&path, 100, &context, limits)
    }

    fn tight_limits() -> Limits {
        Limits {
            archive: 4096,
            entry: 64,
            total: 128,
            entries: 2,
        }
    }

    #[test]
    fn an_entry_over_the_limit_is_refused_before_it_is_read() {
        let limits = tight_limits();
        assert!(matches!(
            read_with(&[("History.json", &[b'x'; 100])], limits),
            Err(ImportError::TooLarge { .. })
        ));
    }

    #[test]
    fn the_entries_together_may_not_pass_the_total_limit() {
        let limits = Limits {
            entry: 64,
            total: 100,
            ..tight_limits()
        };
        assert!(matches!(
            read_with(&[("a.bin", &[b'x'; 60]), ("b.bin", &[b'x'; 60])], limits),
            Err(ImportError::TooLarge { .. })
        ));
    }

    #[test]
    fn an_archive_over_the_limit_is_refused() {
        let limits = Limits {
            archive: 16,
            ..tight_limits()
        };
        assert!(matches!(
            read_with(&[("a.json", b"{}")], limits),
            Err(ImportError::TooLarge { .. })
        ));
    }

    #[test]
    fn too_many_entries_is_refused() {
        let limits = Limits {
            entries: 1,
            ..tight_limits()
        };
        assert!(matches!(
            read_with(&[("a.json", b"{}"), ("b.json", b"{}")], limits),
            Err(ImportError::Malformed(_))
        ));
    }
}
