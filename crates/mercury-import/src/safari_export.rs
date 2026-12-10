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

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

use crate::model::{
    ImportError, ImportedNode, ImportedVisit, MAX_IMPORTED_VISITS, MAX_TITLE_CHARS, MAX_URL_BYTES,
    ReadContext, importable_url,
};
use crate::netscape::{MAX_BOOKMARK_NODES, parse_netscape_bookmarks_bounded};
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
///
/// Deliberately neither `Clone` nor `Debug` by derivation: the password CSV is wiped when the
/// value is dropped ([`Zeroizing`]) and is redacted in the hand-written [`Debug`].
#[derive(Default)]
pub struct SafariExport {
    pub bookmarks: Vec<ImportedNode>,
    /// Newest first, at most the caller's limit (and [`MAX_IMPORTED_VISITS`]).
    pub history: Vec<ImportedVisit>,
    /// The `Passwords.csv` text as exported, so `mercury-passwords` can parse it. Nothing in
    /// this crate stores or logs a password.
    pub passwords_csv: Option<Zeroizing<String>>,
    /// Display names of the exported Safari extensions. Extensions cannot be imported.
    pub extensions: Vec<String>,
    /// How many payment cards the export holds. Cards are not imported yet.
    pub payment_cards: usize,
}

impl std::fmt::Debug for SafariExport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SafariExport")
            .field("bookmarks", &self.bookmarks.len())
            .field("history", &self.history.len())
            .field(
                "passwords_csv",
                &self.passwords_csv.as_ref().map(|csv| {
                    format_args!("<redacted, {} chars>", csv.chars().count()).to_string()
                }),
            )
            .field("extensions", &self.extensions)
            .field("payment_cards", &self.payment_cards)
            .finish()
    }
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
    bookmarks: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            archive: MAX_ARCHIVE_BYTES,
            entry: MAX_ENTRY_BYTES,
            total: MAX_TOTAL_UNCOMPRESSED,
            entries: MAX_ENTRIES,
            bookmarks: MAX_BOOKMARK_NODES,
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
    let mut file = std::fs::File::open(path).map_err(|error| ImportError::io(path, error))?;
    // The entry count and the central directory are read from the archive's own end record
    // first: `ZipArchive::new` preallocates for the count it declares, before any entry can be
    // checked, so a crafted record could ask for gigabytes.
    check_directory(&mut file, path, metadata.len(), limits.entries)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| ImportError::io(path, error))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| zip_error(path, error))?;
    debug_assert!(
        archive.len() <= limits.entries,
        "the end record was checked"
    );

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

        let bookmark_room = limits.bookmarks.saturating_sub(export.bookmarks.len());
        let entry_result = read_entry(&name, &bytes, &mut export, limit, bookmark_room, context);
        // The entry text is still in this buffer, passwords included; wipe it before freeing.
        bytes.zeroize();
        recognised |= entry_result?;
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

const END_OF_DIRECTORY_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_END_OF_DIRECTORY_SIGNATURE: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
/// The end-of-central-directory record without its comment.
const END_OF_DIRECTORY_LEN: usize = 22;
/// The fixed part of the ZIP64 end-of-central-directory record (the locator is 20 bytes).
const ZIP64_END_OF_DIRECTORY_LEN: usize = 56;

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}

/// Every end-of-central-directory record in `tail` that zip could consider, from the end
/// backwards. zip accepts a record whose comment ends at or before the end of the file (some
/// writers leave garbage after it), so the same relaxed test is used here.
fn end_of_directory_candidates(tail: &[u8]) -> impl Iterator<Item = usize> + '_ {
    let signature = END_OF_DIRECTORY_SIGNATURE.to_le_bytes();
    let last = tail.len().saturating_sub(END_OF_DIRECTORY_LEN);
    (0..=last).rev().filter(move |&at| {
        tail.len() >= END_OF_DIRECTORY_LEN
            && tail[at..at + 4] == signature
            && at + END_OF_DIRECTORY_LEN + usize::from(u16_at(tail, at + 20)) <= tail.len()
    })
}

