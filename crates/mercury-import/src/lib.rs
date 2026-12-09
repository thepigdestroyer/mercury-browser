// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Reads bookmarks and history that other browsers keep, and reads and writes the Netscape
//! bookmark file every browser can exchange.
//!
//! Everything here is a pure reader or writer that returns neutral values ([`ImportedNode`],
//! [`ImportedVisit`]); nothing writes to Mercury's own storage. Databases that another browser
//! may hold open are copied first and the copy is read, so a running browser's files are never
//! locked or changed.
//!
//! Profile discovery takes the directories to look in from the caller: the platform's
//! application-support directory on macOS (`~/Library/Application Support`), the config
//! directory and the home directory on Linux (`~/.config`, `~`), and `%LOCALAPPDATA%` and
//! `%APPDATA%` on Windows. Tests pass a directory of their own. The copies of databases go into
//! a directory the caller names in a [`ReadContext`], never the system's temporary directory.

#![forbid(unsafe_code)]

mod chromium;
mod export;
mod firefox;
mod model;
mod mozlz4;
mod netscape;
mod open_tabs;
mod safari_export;
mod search_engines;
mod snapshot;

pub use chromium::{find_chromium_profiles, read_chromium_bookmarks, read_chromium_history};
pub use export::{write_history_csv, write_safari_history_json};
pub use firefox::{find_firefox_profiles, read_firefox_bookmarks, read_firefox_history};
pub use model::{
    BrowserProfile, ImportError, ImportedEngine, ImportedNode, ImportedTab, ImportedVisit,
    MAX_DATABASE_BYTES, MAX_IMPORTED_TABS, MAX_IMPORTED_VISITS, MAX_TITLE_CHARS, MAX_URL_BYTES,
    ReadContext,
};
pub use netscape::{parse_netscape_bookmarks, write_netscape_bookmarks};
pub use open_tabs::read_firefox_open_tabs;
pub use safari_export::{SafariExport, read_safari_export};
pub use search_engines::{read_chromium_search_engines, read_firefox_search_engines};
