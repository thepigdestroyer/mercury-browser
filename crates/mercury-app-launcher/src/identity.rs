// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Stable identities: a web app's id from its manifest, a bundle identifier from an id, and a
//! Dock app's file name from a display name.
//!
//! The id must not change when the manifest is edited (a new icon, a new name), so it is
//! derived from the site's origin and the manifest's own `id` (or the start URL when it has
//! none), never from the display name.

use sha2::{Digest, Sha256};

use crate::manifest::WebAppManifest;

/// The reverse-DNS prefix of every generated bundle identifier.
pub const BUNDLE_IDENTIFIER_PREFIX: &str = "io.github.thepigdestroyer.mercury-browser";
/// The longest Dock app file name (before `.app`), in characters.
pub const MAX_BUNDLE_NAME_CHARS: usize = 64;

/// A web app's stable id: 32 lower-case hex characters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WebAppId(String);

/// What a generated bundle launches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BundleKind {
    /// A registry profile.
    Profile,
    /// An installed web app.
    WebApp,
}

impl WebAppId {
    /// The id as stored.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Parses 32 lower-case hex characters.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.len() == 32
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        hex.then(|| Self(text.to_owned()))
    }
}

impl std::fmt::Display for WebAppId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The web app's stable id: the first 128 bits of SHA-256 over the start URL's origin and the
/// manifest id resolved against the start URL (the start URL itself when there is no id).
///
/// This is the W3C identity: it does not change when the manifest moves to another host, and
/// `/docs` and `https://site/docs` are the same id.
pub fn web_app_id(manifest: &WebAppManifest) -> WebAppId {
    let origin = manifest.start_url.origin().ascii_serialization();
    let raw = manifest
        .id
        .as_deref()
        .unwrap_or(manifest.start_url.as_str());
    // An id on another origin is ignored, per the manifest spec.
    let resolved = manifest
        .start_url
        .join(raw)
        .ok()
        .filter(|id| id.origin() == manifest.start_url.origin())
        .unwrap_or_else(|| manifest.start_url.clone());
    let mut digest = Sha256::new();
    digest.update(origin.as_bytes());
    digest.update(b"\n");
    digest.update(resolved.as_str().as_bytes());
    let bytes = digest.finalize();
    let mut hex = String::with_capacity(32);
    for byte in &bytes[..16] {
        use std::fmt::Write;

        // Writing into a String cannot fail.
        let _ = write!(hex, "{byte:02x}");
    }
    WebAppId(hex)
}

/// The bundle identifier of a generated app: the prefix, the kind, and the id.
pub fn bundle_identifier(kind: BundleKind, id: &str) -> String {
    let kind = match kind {
        BundleKind::Profile => "profile",
        BundleKind::WebApp => "webapp",
    };
    format!("{BUNDLE_IDENTIFIER_PREFIX}.{kind}.{id}")
}

/// The Dock app's file name without `.app`: `Mercury <Name>`, sanitized for the file system,
/// capped at [`MAX_BUNDLE_NAME_CHARS`], and made unique against `existing` with ` (2)`, ` (3)`…
pub fn bundle_file_name(display_name: &str, existing: &[String]) -> String {
    let base = format!("Mercury {}", sanitize(display_name));
    for number in 1..=999 {
        let suffix = if number == 1 {
            String::new()
        } else {
            format!(" ({number})")
        };
        let candidate = cap_with_suffix(&base, &suffix);
        if !existing.iter().any(|name| name == &candidate) {
            return candidate;
        }
    }
    cap_with_suffix(&base, &format!(" ({})", std::process::id()))
}

