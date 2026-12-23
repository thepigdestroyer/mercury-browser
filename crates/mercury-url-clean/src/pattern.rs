// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Chromium-style match patterns, as Brave's rule files use them: `scheme://host/path?query` with
//! `*` wildcards. Scheme `*` is `http` or `https`; host `*.example.com` is `example.com` and every
//! subdomain; the part after the host is matched against the path, then `?` and the query (when
//! there is one), with `*` for any run of characters.

use regex::Regex;
use url::Url;

use crate::data::DataError;

#[derive(Debug, Clone)]
enum SchemeMatch {
    WebAny,
    Exact(String),
}

#[derive(Debug, Clone)]
enum HostMatch {
    Any,
    /// `*.example.com`: the host itself and every subdomain.
    Subdomains(String),
    Exact(String),
}

/// One parsed pattern.
#[derive(Debug, Clone)]
pub struct Pattern {
    scheme: SchemeMatch,
    host: HostMatch,
    /// `None` matches any path and query.
    rest: Option<Regex>,
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Pattern, DataError> {
        let bad = || DataError::Pattern(text.to_owned());
        let (scheme, after) = text.split_once("://").ok_or_else(bad)?;
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "*" => SchemeMatch::WebAny,
            "http" | "https" | "ws" | "wss" | "ftp" => {
                SchemeMatch::Exact(scheme.to_ascii_lowercase())
            }
            _ => return Err(bad()),
        };
        let (host, rest) = match after.find('/') {
            Some(slash) => (&after[..slash], &after[slash..]),
            None => (after, ""),
        };
        let host = host.to_ascii_lowercase();
        let host = if host == "*" {
            HostMatch::Any
        } else if let Some(suffix) = host.strip_prefix("*.") {
            if suffix.is_empty() || suffix.contains('*') {
                return Err(bad());
            }
            HostMatch::Subdomains(normalised_host(suffix))
        } else if host.is_empty() || host.contains('*') {
            return Err(bad());
        } else {
            HostMatch::Exact(normalised_host(&host))
        };
        let rest = if rest.is_empty() || rest == "/*" {
            None
        } else {
            let mut expression = String::from("(?s)^");
            for (index, piece) in rest.split('*').enumerate() {
                if index > 0 {
                    expression.push_str(".*");
                }
                expression.push_str(&regex::escape(piece));
            }
            expression.push('$');
            Some(Regex::new(&expression).map_err(|_| bad())?)
        };
        Ok(Pattern { scheme, host, rest })
    }

    pub fn matches(&self, url: &Url) -> bool {
        match &self.scheme {
            SchemeMatch::WebAny => {
                if !matches!(url.scheme(), "http" | "https") {
                    return false;
                }
            }
            SchemeMatch::Exact(scheme) => {
                if url.scheme() != scheme {
                    return false;
                }
            }
        }
        let Some(host) = url.host_str() else {
            return false;
        };
        let host_matches = match &self.host {
            HostMatch::Any => true,
            HostMatch::Exact(expected) => host == expected,
            HostMatch::Subdomains(suffix) => {
                host == suffix
                    || host
                        .strip_suffix(suffix.as_str())
                        .is_some_and(|front| front.ends_with('.'))
            }
        };
        if !host_matches {
            return false;
        }
        match &self.rest {
            None => true,
            Some(expression) => {
                let mut subject = String::from(url.path());
                if let Some(query) = url.query() {
                    subject.push('?');
                    subject.push_str(query);
                }
                expression.is_match(&subject)
            }
        }
    }
}

/// A pattern host as a URL carries it: an international name is punycoded (`bücher.example`
/// is `xn--bcher-kva.example` in a URL), so a unicode pattern still matches. A host that does
/// not parse is kept as written and simply never matches.
fn normalised_host(host: &str) -> String {
    match url::Host::parse(host) {
        Ok(url::Host::Domain(domain)) => domain,
        Ok(other) => other.to_string(),
        Err(_) => host.to_owned(),
    }
}

