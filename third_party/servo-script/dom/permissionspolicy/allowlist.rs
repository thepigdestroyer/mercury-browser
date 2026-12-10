/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: allowlist matching for Permissions Policy (PERM-1, EC18).

//! Allowlist matching for Permissions Policy.
//!
//! <https://w3c.github.io/webappsec-permissions-policy/#allowlists>

use net_traits::permissions_policy::Allowlist;
use url::{Origin, Url};

/// Whether an allowlist matches an origin (Permissions Policy §4.7).
pub(crate) fn allowlist_matches(allowlist: &Allowlist, origin: &Origin) -> bool {
    // Step 1: the special value `*` matches every origin.
    if allowlist.all {
        return true;
    }
    // "If origin is an opaque origin, return false."
    if !origin.is_tuple() {
        return false;
    }
    // Steps 2-3: `'self'` and `'src'` are stored resolved.
    let serialized = origin.ascii_serialization();
    if allowlist.self_origin.as_deref() == Some(serialized.as_str())
        || allowlist.src_origin.as_deref() == Some(serialized.as_str())
    {
        return true;
    }
    // Steps 5-8: every source expression.
    allowlist
        .expressions
        .iter()
        .any(|expression| matches_source_expression(expression, origin))
}

/// Whether one source expression (`https:`, `https://*.example.com:8443`,
/// or a serialized origin) matches an origin.
pub(crate) fn matches_source_expression(expression: &str, origin: &Origin) -> bool {
    if !origin.is_tuple() {
        return false;
    }
    let Ok(url) = Url::parse(&origin.ascii_serialization()) else {
        return false;
    };
    matches_expression_url(expression, &url)
}

fn scheme_matches(expression_scheme: &str, url: &Url) -> bool {
    if expression_scheme.eq_ignore_ascii_case(url.scheme()) {
        return true;
    }
    // A CSP source expression of `http:` also matches `https` (an upgrade).
    expression_scheme.eq_ignore_ascii_case("http") && url.scheme() == "https"
}

fn host_matches(expression_host: &str, url_host: &str) -> bool {
    if expression_host == "*" {
        return true;
    }
    if let Some(suffix) = expression_host.strip_prefix('*') {
        if suffix.starts_with('.') {
            // `*.example.com` matches subdomains only, not `example.com`
            // (the Permissions Policy specification says so explicitly).
            return url_host.ends_with(suffix) && url_host.len() > suffix.len();
        }
        return url_host.ends_with(suffix);
    }
    expression_host.eq_ignore_ascii_case(url_host)
}

fn port_matches(expression_port: Option<&str>, url: &Url) -> bool {
    match expression_port {
        None => url.port().is_none(),
        Some("*") => true,
        Some(port) => port
            .parse::<u16>()
            .ok()
            .is_some_and(|port| url.port_or_known_default() == Some(port)),
    }
}

fn matches_expression_url(expression: &str, url: &Url) -> bool {
    // A scheme source: `https:` (no `//`).
    if let Some(scheme) = expression.strip_suffix(':')
        && !scheme.contains("//")
    {
        return scheme_matches(scheme, url);
    }

    let (scheme, rest) = match expression.find("://") {
        Some(index) => (Some(&expression[..index]), &expression[index + 3..]),
        None => (None, expression),
    };
    if let Some(scheme) = scheme {
        if !scheme_matches(scheme, url) {
            return false;
        }
    } else if !matches!(url.scheme(), "http" | "https") {
        // Without a scheme the expression only matches the network schemes.
        return false;
    }

    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    let (host, port) = match authority.rfind(':') {
        Some(index) if !authority[index..].contains(']') => {
            (&authority[..index], Some(&authority[index + 1..]))
        }
        _ => (authority, None),
    };
    if !host_matches(host, url.host_str().unwrap_or("")) {
        return false;
    }
    if !port_matches(port, url) {
        return false;
    }
    // An origin serialises with the path `/`, so only an empty or `/` path in
    // the expression can match an origin.
    path.is_empty() || path == "/"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(url: &str) -> Origin {
        Url::parse(url).unwrap().origin()
    }

    #[test]
    fn permissionspolicy_the_special_value_matches_everything_including_opaque_origins() {
        let allowlist = Allowlist::all();
        assert!(allowlist_matches(&allowlist, &origin("https://a.example")));
        assert!(allowlist_matches(&allowlist, &Origin::new_opaque()));
    }

    #[test]
    fn permissionspolicy_self_never_matches_an_opaque_origin() {
        let allowlist = Allowlist {
            self_origin: Some(origin("https://a.example").ascii_serialization()),
            ..Allowlist::default()
        };
        assert!(allowlist_matches(&allowlist, &origin("https://a.example")));
        assert!(!allowlist_matches(&allowlist, &origin("https://b.example")));
        assert!(!allowlist_matches(&allowlist, &Origin::new_opaque()));
    }

    #[test]
    fn permissionspolicy_a_wildcard_host_covers_subdomains_only() {
        let expression = "https://*.example.com";
        assert!(matches_source_expression(
            expression,
            &origin("https://a.example.com")
        ));
        assert!(matches_source_expression(
            expression,
            &origin("https://a.b.example.com")
        ));
        assert!(!matches_source_expression(
            expression,
            &origin("https://example.com")
        ));
        assert!(!matches_source_expression(
            expression,
            &origin("http://a.example.com")
        ));
    }

    #[test]
    fn permissionspolicy_ports_and_schemes_follow_the_source_expression_rules() {
        assert!(!matches_source_expression(
            "https://example.com:8443",
            &origin("https://example.com")
        ));
        assert!(matches_source_expression(
            "https://example.com:8443",
            &origin("https://example.com:8443")
        ));
        assert!(matches_source_expression(
            "https://example.com:*",
            &origin("https://example.com:8443")
        ));
        assert!(matches_source_expression(
            "https:",
            &origin("https://example.com")
        ));
        // `http:` also matches an https origin (an upgrade).
        assert!(matches_source_expression(
            "http:",
            &origin("https://example.com")
        ));
        assert!(!matches_source_expression(
            "https:",
            &origin("http://example.com")
        ));
    }

    #[test]
    fn permissionspolicy_an_exact_origin_expression_matches_only_that_origin() {
        assert!(matches_source_expression(
            "https://a.example",
            &origin("https://a.example")
        ));
        assert!(!matches_source_expression(
            "https://a.example",
            &origin("https://a.example:8443")
        ));
    }
}
