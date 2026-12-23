// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The tabs a browser has open, read from its session files, as neutral [`ImportedTab`]s.
//!
//! Firefox's session store is JSON compressed with [`mozlz4`](crate::mozlz4): `windows[].tabs[]`
//! each hold `entries[]` (the tab's history) and a 1-based `index` naming the entry shown, plus
//! `pinned` and `hidden`. Only the shown entry of each open tab is returned; closed tabs
//! (`_closedTabs`) are not. `about:` pages have no address to import and are left out, as are
//! addresses the URL policy refuses.
//!
//! Which file: the running browser keeps `sessionstore-backups/recovery.jsonlz4` current, while
//! `sessionstore.jsonlz4` is from the last clean shutdown, so recovery is tried first, then the
//! clean one, then the previous shutdown's backup. Chromium-family session files are a binary
//! format and are not read yet; see the crate report.

use std::path::Path;

use serde_json::Value;

use crate::model::{
    ImportError, ImportedTab, MAX_IMPORTED_TABS, MAX_TITLE_CHARS, MAX_URL_BYTES, importable_url,
    read_file_bounded,
};
use crate::mozlz4;
use crate::snapshot::file_name;

/// More than any real session file (a thousand tabs are a few megabytes).
const MAX_SESSION_BYTES: u64 = 256 << 20;

/// In order of preference; the first one that exists is read.
const SESSION_FILES: &[&str] = &[
    "sessionstore-backups/recovery.jsonlz4",
    "sessionstore.jsonlz4",
    "sessionstore-backups/previous.jsonlz4",
];

/// The open tabs of the Firefox profile at `profile`, in window order, at most `limit` (and
/// [`MAX_IMPORTED_TABS`]).
pub fn read_firefox_open_tabs(
    profile: &Path,
    limit: usize,
) -> Result<Vec<ImportedTab>, ImportError> {
    let cap = limit.min(MAX_IMPORTED_TABS);
    // A damaged recovery file must not hide a good clean-shutdown one: take the first file
    // that reads and parses, and report the first error only if none does.
    let mut first_error = None;
    for name in SESSION_FILES {
        let path = profile.join(name);
        match read_file_bounded(&path, MAX_SESSION_BYTES) {
            Ok(bytes) => match read_session(&path, &bytes, cap) {
                Ok(tabs) => return Ok(tabs),
                Err(error) => {
                    log::debug!(
                        "{}: {error}; trying the next session file",
                        file_name(&path)
                    );
                    first_error.get_or_insert(error);
                }
            },
            Err(ImportError::NotFound(_)) => {}
            Err(error) => {
                log::debug!(
                    "{}: {error}; trying the next session file",
                    file_name(&path)
                );
                first_error.get_or_insert(error);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| ImportError::NotFound(profile.join(SESSION_FILES[0]))))
}

/// The open tabs in one session file's bytes, at most `cap`.
fn read_session(path: &Path, bytes: &[u8], cap: usize) -> Result<Vec<ImportedTab>, ImportError> {
    let json = mozlz4::decode(bytes).ok_or_else(|| {
        ImportError::Malformed(format!("{}: not a complete mozLz4 file", file_name(path)))
    })?;
    let value: Value = serde_json::from_slice(&json)
        .map_err(|error| ImportError::Malformed(format!("{}: {error}", file_name(path))))?;
    let windows = value
        .get("windows")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ImportError::Malformed(format!(
                "{}: no \"windows\" array (not a session file)",
                file_name(path)
            ))
        })?;

    let mut tabs = Vec::new();
    let mut skipped = 0usize;
    for (window_index, window) in windows.iter().enumerate() {
        let Some(list) = window.get("tabs").and_then(Value::as_array) else {
            continue;
        };
        for tab in list {
            if tabs.len() >= cap {
                return Ok(tabs);
            }
            let Some(entries) = tab.get("entries").and_then(Value::as_array) else {
                skipped += 1;
                continue;
            };
            // Firefox's `index` is 1-based; a missing or out-of-range one means the last entry.
            let shown = tab
                .get("index")
                .and_then(Value::as_u64)
                .map_or(entries.len(), |index| index as usize)
                .saturating_sub(1)
                .min(entries.len().saturating_sub(1));
            let Some(entry) = entries.get(shown) else {
                skipped += 1;
                continue;
            };
            let Some(url) = entry.get("url").and_then(Value::as_str) else {
                skipped += 1;
                continue;
            };
            if url.starts_with("about:") || url.len() > MAX_URL_BYTES {
                skipped += 1;
                continue;
            }
            let Some(url) = importable_url(url).filter(|url| url.len() <= MAX_URL_BYTES) else {
                skipped += 1;
                continue;
            };
            tabs.push(ImportedTab {
                url,
                title: entry
                    .get("title")
                    .and_then(Value::as_str)
                    .filter(|title| !title.is_empty())
                    .map(|title| title.chars().take(MAX_TITLE_CHARS).collect()),
                window: window_index,
                pinned: tab.get("pinned").and_then(Value::as_bool).unwrap_or(false),
            });
        }
    }
    if skipped > 0 {
        log::debug!(
            "{}: left out {skipped} tabs that cannot be imported",
            file_name(path)
        );
    }
    Ok(tabs)
}
