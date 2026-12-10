// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The `// ==UserScript== ... // ==/UserScript==` metadata block (Greasemonkey, Tampermonkey,
//! Violentmonkey).

use std::fmt;

use serde::{Deserialize, Serialize};

/// When the script runs (Greasemonkey's `@run-at`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum RunAt {
    DocumentStart,
    DocumentEnd,
    #[default]
    DocumentIdle,
}

/// Where the script runs (Greasemonkey's `@inject-into`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum InjectInto {
    /// The page's own world.
    Page,
    /// A content-script world.
    ContentScript,
    /// The manager decides (this crate treats it as `ContentScript`; see `injection.rs`).
    #[default]
    Auto,
}

/// What the block of one script says. Every value is text: nothing is fetched or run here.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ScriptMetadata {
    pub name: String,
    pub namespace: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    /// `@match` patterns.
    pub matches: Vec<String>,
    /// `@exclude` globs.
    pub excludes: Vec<String>,
    /// `@include` globs (or `<all_urls>`-style patterns).
    pub includes: Vec<String>,
    /// `@exclude-match` patterns.
    pub exclude_matches: Vec<String>,
    pub run_at: RunAt,
    /// `@noframes`.
    pub no_frames: bool,
    /// `@grant` values, in order. `none` means the script gets no `GM_*` API.
    pub grants: Vec<String>,
    pub inject_into: InjectInto,
    /// Every other key, and every known key whose value was refused, in order: the metadata block
    /// is never silently lossy. `@require`, `@resource` and `@connect` are refused (never fetched
    /// here), and a regex `@include /.../` is refused (no RE2 in the engine).
    pub unknown: Vec<(String, String)>,
}

/// Why a metadata block could not be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MetadataError {
    /// There is no `==UserScript==` block.
    NoBlock,
    /// The block was never closed.
    UnclosedBlock,
}

impl fmt::Display for MetadataError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NoBlock => write!(formatter, "the script has no ==UserScript== block"),
            Self::UnclosedBlock => write!(formatter, "the ==UserScript== block is never closed"),
        }
    }
}

impl std::error::Error for MetadataError {}

/// The lines between the markers of a metadata block, with the comment syntax removed.
fn block_lines<'a>(
    source: &'a str,
    open: &str,
    close: &str,
) -> Result<Vec<&'a str>, MetadataError> {
    let mut inside = false;
    let mut closed = false;
    let mut lines = Vec::new();
    for line in source.lines() {
        let line = line.trim();
        if !inside {
            if line.contains(open) {
                inside = true;
            }
            continue;
        }
        if line.contains(close) {
            closed = true;
            break;
        }
        lines.push(line);
    }
    if !inside {
        return Err(MetadataError::NoBlock);
    }
    if !closed {
        return Err(MetadataError::UnclosedBlock);
    }
    Ok(lines)
}

/// Split `// @key value` into (`key`, `value`); `None` for a line that is not a key.
pub(crate) fn key_value(line: &str) -> Option<(String, String)> {
    let rest = line.trim_start_matches('/').trim_start_matches('*').trim();
    let rest = rest.strip_prefix('@')?;
    let (key, value) = match rest.split_once(char::is_whitespace) {
        Some((key, value)) => (key, value.trim()),
        None => (rest, ""),
    };
    Some((key.to_ascii_lowercase(), value.to_owned()))
}

/// Whether a `@include` value is a `/regex/` (refused: the engine has no RE2).
fn is_regex(value: &str) -> bool {
    value.len() >= 2 && value.starts_with('/') && value.ends_with('/')
}

