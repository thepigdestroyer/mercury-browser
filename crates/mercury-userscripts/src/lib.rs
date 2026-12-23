// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! User scripts and user styles without the engine (EXT-1, EE20).
//!
//! * [`metadata`]: the `// ==UserScript==` block.
//! * [`style`]: the `/* ==UserStyle== */` block and its `@-moz-document` targets.
//! * [`library`]: the installed scripts and their one JSON file.
//! * [`injection`]: what the shell hands to the engine for one entry.
//!
//! The engine-side types (`InjectionOptions`, the match-pattern matcher) are in
//! `servo-embedder-traits` (`mercury/ext/`); this crate is Servo-free and stays in the light pool.

mod injection;
mod library;
mod metadata;
pub mod style;

pub use injection::{
    CssOrigin, InjectionSpec, UserContentKind, World, looks_like_userscript, to_injection,
};
pub use library::{EntryId, Library, LibraryError, UserScriptEntry};
pub use metadata::{InjectInto, MetadataError, RunAt, ScriptMetadata, parse_script_metadata};
pub use style::{StyleMetadata, parse_style_metadata};