/// Checks, before `ZipArchive` is built, that every end record in the search window declares
/// at most `max_entries` and that its central directory lies inside the file. The numbers come
/// from the archive's own records (the ZIP64 one when the classic fields are saturated), so
/// none of them is trusted.
fn check_directory(
    file: &mut std::fs::File,
    path: &Path,
    len: u64,
    max_entries: usize,
) -> Result<(), ImportError> {
    // The same window zip searches: the end record, its signature and the comment limit.
    let tail_len = len.min((END_OF_DIRECTORY_LEN + 4 + (1 << 16)) as u64);
    let mut tail = vec![0u8; tail_len as usize];
    file.seek(SeekFrom::Start(len - tail_len))
        .and_then(|_| file.read_exact(&mut tail))
        .map_err(|error| ImportError::io(path, error))?;
    let mut found = false;
    // Every candidate, not only the last one: zip walks them backwards and falls back to an
    // earlier record when a later one's directory does not parse, so a fake record in a
    // comment must not hide a real one that declares a huge count.
    for at in end_of_directory_candidates(&tail) {
        found = true;
        check_end_record(&tail, at, file, path, len, max_entries)?;
    }
    if !found {
        return Err(ImportError::Malformed(format!(
            "{}: no end-of-central-directory record",
            file_name(path)
        )));
    }
    Ok(())
}