/// A rule's reach: it applies when some `include` pattern matches (every URL when there is none)
/// and no `exclude` pattern does.
#[derive(Debug, Clone, Default)]
pub struct Scope {
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
}

impl Scope {
    pub fn parse(include: &[String], exclude: &[String]) -> Result<Scope, DataError> {
        Ok(Scope {
            include: include
                .iter()
                .map(|text| Pattern::parse(text))
                .collect::<Result<_, _>>()?,
            exclude: exclude
                .iter()
                .map(|text| Pattern::parse(text))
                .collect::<Result<_, _>>()?,
        })
    }

    pub fn applies_to(&self, url: &Url) -> bool {
        (self.include.is_empty() || self.include.iter().any(|pattern| pattern.matches(url)))
            && !self.exclude.iter().any(|pattern| pattern.matches(url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("the test URL is valid")
    }

    fn pattern(text: &str) -> Pattern {
        Pattern::parse(text).expect("the test pattern is valid")
    }

    #[test]
    fn a_subdomain_pattern_matches_the_domain_and_its_subdomains_only() {
        let pattern = pattern("*://*.example.com/*");
        assert!(pattern.matches(&url("https://example.com/a")));
        assert!(pattern.matches(&url("http://a.b.example.com/")));
        assert!(!pattern.matches(&url("https://notexample.com/")));
        assert!(!pattern.matches(&url("https://example.com.evil.test/")));
    }

    #[test]
    fn the_path_and_query_are_matched_together() {
        let pattern = pattern("*://howl.me/link/?*");
        assert!(pattern.matches(&url("https://howl.me/link/?x=1")));
        assert!(!pattern.matches(&url("https://howl.me/link/")));
        assert!(!pattern.matches(&url("https://howl.me/other/?x=1")));
    }

    #[test]
    fn a_scheme_is_honoured_and_star_means_http_or_https() {
        let secure = pattern("https://urldefense.com/v3/*");
        assert!(secure.matches(&url("https://urldefense.com/v3/__x")));
        assert!(!secure.matches(&url("http://urldefense.com/v3/__x")));
        let any = pattern("*://example.com/*");
        assert!(any.matches(&url("http://example.com/")));
        assert!(!any.matches(&url("ftp://example.com/")));
    }

    #[test]
    fn a_literal_path_without_a_wildcard_must_match_exactly() {
        let pattern = pattern("*://www.tkqlhce.com/click-");
        assert!(pattern.matches(&url("https://www.tkqlhce.com/click-")));
        assert!(!pattern.matches(&url("https://www.tkqlhce.com/click-1")));
    }

    #[test]
    fn a_unicode_host_pattern_matches_the_punycoded_address() {
        let subdomains = pattern("*://*.bücher.example/*");
        assert!(subdomains.matches(&url("https://xn--bcher-kva.example/a")));
        assert!(subdomains.matches(&url("https://shop.xn--bcher-kva.example/")));
        assert!(!subdomains.matches(&url("https://example.com/")));
        assert!(pattern("*://bücher.example/*").matches(&url("https://xn--bcher-kva.example/")));
    }

    #[test]
    fn a_malformed_pattern_is_an_error() {
        for text in [
            "example.com/*",
            "gopher://x/",
            "*://a*b.com/*",
            "*://*./",
            "*:///x",
        ] {
            assert!(Pattern::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_scope_needs_an_include_and_no_exclude() {
        let scope = Scope::parse(
            &["*://*.twitter.com/*".to_owned()],
            &["*://*.twitter.com/i/redirect?*".to_owned()],
        )
        .expect("the scope is valid");
        assert!(scope.applies_to(&url("https://twitter.com/a?s=20")));
        assert!(!scope.applies_to(&url("https://twitter.com/i/redirect?url=x")));
        assert!(!scope.applies_to(&url("https://example.com/")));
        assert!(Scope::default().applies_to(&url("https://example.com/")));
    }
}
