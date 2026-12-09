// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What to do with a download by its type: open it, save it, or ask first.
//!
//! A pure rule over the user's table (the browser's Downloads settings): the browser maps its
//! own settings type to [`FileActionRule`] and carries the answer out. PDFs are not decided
//! here: the PDF setting (`web.pdf`) owns them, so a table row can never make a PDF open or
//! ask.

/// What the browser does with a finished download.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileAction {
    /// Ask on the page's bar before fetching (the user did not necessarily start it).
    Ask,
    /// Save it, as today.
    #[default]
    Save,
    /// Open it with its application when it has finished (never for a type that can run code).
    Open,
}

/// One row of the user's table: a MIME type (`type/subtype`, or `type/*` for a whole group)
/// and what to do with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileActionRule {
    pub mime: String,
    pub action: FileAction,
}

/// The action for a download whose server said `mime_type`, given the user's `rules`.
///
/// The type is compared without its parameters, case or surrounding space. An exact
/// `type/subtype` row wins over a `type/*` row, which wins over [`FileAction::Save`]. Rows
/// with a malformed type are ignored, and so is the table for PDFs.
#[must_use]
pub fn action_for(mime_type: Option<&str>, rules: &[FileActionRule]) -> FileAction {
    let Some(mime_type) = mime_type else {
        return FileAction::Save;
    };
    let wanted = essence(mime_type);
    if wanted.is_empty() || wanted == "application/pdf" {
        return FileAction::Save;
    }
    let matches = |rule: &FileActionRule| {
        let rule_mime = essence(&rule.mime);
        !rule_mime.is_empty() && rule_mime.contains('/') && rule_mime == wanted
    };
    if let Some(rule) = rules.iter().find(|rule| matches(rule)) {
        return rule.action;
    }
    let group = match wanted.split_once('/') {
        Some((group, _)) => format!("{group}/*"),
        None => return FileAction::Save,
    };
    rules
        .iter()
        .find(|rule| essence(&rule.mime) == group)
        .map_or(FileAction::Save, |rule| rule.action)
}

/// `type/subtype`, lower case, without parameters or surrounding space.
fn essence(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}