/// Checks one end record: its entry count (from the ZIP64 record too) and that its central
/// directory lies inside the file.
fn check_end_record(
    tail: &[u8],
    at: usize,
    file: &mut std::fs::File,
    path: &Path,
    len: u64,
    max_entries: usize,
) -> Result<(), ImportError> {
    let malformed =
        |detail: String| ImportError::Malformed(format!("{}: {detail}", file_name(path)));
    let mut entries = u64::from(u16_at(tail, at + 10));
    let mut directory_size = u64::from(u32_at(tail, at + 12));
    let mut directory_offset = u64::from(u32_at(tail, at + 16));
    if entries == u64::from(u16::MAX)
        || directory_size == u64::from(u32::MAX)
        || directory_offset == u64::from(u32::MAX)
    {
        // The real values are in the ZIP64 record, whose locator sits just before the end
        // record.
        let locator = at
            .checked_sub(20)
            .ok_or_else(|| malformed("no ZIP64 locator".to_owned()))?;
        if u32_at(tail, locator) != ZIP64_LOCATOR_SIGNATURE {
            return Err(malformed("no ZIP64 locator".to_owned()));
        }
        let record_at = u64_at(tail, locator + 8);
        if record_at
            .checked_add(ZIP64_END_OF_DIRECTORY_LEN as u64)
            .is_none_or(|end| end > len)
        {
            return Err(malformed(
                "the ZIP64 end record runs past the end of the file".to_owned(),
            ));
        }
        let mut record = [0u8; ZIP64_END_OF_DIRECTORY_LEN];
        file.seek(SeekFrom::Start(record_at))
            .and_then(|_| file.read_exact(&mut record))
            .map_err(|error| ImportError::io(path, error))?;
        if u32_at(&record, 0) != ZIP64_END_OF_DIRECTORY_SIGNATURE {
            return Err(malformed(
                "no ZIP64 end-of-central-directory record".to_owned(),
            ));
        }
        entries = u64_at(&record, 32);
        directory_size = u64_at(&record, 40);
        directory_offset = u64_at(&record, 48);
    }
    if entries > max_entries as u64 {
        return Err(malformed(format!(
            "{entries} entries, more than {max_entries}"
        )));
    }
    if directory_offset
        .checked_add(directory_size)
        .is_none_or(|end| end > len)
    {
        return Err(malformed(
            "the central directory runs past the end of the file".to_owned(),
        ));
    }
    Ok(())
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
    bookmark_room: usize,
    context: &ReadContext,
) -> Result<bool, ImportError> {
    let lower = base_name(name).to_ascii_lowercase();
    if lower.ends_with(".html") || lower.ends_with(".htm") {
        if bookmark_room == 0 {
            return Ok(true);
        }
        let html = std::str::from_utf8(bytes).map_err(|_| malformed(name, "not UTF-8 text"))?;
        export
            .bookmarks
            .extend(parse_netscape_bookmarks_bounded(html, bookmark_room)?);
        return Ok(true);
    }
    if lower.ends_with(".csv") {
        // Copied straight into the wiped wrapper: no intermediate `String` is left behind,
        // and a second CSV is wiped when it is dropped instead of kept.
        let text = std::str::from_utf8(bytes).map_err(|_| malformed(name, "not UTF-8 text"))?;
        let text = Zeroizing::new(text.to_owned());
        if export.passwords_csv.is_none() {
            export.passwords_csv = Some(text);
        } else {
            log::debug!("{name}: another CSV file; only the first is taken as passwords");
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
            // Trimmed after every file, not only at the end: the global cap bounds what the
            // merged list holds, however many history files the archive has.
            newest_first(&mut export.history, limit.min(MAX_IMPORTED_VISITS));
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
        read_bytes_with(&archive(entries), limits)
    }

    fn read_bytes_with(bytes: &[u8], limits: Limits) -> Result<SafariExport, ImportError> {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("export.zip");
        std::fs::write(&path, bytes).unwrap();
        let context = ReadContext::new(root.path().join("copies"));
        read_with_limits(&path, 100, &context, limits)
    }

    fn tight_limits() -> Limits {
        Limits {
            archive: 4096,
            entry: 64,
            total: 128,
            entries: 2,
            bookmarks: 4,
        }
    }

    fn bookmarks_html(count: usize, name: &str) -> String {
        let mut html = String::from("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p>\n");
        for index in 0..count {
            html.push_str(&format!(
                "<DT><A HREF=\"https://example.com/{name}/{index}\">b{index}</A>\n"
            ));
        }
        html.push_str("</DL><p>");
        html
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

    /// A one-entry archive with its end record patched, so the declared values no longer
    /// match what the archive holds (what a hostile archive does on purpose).
    fn patched(patch: impl FnOnce(&mut Vec<u8>, usize)) -> Vec<u8> {
        let mut bytes = archive(&[("History.json", b"{}")]);
        let end = bytes.len() - END_OF_DIRECTORY_LEN;
        patch(&mut bytes, end);
        bytes
    }

    #[test]
    fn bookmarks_from_several_files_share_one_cap() {
        let first = bookmarks_html(3, "a");
        let second = bookmarks_html(3, "b");
        let limits = Limits {
            archive: 65_536,
            entry: 4096,
            total: 8192,
            entries: 4,
            bookmarks: 4,
        };
        let export = read_with(
            &[("a.html", first.as_bytes()), ("b.html", second.as_bytes())],
            limits,
        )
        .unwrap();
        assert_eq!(export.bookmarks.len(), 4);
    }

    #[test]
    fn a_crafted_entry_count_is_refused_before_the_archive_is_parsed() {
        let bytes = patched(|bytes, end| {
            // Entries on this disk, then the total: both say 200.
            bytes[end + 8..end + 12].copy_from_slice(&[200, 0, 200, 0]);
        });
        let error = read_bytes_with(&bytes, tight_limits()).unwrap_err();
        assert!(
            matches!(error, ImportError::Malformed(ref message) if message.contains("200 entries, more than 2")),
            "{error}"
        );
    }

    #[test]
    fn a_fake_end_record_in_a_comment_does_not_hide_the_real_entry_count() {
        // A real 200-entry archive whose end record is followed by a comment holding a fake
        // end record that claims one entry and a directory extent inside the file. zip walks
        // end records backwards and falls back past one whose directory does not parse, so
        // checking only the last record would hand the real 200-entry one to zip.
        let entries: Vec<(String, Vec<u8>)> = (0..200)
            .map(|index| (format!("file{index}.json"), b"{}".to_vec()))
            .collect();
        let refs: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        let mut bytes = archive(&refs);
        let real = bytes.len() - END_OF_DIRECTORY_LEN;
        // The fake record is the real record's comment, so it reaches the end of the file.
        bytes[real + 20..real + 22].copy_from_slice(&(END_OF_DIRECTORY_LEN as u16).to_le_bytes());
        let fake_at = bytes.len();
        let mut fake = [0u8; END_OF_DIRECTORY_LEN];
        fake[0..4].copy_from_slice(&END_OF_DIRECTORY_SIGNATURE.to_le_bytes());
        fake[8..10].copy_from_slice(&1u16.to_le_bytes());
        fake[10..12].copy_from_slice(&1u16.to_le_bytes());
        // An extent inside the file, but no central-directory header at its offset, so zip
        // rejects the fake and falls back to the real record.
        fake[12..16].copy_from_slice(&1u32.to_le_bytes());
        fake[16..20].copy_from_slice(&u32::try_from(fake_at - 1).unwrap().to_le_bytes());
        bytes.extend_from_slice(&fake);

        let limits = Limits {
            archive: 1 << 20,
            entries: 2,
            ..tight_limits()
        };
        let error = read_bytes_with(&bytes, limits).unwrap_err();
        assert!(
            matches!(error, ImportError::Malformed(ref message) if message.contains("200 entries, more than 2")),
            "{error}"
        );
    }

    #[test]
    fn a_crafted_zip64_entry_count_is_refused_before_the_archive_is_parsed() {
        let mut bytes = archive(&[("History.json", b"{}")]);
        let mut end = bytes.split_off(bytes.len() - END_OF_DIRECTORY_LEN);
        let directory_size = u64::from(u32_at(&end, 12));
        let directory_offset = u64::from(u32_at(&end, 16));
        let record_at = bytes.len() as u64;
        let mut record = [0u8; ZIP64_END_OF_DIRECTORY_LEN];
        record[0..4].copy_from_slice(&ZIP64_END_OF_DIRECTORY_SIGNATURE.to_le_bytes());
        record[4..12].copy_from_slice(&44u64.to_le_bytes());
        record[32..40].copy_from_slice(&50_000_000u64.to_le_bytes());
        record[40..48].copy_from_slice(&directory_size.to_le_bytes());
        record[48..56].copy_from_slice(&directory_offset.to_le_bytes());
        bytes.extend_from_slice(&record);
        let mut locator = [0u8; 20];
        locator[0..4].copy_from_slice(&ZIP64_LOCATOR_SIGNATURE.to_le_bytes());
        locator[8..16].copy_from_slice(&record_at.to_le_bytes());
        locator[16..20].copy_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&locator);
        // The classic record saturates its fields when the ZIP64 record holds the values.
        end[8..20].fill(0xFF);
        bytes.extend_from_slice(&end);

        let error = read_bytes_with(&bytes, tight_limits()).unwrap_err();
        assert!(
            matches!(error, ImportError::Malformed(ref message) if message.contains("50000000 entries")),
            "{error}"
        );
    }

    #[test]
    fn a_central_directory_past_the_file_end_is_refused() {
        let bytes = patched(|bytes, end| {
            let len = u32::try_from(bytes.len()).unwrap();
            bytes[end + 16..end + 20].copy_from_slice(&len.to_le_bytes());
        });
        let error = read_bytes_with(&bytes, tight_limits()).unwrap_err();
        assert!(
            matches!(error, ImportError::Malformed(ref message) if message.contains("central directory")),
            "{error}"
        );
    }
}
