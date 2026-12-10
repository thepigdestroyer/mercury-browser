// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Debouncing: a link that goes through a tracking (bounce) server names the real destination
//! inside itself; the destination is taken out and loaded directly. AMP viewer and cache
//! addresses are the same thing with the publisher's address in the path (De-AMP).

use std::net::{Ipv4Addr, Ipv6Addr};

use base64::Engine as _;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use percent_encoding::percent_decode_str;
use regex::Regex;
use url::{Host, Url};

use crate::pattern::Scope;

#[derive(Debug, Clone)]
pub(crate) enum Action {
    /// The destination is the value of a query parameter (base64 first, when `base64`).
    Redirect { param: String, base64: bool },
    /// The destination is the first capture group of a regular expression over the path.
    RegexPath(Regex),
    /// The destination is a template (`$1`) filled with the first capture group.
    RegexPathTemplate { path: Regex, template: String },
}

#[derive(Debug, Clone)]
pub(crate) struct DebounceRule {
    pub(crate) scope: Scope,
    pub(crate) action: Action,
    /// Put in front of a destination that has no scheme.
    pub(crate) prepend_scheme: Option<String>,
    /// An AMP rule: governed by the De-AMP switch, not the debounce one.
    pub(crate) de_amp: bool,
}

/// What an unwrap removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Debounce,
    DeAmp,
}

const BASE64_STANDARD: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);
const BASE64_URL_SAFE: GeneralPurpose = GeneralPurpose::new(
    &alphabet::URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Takes one wrapper off `url`: the first enabled rule that matches and names an acceptable
/// destination wins.
pub(crate) fn unwrap_once(
    url: &Url,
    rules: &[DebounceRule],
    allow_bounce: bool,
    allow_amp: bool,
) -> Option<(Url, Kind)> {
    rules.iter().find_map(|rule| {
        let enabled = if rule.de_amp { allow_amp } else { allow_bounce };
        if !enabled || !rule.scope.applies_to(url) {
            return None;
        }
        let destination = destination_of(url, rule)?;
        acceptable(url, &destination).then_some((
            destination,
            if rule.de_amp {
                Kind::DeAmp
            } else {
                Kind::Debounce
            },
        ))
    })
}

fn destination_of(url: &Url, rule: &DebounceRule) -> Option<Url> {
    let text = match &rule.action {
        Action::Redirect { param, base64 } => {
            let raw = raw_query_value(url, param)?;
            let value = percent_decode_str(raw).decode_utf8().ok()?.into_owned();
            if *base64 {
                decode_base64(value.trim())?
            } else {
                value
            }
        }
        Action::RegexPath(expression) => {
            let capture = expression.captures(url.path())?.get(1)?.as_str();
            let mut text = decode_if_encoded_url(capture);
            if rule.de_amp
                && let Some(query) = url.query()
            {
                text.push('?');
                text.push_str(query);
            }
            text
        }
        Action::RegexPathTemplate { path, template } => {
            let capture = path.captures(url.path())?.get(1)?.as_str();
            template.replace("$1", capture)
        }
    };
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let text = match (&rule.prepend_scheme, text.contains("://")) {
        (Some(scheme), false) => format!("{scheme}://{text}"),
        _ => text.to_owned(),
    };
    Url::parse(&text).ok()
}

/// The value of the first parameter named `name`, still percent-encoded and with `+` as it is.
fn raw_query_value<'a>(url: &'a Url, name: &str) -> Option<&'a str> {
    url.query()?.split('&').find_map(|segment| {
        let (key, value) = segment.split_once('=')?;
        (percent_decode_str(key).decode_utf8_lossy() == name).then_some(value)
    })
}