/// Replaces what a macOS file name cannot hold (or should not show) with `-`, collapses
/// whitespace, and trims dots and spaces at both ends.
fn sanitize(display_name: &str) -> String {
    let mut text = String::with_capacity(display_name.len());
    for character in display_name.chars() {
        let replacement = match character {
            '/' | ':' | '\\' | '\0' => '-',
            character if character.is_control() => '-',
            character => character,
        };
        text.push(replacement);
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_matches([' ', '.']);
    if text.is_empty() {
        "App".to_owned()
    } else {
        text.to_owned()
    }
}

/// Appends `suffix` to `base`, capped at [`MAX_BUNDLE_NAME_CHARS`] characters *including the
/// suffix*, so two different suffixes can never be truncated into the same name.
fn cap_with_suffix(base: &str, suffix: &str) -> String {
    let budget = MAX_BUNDLE_NAME_CHARS.saturating_sub(suffix.chars().count());
    let mut capped = base.chars().take(budget).collect::<String>();
    let trimmed = capped.trim_end().len();
    capped.truncate(trimmed);
    capped.push_str(suffix);
    capped
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::*;

    fn manifest(json: &str) -> WebAppManifest {
        WebAppManifest::parse(
            json.as_bytes(),
            &Url::parse("https://docs.example.com/manifest.json").expect("a URL"),
            &Url::parse("https://docs.example.com/page").expect("a URL"),
        )
        .expect("a manifest")
    }

    #[test]
    fn the_id_does_not_depend_on_the_names_or_the_icons() {
        let first = manifest(r#"{"name":"Docs","start_url":"/app","icons":[{"src":"/a.png"}]}"#);
        let second = manifest(
            r#"{"name":"Documentation","short_name":"Doc","start_url":"/app","icons":[{"src":"/b.png","sizes":"512x512"}]}"#,
        );
        assert_eq!(web_app_id(&first), web_app_id(&second));
    }

    #[test]
    fn another_site_or_another_manifest_id_is_another_app() {
        let base = manifest(r#"{"start_url":"/app"}"#);
        let other_id = manifest(r#"{"start_url":"/app","id":"/other"}"#);
        let other_site = WebAppManifest::parse(
            br#"{"start_url":"/app"}"#,
            &Url::parse("https://other.example.com/manifest.json").expect("a URL"),
            &Url::parse("https://other.example.com/").expect("a URL"),
        )
        .expect("a manifest");
        assert_ne!(web_app_id(&base), web_app_id(&other_id));
        assert_ne!(web_app_id(&base), web_app_id(&other_site));
        assert!(WebAppId::parse(web_app_id(&base).as_str()).is_some());
    }

    #[test]
    fn the_id_is_the_w3c_one_however_it_is_written_or_hosted() {
        let relative = manifest(r#"{"start_url":"/docs","id":"/docs"}"#);
        let absolute = manifest(r#"{"start_url":"/docs","id":"https://docs.example.com/docs"}"#);
        assert_eq!(web_app_id(&relative), web_app_id(&absolute));

        // The manifest may be served from another origin; the id follows start_url.
        let cdn = WebAppManifest::parse(
            br#"{"start_url":"https://docs.example.com/docs","id":"/docs"}"#,
            &Url::parse("https://cdn.example.net/manifest.json").expect("a URL"),
            &Url::parse("https://docs.example.com/page").expect("a URL"),
        )
        .expect("a manifest");
        assert_eq!(web_app_id(&relative), web_app_id(&cdn));

        // An id on another origin is ignored: the start URL is the identity.
        let foreign = manifest(r#"{"start_url":"/docs","id":"https://elsewhere.test/x"}"#);
        let no_id = manifest(r#"{"start_url":"/docs"}"#);
        assert_eq!(web_app_id(&foreign), web_app_id(&no_id));
    }

    #[test]
    fn bundle_identifiers_name_the_kind_and_the_id() {
        assert_eq!(
            bundle_identifier(BundleKind::Profile, "default"),
            "io.github.thepigdestroyer.mercury-browser.profile.default"
        );
        assert_eq!(
            bundle_identifier(BundleKind::WebApp, "0123456789abcdef0123456789abcdef"),
            "io.github.thepigdestroyer.mercury-browser.webapp.0123456789abcdef0123456789abcdef"
        );
    }

    #[test]
    fn bundle_names_are_sanitized() {
        assert_eq!(bundle_file_name("Work", &[]), "Mercury Work");
        assert_eq!(bundle_file_name("a/b:c\\d", &[]), "Mercury a-b-c-d");
        assert_eq!(bundle_file_name("  ..  ", &[]), "Mercury App");
        assert_eq!(bundle_file_name("two\nlines", &[]), "Mercury two-lines");
    }

    #[test]
    fn bundle_names_are_uniquified_and_capped() {
        let existing = vec!["Mercury Work".to_owned(), "Mercury Work (2)".to_owned()];
        assert_eq!(bundle_file_name("Work", &existing), "Mercury Work (3)");

        let long = "x".repeat(200);
        let name = bundle_file_name(&long, &[]);
        assert_eq!(name.chars().count(), MAX_BUNDLE_NAME_CHARS);
        assert!(name.starts_with("Mercury "));
    }

    #[test]
    fn a_name_at_the_cap_still_gets_a_unique_suffix() {
        let long = "x".repeat(200);
        let first = bundle_file_name(&long, &[]);
        assert_eq!(first.chars().count(), MAX_BUNDLE_NAME_CHARS);

        // The old uniquifier appended the suffix and then truncated it away, so the "next"
        // name was the first one again - a second Dock app collided with the first.
        let second = bundle_file_name(&long, std::slice::from_ref(&first));
        assert_ne!(second, first);
        assert_eq!(second.chars().count(), MAX_BUNDLE_NAME_CHARS);
        assert!(second.ends_with(" (2)"), "{second}");

        let third = bundle_file_name(&long, &[first.clone(), second.clone()]);
        assert_ne!(third, first);
        assert_ne!(third, second);
        assert!(third.ends_with(" (3)"), "{third}");
    }
}
