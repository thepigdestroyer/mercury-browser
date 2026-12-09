// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! What may be indexed, and what one indexed page looks like.

use unicode_segmentation::UnicodeSegmentation;

use crate::index::ProfileKey;

/// The longest URL indexed, in characters. A page address is short; a data-carrying URL that
/// happens to start with `http` is not something Spotlight should hold.
pub const MAX_URL_CHARS: usize = 2_048;

/// The longest title kept, in characters.
pub const MAX_TITLE_CHARS: usize = 200;

/// The longest description kept, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 300;

/// Which part of the profile an item comes from. Its [`identifier`](Domain::identifier) is the
/// first part of the item's CoreSpotlight domain identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Domain {
    /// A bookmarked page.
    Bookmarks,
    /// A page from the browsing history.
    History,
}

impl Domain {
    /// The domain's name, as stored in the index's domain identifiers.
    pub const fn identifier(self) -> &'static str {
        match self {
            Self::Bookmarks => "bookmarks",
            Self::History => "history",
        }
    }
}

/// One page as the store knows it: what the caller passes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page<'a> {
    /// The page's URL, as the store stores it.
    pub url: &'a str,
    /// Its title, if one is known.
    pub title: Option<&'a str>,
}

impl<'a> Page<'a> {
    /// A page with no title.
    pub const fn new(url: &'a str) -> Self {
        Self { url, title: None }
    }

    /// The same page with `title`.
    pub const fn with_title(url: &'a str, title: &'a str) -> Self {
        Self {
            url,
            title: Some(title),
        }
    }
}

/// One page in the Spotlight index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Where it came from.
    pub domain: Domain,
    /// Its stable CoreSpotlight `uniqueIdentifier`: the profile key and [`stable_id`] of the URL.
    pub identifier: String,
    /// What Spotlight shows as its title: never empty.
    pub title: String,
    /// The page's address (no user info: such pages are not indexed).
    pub url: String,
    /// The line under the title (the address, capped).
    pub description: String,
}

impl Item {
    /// The item for `page` in `profile`, or `None` if it may not be indexed. The URL is trimmed
    /// first.
    pub(crate) fn new(domain: Domain, profile: &ProfileKey, page: &Page<'_>) -> Option<Self> {
        let url = page.url.trim();
        if !is_indexable(url) {
            return None;
        }
        Some(Self {
            domain,
            identifier: format!("{}.{}", profile.as_str(), stable_id(url)),
            title: item_title(page.title, url),
            description: cut(url, MAX_DESCRIPTION_CHARS),
            url: url.to_owned(),
        })
    }
}

