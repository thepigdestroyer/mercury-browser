/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane. Add types here only, never in a shared file.
//
// Behaviour per MDN "Match patterns" and Chrome's documentation; no code copied from Firefox's
// MatchPattern.cpp or from any other implementation. The shell has a second implementation of
// the same grammar in `mercury-extensions::match_pattern`; `talaria-servo` pins the two together
// with one URL corpus.

use std::fmt;

use url::Url;

use crate::mercury::ext::MAX_PATTERN_BYTES;

/// Why one match pattern was refused. The pattern is dropped; the rest of the list still works.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MatchPatternError {
    /// Longer than [`MAX_PATTERN_BYTES`](crate::mercury::ext::MAX_PATTERN_BYTES).
    TooLong { length: usize },
    /// No `://`.
    MissingScheme,
    /// A scheme other than `*`, `http`, `https`, `ws`, `wss`, `ftp` or `file`.
    UnsupportedScheme,
    /// `data:` is refused (MDN: it cannot be matched).
    DataScheme,
    /// A host is required for this scheme, or the host has a character it cannot have.
    InvalidHost,
    /// A port that is neither `*` nor a number below 65536.
    InvalidPort,
    /// No `/` after the host (the path is required, at least `/`).
    MissingPath,
}

impl fmt::Display for MatchPatternError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::TooLong { length } => write!(
                formatter,
                "the pattern is {length} bytes; at most {MAX_PATTERN_BYTES} are allowed"
            ),
            Self::MissingScheme => write!(formatter, "the pattern has no scheme://"),
            Self::UnsupportedScheme => write!(formatter, "the pattern's scheme is not supported"),
            Self::DataScheme => write!(formatter, "data: cannot be matched"),
            Self::InvalidHost => write!(formatter, "the pattern's host is invalid"),
            Self::InvalidPort => write!(formatter, "the pattern's port is invalid"),
            Self::MissingPath => write!(formatter, "the pattern has no path"),
        }
    }
}