fn decode_base64(text: &str) -> Option<String> {
    let bytes = BASE64_STANDARD
        .decode(text)
        .or_else(|_| BASE64_URL_SAFE.decode(text))
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// A path capture that holds an encoded address (`https%3A%2F%2F…`) is decoded; one that is a
/// plain `host/path` keeps its encoding, since `%2F` in a path means something there.
fn decode_if_encoded_url(capture: &str) -> String {
    let lower = capture.to_ascii_lowercase();
    if lower.contains("%3a%2f%2f") || lower.contains(":%2f%2f") {
        percent_decode_str(capture).decode_utf8_lossy().into_owned()
    } else {
        capture.to_owned()
    }
}

/// The safety rules for a destination: absolute `http(s)`, a host, no credentials, not the
/// source, and not a local or private address (a public wrapper must not aim the user at the LAN).
/// An https wrapper never unwraps to http: that would lose the secure origin.
fn acceptable(source: &Url, destination: &Url) -> bool {
    matches!(destination.scheme(), "http" | "https")
        && destination.username().is_empty()
        && destination.password().is_none()
        && !(source.scheme() == "https" && destination.scheme() == "http")
        && destination != source
        && match destination.host() {
            Some(Host::Domain(domain)) => !is_local_name(domain),
            Some(Host::Ipv4(address)) => !is_local_v4(address),
            Some(Host::Ipv6(address)) => !is_local_v6(address),
            None => false,
        }
}

/// DNS names that resolve an address embedded in the name to that address. A destination under
/// one is treated as the address it names (`127.0.0.1.nip.io` is 127.0.0.1).
const WILDCARD_DNS_SUFFIXES: &[&str] = &[
    "nip.io",
    "sslip.io",
    "xip.io",
    "traefik.me",
    "localtest.me",
    "lvh.me",
    "vcap.me",
];

/// Whether a domain is local by its name alone. This is a name check, not a resolution: a normal
/// domain can still resolve to a private address, which no check here can see.
fn is_local_name(domain: &str) -> bool {
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    if !domain.contains('.') {
        return true;
    }
    if leading_ipv4(&domain).is_some_and(is_local_v4) {
        return true;
    }
    let under = |suffix: &str| domain == suffix || domain.ends_with(&format!(".{suffix}"));
    if WILDCARD_DNS_SUFFIXES.iter().any(|suffix| under(suffix)) {
        return true;
    }
    [
        "localhost",
        "local",
        "internal",
        "lan",
        "home.arpa",
        "intranet",
    ]
    .iter()
    .any(|suffix| under(suffix))
}

/// The IPv4 address the first four labels spell, if they spell one (`192.168.1.1.example.com`).
fn leading_ipv4(domain: &str) -> Option<Ipv4Addr> {
    let mut labels = domain.split('.');
    let mut octet = || labels.next()?.parse::<u8>().ok();
    Some(Ipv4Addr::new(octet()?, octet()?, octet()?, octet()?))
}

fn is_local_v4(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    address.is_loopback()
        || address.is_private()
        || address.is_link_local()
        || address.is_unspecified()
        || address.is_broadcast()
        || (a == 100 && (64..128).contains(&b))
}

fn is_local_v6(address: Ipv6Addr) -> bool {
    if let Some(mapped) = address.to_ipv4_mapped() {
        return is_local_v4(mapped);
    }
    address.is_loopback()
        || address.is_unspecified()
        || address.is_unique_local()
        || address.is_unicast_link_local()
}

/// Whether the host of `url` is a local or private name or address; shared with the tests.
#[cfg(test)]
pub(crate) fn is_local_host(url: &Url) -> bool {
    !acceptable(&Url::parse("https://x.invalid.test/").expect("valid"), url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::parse_debounce_rules;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("the test URL is valid")
    }

    fn rules(json: &str) -> Vec<DebounceRule> {
        parse_debounce_rules(json).expect("the test rules are valid")
    }

    fn unwrap(json: &str, text: &str) -> Option<String> {
        unwrap_once(&url(text), &rules(json), true, true).map(|(url, _)| url.to_string())
    }

    const REDIRECT: &str = r#"[{"include": ["*://click.example/r*"], "exclude": [], "action": "redirect", "param": "q"}]"#;

    #[test]
    fn a_redirect_parameter_names_the_destination() {
        assert_eq!(
            unwrap(
                REDIRECT,
                "https://click.example/r?q=https%3A%2F%2Fnews.example%2Fa%3Fid%3D7&x=1"
            ),
            Some("https://news.example/a?id=7".to_owned())
        );
    }

    #[test]
    fn a_missing_or_empty_parameter_is_not_a_wrapper() {
        assert_eq!(unwrap(REDIRECT, "https://click.example/r?x=1"), None);
        assert_eq!(unwrap(REDIRECT, "https://click.example/r?q="), None);
        assert_eq!(unwrap(REDIRECT, "https://click.example/r"), None);
    }

    #[test]
    fn a_base64_destination_decodes_in_both_alphabets_with_or_without_padding() {
        let rules = r#"[{"include": ["*://b.example/*"], "exclude": [], "action": "base64,redirect", "param": "u"}]"#;
        // "https://news.example/a?x=1", padded and unpadded
        for encoded in [
            "aHR0cHM6Ly9uZXdzLmV4YW1wbGUvYT94PTE%3D",
            "aHR0cHM6Ly9uZXdzLmV4YW1wbGUvYT94PTE",
        ] {
            assert_eq!(
                unwrap(rules, &format!("https://b.example/go?u={encoded}")),
                Some("https://news.example/a?x=1".to_owned()),
                "{encoded}"
            );
        }
        // "https://n.example/??>>" has '+' and '/' in standard base64 and '-' and '_' in URL-safe.
        // Url::parse percent-encodes the '>' characters, so the expected form is normalised.
        let standard = base64::engine::general_purpose::STANDARD.encode("https://n.example/??>>");
        let url_safe = base64::engine::general_purpose::URL_SAFE.encode("https://n.example/??>>");
        assert_ne!(standard, url_safe);
        for encoded in [standard.replace('+', "%2B"), standard.clone(), url_safe] {
            assert_eq!(
                unwrap(rules, &format!("https://b.example/go?u={encoded}")),
                Some("https://n.example/??%3E%3E".to_owned()),
                "{encoded}"
            );
        }
    }

    #[test]
    fn invalid_base64_or_a_non_url_is_not_a_wrapper() {
        let rules = r#"[{"include": ["*://b.example/*"], "exclude": [], "action": "base64,redirect", "param": "u"}]"#;
        assert_eq!(unwrap(rules, "https://b.example/go?u=%21%21%21"), None);
        // "just text"
        assert_eq!(unwrap(rules, "https://b.example/go?u=anVzdCB0ZXh0"), None);
    }

    #[test]
    fn a_regex_path_with_a_scheme_to_prepend_gives_the_publishers_page() {
        let json = r#"[{"include": ["*://*.cdn.ampproject.org/c/s/*"], "exclude": [], "prepend_scheme": "https", "action": "regex-path", "param": "^/c/s/(.*)$", "pref": "brave.de_amp.enabled"}]"#;
        let (destination, kind) = unwrap_once(
            &url("https://news-example-com.cdn.ampproject.org/c/s/news.example/a/b?amp_js_v=0.1"),
            &rules(json),
            true,
            true,
        )
        .expect("an AMP cache address");
        assert_eq!(
            destination.as_str(),
            "https://news.example/a/b?amp_js_v=0.1"
        );
        assert_eq!(kind, Kind::DeAmp);
    }

    #[test]
    fn an_encoded_address_in_the_path_is_decoded() {
        let rules = r#"[{"include": ["*://click.redditmail.com/*"], "exclude": [], "action": "regex-path", "param": "^/CL0/([^/]+)/.*$"}]"#;
        assert_eq!(
            unwrap(
                rules,
                "https://click.redditmail.com/CL0/https:%2F%2Fwww.reddit.com%2Fr%2Frust/1/0100/abc"
            ),
            Some("https://www.reddit.com/r/rust".to_owned())
        );
    }

    #[test]
    fn a_template_fills_in_the_capture() {
        let rules = r#"[{"include": ["*://y2u.be/*"], "exclude": [], "action": "regex-path-template", "param": "^/([^/]+)$", "redirect_url_template": "https://www.youtube.com/watch?v=$1"}]"#;
        assert_eq!(
            unwrap(rules, "https://y2u.be/dQw4w9WgXcQ"),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_owned())
        );
    }

    #[test]
    fn an_unsafe_destination_is_never_taken() {
        for destination in [
            "http://192.168.1.1/admin",
            "http://10.0.0.1/",
            "http://127.0.0.1:8080/",
            "http://169.254.169.254/latest/meta-data",
            "http://100.64.0.1/",
            "http://localhost/",
            "http://app.localhost/",
            "http://printer.local/",
            "http://intranet/",
            "http://[::1]/",
            "http://[fd00::1]/",
            "http://[::ffff:192.168.0.1]/",
            // An address hidden behind a DNS name, and an https source downgraded to http.
            "http://127.0.0.1.nip.io:8080/",
            "http://10.0.0.1.sslip.io/",
            "http://192.168.1.1.example.com/",
            "http://news.example/a",
            "https://user:pass@news.example/a",
            "https://user@news.example/a",
            "javascript:alert(1)",
            "ftp://news.example/a",
            "data:text/html,hi",
            "file:///etc/passwd",
        ] {
            let encoded: String =
                url::form_urlencoded::byte_serialize(destination.as_bytes()).collect();
            assert_eq!(
                unwrap(REDIRECT, &format!("https://click.example/r?q={encoded}")),
                None,
                "{destination}"
            );
        }
    }

    #[test]
    fn the_source_is_not_its_own_destination() {
        let rules = r#"[{"include": ["*://click.example/*"], "exclude": [], "action": "regex-path-template", "param": "^/(.*)$", "redirect_url_template": "https://click.example/$1"}]"#;
        assert_eq!(unwrap(rules, "https://click.example/r"), None);
        assert_eq!(
            unwrap(rules, "https://click.example/r?z=1"),
            Some("https://click.example/r".to_owned())
        );
    }

    #[test]
    fn a_scheme_less_destination_needs_prepend_scheme() {
        let with = r#"[{"include": ["*://c.example/*"], "exclude": [], "prepend_scheme": "http", "action": "redirect", "param": "u"}]"#;
        let without = r#"[{"include": ["*://c.example/*"], "exclude": [], "action": "redirect", "param": "u"}]"#;
        assert_eq!(
            unwrap(with, "http://c.example/x?u=news.example%2Fa"),
            Some("http://news.example/a".to_owned())
        );
        assert_eq!(
            unwrap(with, "https://c.example/x?u=news.example%2Fa"),
            None,
            "an https wrapper is never downgraded"
        );
        assert_eq!(
            unwrap(without, "http://c.example/x?u=news.example%2Fa"),
            None
        );
    }

    #[test]
    fn an_excluded_address_is_not_unwrapped_and_a_failing_rule_lets_the_next_one_try() {
        let json = r#"[
            {"include": ["*://c.example/*"], "exclude": ["*://c.example/keep*"], "action": "redirect", "param": "a"},
            {"include": ["*://c.example/*"], "exclude": [], "action": "redirect", "param": "b"}
        ]"#;
        assert_eq!(
            unwrap(json, "https://c.example/go?b=https%3A%2F%2Fnews.example%2F"),
            Some("https://news.example/".to_owned())
        );
        assert_eq!(
            unwrap(
                json,
                "https://c.example/keep?a=https%3A%2F%2Fnews.example%2F"
            ),
            None
        );
    }

    #[test]
    fn the_switches_choose_between_bounce_and_amp_rules() {
        let json = r#"[
            {"include": ["*://c.example/*"], "exclude": [], "action": "redirect", "param": "u"},
            {"include": ["*://amp.example/*"], "exclude": [], "action": "redirect", "param": "u", "pref": "brave.de_amp.enabled"}
        ]"#;
        let rules = rules(json);
        let bounce = url("https://c.example/x?u=https%3A%2F%2Fa.example%2F");
        let amp = url("https://amp.example/x?u=https%3A%2F%2Fa.example%2F");
        assert!(unwrap_once(&bounce, &rules, false, true).is_none());
        assert!(unwrap_once(&bounce, &rules, true, false).is_some());
        assert!(unwrap_once(&amp, &rules, true, false).is_none());
        assert!(unwrap_once(&amp, &rules, false, true).is_some());
    }

    #[test]
    fn local_hosts_are_told_apart_from_public_ones() {
        assert!(is_local_host(&url("http://192.168.0.1/")));
        assert!(is_local_host(&url("http://127.0.0.1.nip.io:8080/")));
        assert!(is_local_host(&url("http://10.0.0.1.sslip.io/")));
        assert!(is_local_host(&url("http://192.168.1.1.example.com/")));
        assert!(is_local_host(&url("http://localtest.me/")));
        assert!(!is_local_host(&url("https://news.example/")));
        assert!(!is_local_host(&url("https://8.8.8.8/")));
        assert!(!is_local_host(&url("https://8.8.8.8.example.com/")));
    }
}
