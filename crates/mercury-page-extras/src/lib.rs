// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The pure models of the page-extras lane (W4-3).
//!
//! Each module is one feature's modelable half, written and tested without a window, a panel,
//! a engine or a database:
//!
//! - [`bookmark_tools`]: bookmark all tabs (MI07), sorting, bulk edit, tags, keyword/nickname
//!   expansion (MI08) and the bookmarks bar's drop target (MI09);
//! - [`bookmarklets`]: bookmarklets and user buttons (MI23), with O-11 held by construction;
//! - [`library`]: the Library hub's merged row model (MI05);
//! - [`notes`]: Markdown notes and quoting the page selection into one (MD38);
//! - [`page_watch`]: the Notify Me watcher (MD39);
//! - [`ui_modes`]: share mode and the hide-UI modes (MU18).
//!
//! Time is always passed in (`now_ms`, a [`std::time::Duration`]); nothing here reads a clock,
//! touches the disk, logs or names a UI type.

#![forbid(unsafe_code)]

mod encoding;

pub mod bookmark_tools;
pub mod bookmarklets;
pub mod library;
pub mod notes;
pub mod page_watch;
pub mod ui_modes;