/// Parse the `==UserScript==` block of `source`.
pub fn parse_script_metadata(source: &str) -> Result<ScriptMetadata, MetadataError> {
    let mut metadata = ScriptMetadata::default();
    for line in block_lines(source, "==UserScript==", "==/UserScript==")? {
        let Some((key, value)) = key_value(line) else {
            continue;
        };
        match key.as_str() {
            "name" => metadata.name = value,
            "namespace" => metadata.namespace = Some(value),
            "version" => metadata.version = Some(value),
            "description" => metadata.description = Some(value),
            "match" => metadata.matches.push(value),
            "exclude" => metadata.excludes.push(value),
            "include" if is_regex(&value) => metadata.unknown.push((key, value)),
            "include" => metadata.includes.push(value),
            "exclude-match" => metadata.exclude_matches.push(value),
            "run-at" => {
                metadata.run_at = match value.as_str() {
                    "document-start" => RunAt::DocumentStart,
                    "document-end" => RunAt::DocumentEnd,
                    "document-idle" => RunAt::DocumentIdle,
                    _ => {
                        metadata.unknown.push((key, value));
                        RunAt::DocumentIdle
                    }
                }
            }
            "noframes" => metadata.no_frames = true,
            "grant" => metadata.grants.push(value),
            "inject-into" => {
                metadata.inject_into = match value.as_str() {
                    "page" => InjectInto::Page,
                    "content" => InjectInto::ContentScript,
                    "auto" => InjectInto::Auto,
                    _ => {
                        metadata.unknown.push((key, value));
                        InjectInto::Auto
                    }
                }
            }
            // Parsed and refused: the manager never fetches anything in this lane.
            _ => metadata.unknown.push((key, value)),
        }
    }
    if metadata.name.is_empty() {
        metadata.name = "Unnamed script".to_owned();
    }
    Ok(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = r#"
// ==UserScript==
// @name        Example
// @namespace   https://example.com
// @version     1.2
// @description Hides things
// @match       https://example.com/*
// @match       https://*.example.org/a/*
// @include     *://docs.example.com/*
// @include     /^https?:\/\/regex\.example\//
// @exclude     https://example.com/private/*
// @exclude-match https://other.example.com/*
// @run-at      document-start
// @noframes
// @grant       none
// @inject-into content
// @require     https://cdn.example.com/lib.js
// @resource    icon https://example.com/icon.png
// @connect     api.example.com
// @unknown-key some value
// ==/UserScript==

(function () {})();
"#;

    #[test]
    fn every_field_is_read() {
        let metadata = parse_script_metadata(SCRIPT).expect("the block parses");
        assert_eq!(metadata.name, "Example");
        assert_eq!(metadata.namespace.as_deref(), Some("https://example.com"));
        assert_eq!(metadata.version.as_deref(), Some("1.2"));
        assert_eq!(metadata.description.as_deref(), Some("Hides things"));
        assert_eq!(
            metadata.matches,
            vec!["https://example.com/*", "https://*.example.org/a/*"]
        );
        assert_eq!(metadata.includes, vec!["*://docs.example.com/*"]);
        assert_eq!(metadata.excludes, vec!["https://example.com/private/*"]);
        assert_eq!(
            metadata.exclude_matches,
            vec!["https://other.example.com/*"]
        );
        assert_eq!(metadata.run_at, RunAt::DocumentStart);
        assert!(metadata.no_frames);
        assert_eq!(metadata.grants, vec!["none"]);
        assert_eq!(metadata.inject_into, InjectInto::ContentScript);
    }

    #[test]
    fn refused_and_unknown_keys_are_kept_in_order() {
        let metadata = parse_script_metadata(SCRIPT).expect("the block parses");
        assert_eq!(
            metadata.unknown,
            vec![
                (
                    "include".to_owned(),
                    r"/^https?:\/\/regex\.example\//".to_owned()
                ),
                (
                    "require".to_owned(),
                    "https://cdn.example.com/lib.js".to_owned()
                ),
                (
                    "resource".to_owned(),
                    "icon https://example.com/icon.png".to_owned()
                ),
                ("connect".to_owned(), "api.example.com".to_owned()),
                ("unknown-key".to_owned(), "some value".to_owned()),
            ]
        );
    }

    #[test]
    fn defaults_are_document_idle_auto_frames_and_no_known_keys() {
        let metadata =
            parse_script_metadata("// ==UserScript==\n// @name X\n// ==/UserScript==\n").unwrap();
        assert_eq!(metadata.run_at, RunAt::DocumentIdle);
        assert_eq!(metadata.inject_into, InjectInto::Auto);
        assert!(!metadata.no_frames);
        assert!(metadata.grants.is_empty());
        assert!(metadata.unknown.is_empty());
    }

    #[test]
    fn a_missing_block_or_an_unclosed_one_is_an_error() {
        assert_eq!(
            parse_script_metadata("no metadata here"),
            Err(MetadataError::NoBlock)
        );
        assert_eq!(
            parse_script_metadata("// ==UserScript==\n// @name X\n"),
            Err(MetadataError::UnclosedBlock)
        );
    }

    #[test]
    fn a_nameless_script_still_parses() {
        let metadata = parse_script_metadata(
            "// ==UserScript==\n// @match https://a.com/*\n// ==/UserScript==",
        )
        .unwrap();
        assert_eq!(metadata.name, "Unnamed script");
    }

    #[test]
    fn an_unknown_run_at_is_kept_as_a_note_and_falls_back_to_idle() {
        let metadata =
            parse_script_metadata("// ==UserScript==\n// @run-at when-i-want\n// ==/UserScript==")
                .unwrap();
        assert_eq!(metadata.run_at, RunAt::DocumentIdle);
        assert_eq!(
            metadata.unknown,
            vec![("run-at".to_owned(), "when-i-want".to_owned())]
        );
    }

    /// The spec's deterministic mutation loop (section 9): whatever bytes a manager is fed, the
    /// parsers neither panic nor hang.
    #[test]
    fn a_mutation_loop_never_panics() {
        // xorshift64: deterministic, no dependency.
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let seed = "// ==UserScript==\n// @name X\n// @match https://example.com/*\n// @include *docs*\n// ==/UserScript==\nvoid 0;\n/* ==UserStyle==\n@name S\n==/UserStyle== */\n@-moz-document domain(\"a.example\") { a {} }\n";
        let mut source: Vec<u8> = seed.bytes().collect();
        for _ in 0..2_000 {
            let index = (next() as usize) % source.len();
            match next() % 3 {
                0 => source[index] = next() as u8,
                1 => source.insert(index, next() as u8),
                _ => {
                    source.remove(index);
                }
            }
            if source.is_empty() {
                source.push(b'x');
            }
            let text = String::from_utf8_lossy(&source);
            let _ = parse_script_metadata(&text);
            let _ = crate::parse_style_metadata(&text);
        }
    }
}