impl std::error::Error for MatchPatternError {}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Scheme {
    /// `*`: http, https, ws and wss.
    Any,
    Exact(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Host {
    /// `*`.
    Any,
    /// `*.example.com`: the domain itself and every subdomain, on a label boundary.
    Suffix(String),
    Exact(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Port {
    /// No port in the pattern: the scheme's default port only.
    DefaultOnly,
    /// `:*`.
    Any,
    Exact(u16),
}

/// One compiled match pattern: `<scheme>://<host>[:<port>]/<path>` or `<all_urls>`.
#[derive(Clone, Debug, Eq, PartialEq)]
struct MatchPattern {
    all_urls: bool,
    scheme: Scheme,
    host: Host,
    port: Port,
    /// `/path` with `*` as the only wildcard, matched against path + query.
    path: String,
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

/// Whether `scheme` is one the wildcard scheme (`*`) covers.
fn wildcard_scheme_covers(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "ws" | "wss")
}

impl MatchPattern {
    fn all_urls() -> Self {
        Self {
            all_urls: true,
            scheme: Scheme::Any,
            host: Host::Any,
            port: Port::Any,
            path: "*".to_owned(),
        }
    }

    fn parse(pattern: &str) -> Result<Self, MatchPatternError> {
        if pattern.len() > MAX_PATTERN_BYTES {
            return Err(MatchPatternError::TooLong {
                length: pattern.len(),
            });
        }
        if pattern == "<all_urls>" {
            return Ok(Self::all_urls());
        }
        if pattern.starts_with("data:") {
            return Err(MatchPatternError::DataScheme);
        }

        let (scheme, rest) = pattern
            .split_once("://")
            .ok_or(MatchPatternError::MissingScheme)?;
        let scheme = match scheme {
            "*" => Scheme::Any,
            "http" | "https" | "ws" | "wss" | "ftp" | "file" => Scheme::Exact(scheme.to_owned()),
            "data" => return Err(MatchPatternError::DataScheme),
            _ => return Err(MatchPatternError::UnsupportedScheme),
        };
        let is_file = matches!(&scheme, Scheme::Exact(scheme) if scheme == "file");

        let (host_port, path) = rest.split_once('/').ok_or(MatchPatternError::MissingPath)?;
        let path = format!("/{path}");

        // Split the host from an optional port. IPv6 literals are bracketed in a URL.
        let (host, port) = if let Some(after_bracket) = host_port.strip_prefix('[') {
            let end = after_bracket
                .find(']')
                .ok_or(MatchPatternError::InvalidHost)?;
            let host = &after_bracket[..end];
            let after = &after_bracket[end + 1..];
            let port = match after.strip_prefix(':') {
                Some(port) => Some(port),
                None if after.is_empty() => None,
                None => return Err(MatchPatternError::InvalidHost),
            };
            (format!("[{host}]"), port)
        } else if let Some((host, port)) = host_port.rsplit_once(':') {
            (host.to_owned(), Some(port))
        } else {
            (host_port.to_owned(), None)
        };

        if is_file {
            // `file:` has no host and no port: file:///path.
            if !host.is_empty() || port.is_some() {
                return Err(MatchPatternError::InvalidHost);
            }
        }

        let host = if host == "*" {
            Host::Any
        } else if let Some(domain) = host.strip_prefix("*.") {
            if domain.is_empty() || domain.contains('*') {
                return Err(MatchPatternError::InvalidHost);
            }
            Host::Suffix(domain.to_ascii_lowercase())
        } else {
            if host.contains('*')
                || host.contains(['/', '?', '#', '@', ' '])
                || (host.is_empty() && !is_file)
            {
                return Err(MatchPatternError::InvalidHost);
            }
            Host::Exact(host.to_ascii_lowercase())
        };

        let port = match port {
            None => Port::DefaultOnly,
            Some("*") => Port::Any,
            Some(port) => Port::Exact(port.parse().map_err(|_| MatchPatternError::InvalidPort)?),
        };

        Ok(Self {
            all_urls: false,
            scheme,
            host,
            port,
            path,
        })
    }

    fn matches_scheme(&self, url: &Url) -> bool {
        if self.all_urls {
            return matches!(
                url.scheme(),
                "http" | "https" | "ws" | "wss" | "ftp" | "file"
            );
        }
        match &self.scheme {
            Scheme::Any => wildcard_scheme_covers(url.scheme()),
            Scheme::Exact(scheme) => url.scheme() == scheme,
        }
    }

    fn matches_host(&self, url: &Url) -> bool {
        let host = url.host_str().unwrap_or("");
        match &self.host {
            Host::Any => true,
            Host::Suffix(domain) => {
                host.eq_ignore_ascii_case(domain)
                    || host
                        .to_ascii_lowercase()
                        .ends_with(&format!(".{}", domain.to_ascii_lowercase()))
            }
            Host::Exact(expected) => host.eq_ignore_ascii_case(expected),
        }
    }

    fn matches_port(&self, url: &Url) -> bool {
        match self.port {
            Port::Any => true,
            Port::DefaultOnly => {
                let Some(default) = default_port(url.scheme()) else {
                    // file: and unknown schemes have no port to compare.
                    return url.port().is_none();
                };
                url.port_or_known_default() == Some(default)
            }
            Port::Exact(port) => url.port_or_known_default() == Some(port),
        }
    }

    fn matches(&self, url: &Url) -> bool {
        if !self.matches_scheme(url) || !self.matches_host(url) || !self.matches_port(url) {
            return false;
        }
        let mut target = url.path().to_owned();
        if let Some(query) = url.query() {
            target.push('?');
            target.push_str(query);
        }
        wildcard_match(&self.path, &target, true)
    }

    fn matches_origin_only(&self, url: &Url) -> bool {
        self.matches_scheme(url) && self.matches_host(url) && self.matches_port(url)
    }
}

/// Match `*` (any sequence) and `?` (one character) in `pattern` against `text`. Linear in
/// `text` with one backtrack point, the usual two-pointer algorithm.
fn wildcard_match(pattern: &str, text: &str, case_sensitive: bool) -> bool {
    let pattern: Vec<char> = if case_sensitive {
        pattern.chars().collect()
    } else {
        pattern.to_lowercase().chars().collect()
    };
    let text: Vec<char> = if case_sensitive {
        text.chars().collect()
    } else {
        text.to_lowercase().chars().collect()
    };

    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len() && t == text.len()
}

/// A set of parsed match patterns. Malformed patterns are dropped and reported by
/// [`parse`](Self::parse); the rest of the list still works.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MatchPatternSet {
    patterns: Vec<MatchPattern>,
}

impl MatchPatternSet {
    /// Parse every pattern; returns the set and, for each refused pattern, its index and why.
    pub fn parse<S: AsRef<str>>(patterns: &[S]) -> (Self, Vec<(usize, MatchPatternError)>) {
        let mut parsed = Vec::new();
        let mut errors = Vec::new();
        for (index, pattern) in patterns.iter().enumerate() {
            match MatchPattern::parse(pattern.as_ref()) {
                Ok(pattern) => parsed.push(pattern),
                Err(error) => errors.push((index, error)),
            }
        }
        (Self { patterns: parsed }, errors)
    }

    /// Whether any pattern matches `url` (path and query included).
    pub fn matches(&self, url: &Url) -> bool {
        self.patterns.iter().any(|pattern| pattern.matches(url))
    }

    /// Whether any pattern matches the scheme, host and port of `url` (the path is ignored):
    /// the `match_origin_as_fallback` rule.
    pub fn matches_origin_only(&self, url: &Url) -> bool {
        self.patterns
            .iter()
            .any(|pattern| pattern.matches_origin_only(url))
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    pub fn len(&self) -> usize {
        self.patterns.len()
    }
}

/// A set of Greasemonkey-style globs (`*` and `?`) matched against a whole string,
/// case-insensitively (spec D9).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GlobSet {
    globs: Vec<String>,
}

impl GlobSet {
    pub fn parse<S: AsRef<str>>(globs: &[S]) -> Self {
        Self {
            globs: globs
                .iter()
                .map(|glob| glob.as_ref().to_lowercase())
                .collect(),
        }
    }

    pub fn matches(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        self.globs
            .iter()
            .any(|glob| wildcard_match(glob, &text, false))
    }

    pub fn is_empty(&self) -> bool {
        self.globs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("the test URL parses")
    }

    fn matches(pattern: &str, text: &str) -> bool {
        let (set, errors) = MatchPatternSet::parse(&[pattern]);
        assert!(errors.is_empty(), "{pattern} was refused: {errors:?}");
        set.matches(&url(text))
    }

    #[test]
    fn a_wildcard_scheme_covers_http_https_ws_wss_but_not_ftp_or_file() {
        for text in [
            "http://example.com/",
            "https://example.com/",
            "ws://example.com/",
            "wss://example.com/",
        ] {
            assert!(matches("*://example.com/*", text), "{text}");
        }
        for text in ["ftp://example.com/", "file:///tmp/x"] {
            assert!(!matches("*://example.com/*", text), "{text}");
        }
    }

    #[test]
    fn an_exact_scheme_is_required() {
        assert!(matches("https://example.com/*", "https://example.com/a"));
        assert!(!matches("https://example.com/*", "http://example.com/a"));
    }

    #[test]
    fn a_subdomain_pattern_is_on_a_label_boundary() {
        assert!(matches("https://*.example.com/*", "https://example.com/"));
        assert!(matches("https://*.example.com/*", "https://a.example.com/"));
        assert!(matches(
            "https://*.example.com/*",
            "https://a.b.example.com/"
        ));
        assert!(!matches(
            "https://*.example.com/*",
            "https://badexample.com/"
        ));
        assert!(!matches("https://*.example.com/*", "https://example.org/"));
    }

    #[test]
    fn the_host_is_case_insensitive_and_the_path_is_not() {
        assert!(matches("https://EXAMPLE.com/A", "https://example.COM/A"));
        assert!(!matches("https://example.com/A", "https://example.com/a"));
    }

    #[test]
    fn no_port_means_the_default_port_only() {
        assert!(matches("https://example.com/*", "https://example.com/"));
        assert!(matches("https://example.com/*", "https://example.com:443/"));
        assert!(!matches(
            "https://example.com/*",
            "https://example.com:8443/"
        ));
        assert!(matches(
            "https://example.com:8443/*",
            "https://example.com:8443/"
        ));
        assert!(matches(
            "https://example.com:*/*",
            "https://example.com:8443/"
        ));
        assert!(matches("http://example.com/*", "http://example.com:80/"));
    }

    #[test]
    fn the_path_wildcard_covers_path_and_query_but_not_the_fragment() {
        assert!(matches(
            "https://example.com/a/*",
            "https://example.com/a/b?c=d"
        ));
        assert!(!matches(
            "https://example.com/a/*",
            "https://example.com/b/a"
        ));
        assert!(matches("https://example.com/", "https://example.com/"));
        assert!(!matches("https://example.com/", "https://example.com/x"));
        // The fragment is not part of what is matched.
        assert!(matches(
            "https://example.com/page",
            "https://example.com/page#fragment"
        ));
    }

    #[test]
    fn all_urls_covers_http_https_ws_wss_ftp_and_file() {
        for text in [
            "http://example.com/",
            "https://example.com/",
            "ws://example.com/",
            "wss://example.com/",
            "ftp://example.com/x",
            "file:///tmp/x.html",
        ] {
            assert!(matches("<all_urls>", text), "{text}");
        }
    }

    #[test]
    fn file_patterns_have_no_host() {
        assert!(matches("file:///tmp/*", "file:///tmp/a.html"));
        let (set, errors) = MatchPatternSet::parse(&["file://host/tmp/*"]);
        assert!(set.is_empty());
        assert_eq!(errors, vec![(0, MatchPatternError::InvalidHost)]);
    }

    #[test]
    fn an_ipv4_literal_is_an_exact_host() {
        assert!(matches("http://127.0.0.1/*", "http://127.0.0.1:80/x"));
        assert!(!matches("http://127.0.0.1/*", "http://127.0.0.2/"));
    }

    #[test]
    fn an_ipv6_literal_is_bracketed() {
        assert!(matches("http://[::1]/*", "http://[::1]/x"));
    }

    #[test]
    fn a_malformed_pattern_is_dropped_with_its_index_and_the_rest_works() {
        let (set, errors) = MatchPatternSet::parse(&[
            "https://example.com/*",
            "not a pattern",
            "data:text/html,x",
            "https://example.com", // no path
            "https://example.com:notaport/",
            "https://[::1/*",
        ]);
        assert_eq!(set.len(), 1);
        assert!(set.matches(&url("https://example.com/x")));
        assert_eq!(
            errors,
            vec![
                (1, MatchPatternError::MissingScheme),
                (2, MatchPatternError::DataScheme),
                (3, MatchPatternError::MissingPath),
                (4, MatchPatternError::InvalidPort),
                (5, MatchPatternError::InvalidHost),
            ]
        );
    }

    #[test]
    fn an_overlong_pattern_is_refused() {
        let long = format!("https://example.com/{}", "a".repeat(MAX_PATTERN_BYTES));
        let (set, errors) = MatchPatternSet::parse(&[long]);
        assert!(set.is_empty());
        assert!(matches!(
            errors.as_slice(),
            [(0, MatchPatternError::TooLong { .. })]
        ));
    }

    #[test]
    fn an_empty_set_matches_nothing() {
        let (set, _) = MatchPatternSet::parse::<&str>(&[]);
        assert!(set.is_empty());
        assert!(!set.matches(&url("https://example.com/")));
        assert!(!set.matches_origin_only(&url("https://example.com/")));
    }

    #[test]
    fn origin_only_ignores_the_path_but_not_the_scheme_host_or_port() {
        let (set, _) = MatchPatternSet::parse(&["https://example.com/some/path"]);
        assert!(set.matches_origin_only(&url("https://example.com/other")));
        assert!(!set.matches_origin_only(&url("http://example.com/other")));
        assert!(!set.matches_origin_only(&url("https://other.com/other")));
        assert!(!set.matches_origin_only(&url("https://example.com:8443/")));
    }

    #[test]
    fn globs_are_case_insensitive_and_span_the_whole_string() {
        let globs = GlobSet::parse(&["*://*.EXAMPLE.com/*", "file:///tmp/?.js"]);
        assert!(globs.matches("https://a.example.COM/x"));
        assert!(globs.matches("file:///tmp/a.js"));
        assert!(!globs.matches("file:///tmp/ab.js"));
        assert!(!globs.matches("https://example.org/"));
        assert!(GlobSet::parse::<&str>(&[]).is_empty());
        assert!(!GlobSet::parse::<&str>(&[]).matches("anything"));
    }
}
