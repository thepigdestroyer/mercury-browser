// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! What the shell hands to the engine for one installed entry, as plain data.
//!
//! The engine types are `servo_embedder_traits::InjectionOptions` and friends; `talaria-servo`
//! turns an [`InjectionSpec`] into them, so this crate stays Servo-free.

use url::Url;

use crate::library::UserScriptEntry;
use crate::metadata::{InjectInto, RunAt};

/// What a URL or a content type says a usercontent file is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserContentKind {
    Script,
    Style,
}

/// The world a script runs in, as this crate decides it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum World {
    Page,
    Isolated,
}

/// The origin a style sheet is applied with (the engine's `CssOrigin`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CssOrigin {
    Author,
    User,
}

/// One registration, ready for the engine adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InjectionSpec {
    pub source: String,
    pub extension_id: Option<String>,
    pub matches: Vec<String>,
    pub exclude_matches: Vec<String>,
    pub include_globs: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub run_at: RunAt,
    pub all_frames: bool,
    pub match_about_blank: bool,
    pub match_origin_as_fallback: bool,
    pub world: World,
    pub css_origin: CssOrigin,
    pub allow_file_access: bool,
}

/// Whether a download or a link is a user script or style: the path ends in `.user.js` or
/// `.user.css`, and the content type (when known) is `text/*` (spec section 3.5).
pub fn looks_like_userscript(url: &Url, content_type: Option<&str>) -> Option<UserContentKind> {
    if let Some(content_type) = content_type {
        if !content_type.starts_with("text/") {
            return None;
        }
    }
    let path = url.path();
    if path.ends_with(".user.js") {
        Some(UserContentKind::Script)
    } else if path.ends_with(".user.css") {
        Some(UserContentKind::Style)
    } else {
        None
    }
}

/// Turn one installed entry into a registration.
///
/// The choices the metadata leaves open (recorded in the lane's report):
/// * `@include` alone selects by glob: one `<all_urls>` pattern plus the globs, as
///   Greasemonkey does;
/// * `@inject-into auto` maps to [`World::Isolated`]: an unasked-for script must not run in the
///   page world (spec D6);
/// * `match_about_blank` is on: Greasemonkey has always run in `about:blank` frames whose
///   creator matches;
/// * `allow_file_access` is off; the shell sets it from the user's toggle.
pub fn to_injection(entry: &UserScriptEntry) -> InjectionSpec {
    let metadata = &entry.metadata;
    let (matches, include_globs) = if metadata.matches.is_empty() && !metadata.includes.is_empty() {
        (vec!["<all_urls>".to_owned()], metadata.includes.clone())
    } else {
        (metadata.matches.clone(), metadata.includes.clone())
    };
    InjectionSpec {
        source: entry.source.clone(),
        extension_id: None,
        matches,
        exclude_matches: metadata.exclude_matches.clone(),
        include_globs,
        exclude_globs: metadata.excludes.clone(),
        run_at: metadata.run_at,
        all_frames: !metadata.no_frames,
        match_about_blank: true,
        match_origin_as_fallback: false,
        world: match metadata.inject_into {
            InjectInto::Page => World::Page,
            InjectInto::ContentScript | InjectInto::Auto => World::Isolated,
        },
        css_origin: CssOrigin::User,
        allow_file_access: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::parse_script_metadata;

    fn entry(block: &str) -> UserScriptEntry {
        let source = format!("// ==UserScript==\n{block}// ==/UserScript==\n");
        let metadata = parse_script_metadata(&source).expect("the metadata parses");
        UserScriptEntry {
            id: crate::EntryId(1),
            enabled: true,
            source,
            metadata,
            site_off: Default::default(),
            installed_from: None,
        }
    }

    fn url(text: &str) -> Url {
        Url::parse(text).expect("the URL parses")
    }

    #[test]
    fn a_user_script_or_style_is_recognised_by_its_suffix() {
        assert_eq!(
            looks_like_userscript(&url("https://example.com/a.user.js"), None),
            Some(UserContentKind::Script)
        );
        assert_eq!(
            looks_like_userscript(&url("https://example.com/a.user.css"), Some("text/css")),
            Some(UserContentKind::Style)
        );
        assert_eq!(
            looks_like_userscript(&url("https://example.com/a.js"), None),
            None
        );
        // The content type, when known, must be text/*.
        assert_eq!(
            looks_like_userscript(
                &url("https://example.com/a.user.js"),
                Some("application/octet-stream")
            ),
            None
        );
    }

    #[test]
    fn match_patterns_and_globs_come_from_the_metadata() {
        let spec = to_injection(&entry(
            "// @name X\n// @match https://example.com/*\n// @include *docs*\n// @exclude https://example.com/private/*\n// @exclude-match https://other.example/*\n",
        ));
        assert_eq!(spec.matches, vec!["https://example.com/*"]);
        assert_eq!(spec.include_globs, vec!["*docs*"]);
        assert_eq!(spec.exclude_globs, vec!["https://example.com/private/*"]);
        assert_eq!(spec.exclude_matches, vec!["https://other.example/*"]);
    }

    #[test]
    fn include_alone_selects_by_glob_through_all_urls() {
        let spec = to_injection(&entry("// @name X\n// @include *docs.example.com*\n"));
        assert_eq!(spec.matches, vec!["<all_urls>"]);
        assert_eq!(spec.include_globs, vec!["*docs.example.com*"]);
    }

    #[test]
    fn noframes_turns_all_frames_off() {
        let spec = to_injection(&entry("// @name X\n// @noframes\n"));
        assert!(!spec.all_frames);
        assert!(to_injection(&entry("// @name X\n")).all_frames);
    }

    #[test]
    fn inject_into_maps_page_to_the_page_world_and_auto_to_isolated() {
        assert_eq!(
            to_injection(&entry("// @name X\n// @inject-into page\n")).world,
            World::Page
        );
        assert_eq!(
            to_injection(&entry("// @name X\n// @inject-into content\n")).world,
            World::Isolated
        );
        assert_eq!(to_injection(&entry("// @name X\n")).world, World::Isolated);
    }

    #[test]
    fn run_at_is_carried_over() {
        let spec = to_injection(&entry("// @name X\n// @run-at document-start\n"));
        assert_eq!(spec.run_at, RunAt::DocumentStart);
    }
}