/// Whether a page may be indexed: an `http` or `https` URL with a host and no user info, at most
/// [`MAX_URL_CHARS`] characters, with no control characters.
///
/// Only web pages are ever indexed; `mercury:`, `about:`, `file:`, `data:`, `blob:` and
/// `javascript:` pages never are, and neither is a URL carrying a credential
/// (`https://user:pw@host/`), because the index is readable outside Mercury.
pub fn is_indexable(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || url.chars().count() > MAX_URL_CHARS {
        return false;
    }
    if url.chars().any(char::is_control) {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    has_a_host(authority)
}

/// Whether `authority` (`host`, `host:port`, `[ipv6]` or `[ipv6]:port`) names a host: not empty,
/// no user info, no whitespace, a non-empty host whose labels are non-empty, balanced brackets
/// and a numeric port.
///
/// `mercury-store` already validated the URL; this is the last check before a page enters an
/// index that is readable outside Mercury, so it refuses the shapes a bare non-empty check lets
/// through (`https://:8080/`, `https:// a.test/`, `https://[::1`).
fn has_a_host(authority: &str) -> bool {
    // `user:password@host` would put the credential in the index.
    if authority.is_empty()
        || authority.contains('@')
        || authority
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return false;
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((inside, after)) = bracketed.split_once(']') else {
            return false;
        };
        return !inside.is_empty()
            && (after.is_empty() || after.strip_prefix(':').is_some_and(is_a_port));
    }
    if authority.contains('[') || authority.contains(']') {
        return false;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if host.is_empty() || host.contains(':') {
        return false;
    }
    if port.is_some_and(|port| !is_a_port(port)) {
        return false;
    }
    host.split('.').all(|label| !label.is_empty())
}

/// Whether `port` is a non-empty run of ASCII digits.
fn is_a_port(port: &str) -> bool {
    !port.is_empty() && port.chars().all(|character| character.is_ascii_digit())
}

/// The title an item shows: `title` cleaned (control characters become spaces, whitespace
/// collapsed, capped at [`MAX_TITLE_CHARS`] with an ellipsis), or the page's host when it is
/// empty.
pub fn item_title(title: Option<&str>, url: &str) -> String {
    let cleaned = one_line(title.unwrap_or_default());
    if cleaned.is_empty() {
        host_of(url).to_owned()
    } else {
        cut(&cleaned, MAX_TITLE_CHARS)
    }
}

/// A stable 64-bit FNV-1a hash of `text`, as 16 lowercase hexadecimal digits.
///
/// An item's identifier is the profile key, a dot, and `stable_id(url)`: it does not change when
/// the title or the domain does, so an update replaces the item instead of adding a duplicate,
/// and the profile prefix keeps two profiles' items apart. It is not a secret (the URL is in the
/// item anyway) and not reversible.
pub fn stable_id(text: &str) -> String {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    format!("{hash:016x}")
}

/// `text` with control characters turned into spaces and every whitespace run collapsed to one
/// space, trimmed.
fn one_line(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` cut to at most `max` grapheme clusters, ending in an ellipsis when it was longer.
///
/// Clusters, not scalar values: a combining mark stays with its base, and a ZWJ emoji or a flag
/// stays whole, so the ellipsis never lands inside a character the reader sees as one.
fn cut(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let clusters: Vec<&str> = text.graphemes(true).collect();
    if clusters.len() <= max {
        return text.to_owned();
    }
    let mut head: String = clusters[..max - 1].concat();
    head.push('…');
    head
}

/// The authority of an http(s) URL (`host` or `host:port`), for a title fallback.
fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_fnv_1a_64() {
        // The published FNV-1a 64 test vectors.
        assert_eq!(stable_id(""), "cbf29ce484222325");
        assert_eq!(stable_id("a"), "af63dc4c8601ec8c");
        assert_eq!(stable_id("hello"), "a430d84680aabd0b");
    }

    #[test]
    fn a_cut_keeps_the_limit_including_the_ellipsis() {
        assert_eq!(cut("abc", 5), "abc");
        // Exactly the limit: nothing is lost.
        assert_eq!(cut("abcde", 5), "abcde");
        assert_eq!(cut("abcdef", 5), "abcd…");
        assert_eq!(cut("abcdef", 5).chars().count(), 5);
        assert_eq!(cut("", 5), "");
        assert_eq!(cut("ééé", 3), "ééé");
        assert_eq!(cut("éééé", 3), "éé…");
    }

    #[test]
    fn a_cut_never_splits_a_grapheme_cluster() {
        // `e` + combining acute is one cluster: a scalar cut would leave the mark dangling.
        let combining = "e\u{301}";
        let three = combining.repeat(3);
        assert_eq!(cut(&three, 2), format!("{combining}…"));
        assert_eq!(cut(&three, 3), three);
        // A ZWJ family emoji is one cluster.
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}";
        let families = family.repeat(3);
        assert_eq!(cut(&families, 2), format!("{family}…"));
        // A flag is one cluster (two regional indicators).
        let germany = "\u{1f1e9}\u{1f1ea}";
        let france = "\u{1f1eb}\u{1f1f7}";
        let flags = format!("{germany}{france}{germany}");
        assert_eq!(cut(&flags, 2), format!("{germany}…"));
    }

    #[test]
    fn a_host_is_taken_from_the_authority() {
        assert_eq!(host_of("https://a.test/x?y#z"), "a.test");
        assert_eq!(host_of("http://a.test:8080/"), "a.test:8080");
        assert_eq!(host_of("https://a.test"), "a.test");
    }
}
