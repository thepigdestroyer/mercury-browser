// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Tracking-parameter rules: simple (every site), scoped (include and exclude patterns) and
//! conditional (a value test, or "only with another parameter"). Removal works on the raw query:
//! the pairs that stay keep their exact bytes and order, and so does the fragment.

use percent_encoding::percent_decode_str;
use regex::Regex;
use url::Url;

use crate::Purpose;
use crate::pattern::Scope;

#[derive(Debug, Clone)]
pub(crate) enum NameMatch {
    Exact(String),
    /// `utm_*`
    Prefix(String),
}

impl NameMatch {
    fn matches(&self, decoded_lower: &str) -> bool {
        match self {
            NameMatch::Exact(name) => decoded_lower == name,
            NameMatch::Prefix(prefix) => decoded_lower.starts_with(prefix.as_str()),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ParamSpec {
    name: NameMatch,
    value: Option<Regex>,
    requires: Option<String>,
}

impl ParamSpec {
    pub(crate) fn new(name: &str, value: Option<Regex>, requires: Option<&str>) -> ParamSpec {
        let name = decode(name).to_ascii_lowercase();
        let name = match name.strip_suffix('*') {
            Some(prefix) => NameMatch::Prefix(prefix.to_owned()),
            None => NameMatch::Exact(name),
        };
        ParamSpec {
            name,
            value,
            requires: requires.map(|other| decode(other).to_ascii_lowercase()),
        }
    }
}

/// A group of parameters with the sites they are removed on.
#[derive(Debug, Clone)]
pub(crate) struct ParamRule {
    pub(crate) scope: Scope,
    pub(crate) params: Vec<ParamSpec>,
    /// Only for "Copy clean link".
    pub(crate) copy_only: bool,
}

fn decode(text: &str) -> String {
    percent_decode_str(&text.replace('+', " "))
        .decode_utf8_lossy()
        .into_owned()
}

/// Removes every parameter the rules name from `url`. Returns the new URL and the (lower-case)
/// names removed; the names are empty and the URL is `url` itself when nothing was removed.
pub(crate) fn strip(url: &Url, rules: &[ParamRule], purpose: Purpose) -> (Url, Vec<String>) {
    let unchanged = || (url.clone(), Vec::new());
    let Some(query) = url.query() else {
        return unchanged();
    };
    let applicable: Vec<&ParamRule> = rules
        .iter()
        .filter(|rule| (purpose == Purpose::Copy || !rule.copy_only) && rule.scope.applies_to(url))
        .collect();
    if applicable.is_empty() {
        return unchanged();
    }
    let segments: Vec<(&str, String, String)> = query
        .split('&')
        .map(|segment| {
            let (name, value) = segment.split_once('=').unwrap_or((segment, ""));
            (segment, decode(name).to_ascii_lowercase(), decode(value))
        })
        .collect();
    let present = |name: &str| segments.iter().any(|(_, other, _)| other == name);
    let mut kept = Vec::with_capacity(segments.len());
    let mut removed = Vec::new();
    for (segment, name, value) in &segments {
        let drop = !name.is_empty()
            && applicable.iter().any(|rule| {
                rule.params.iter().any(|spec| {
                    spec.name.matches(name)
                        && spec.value.as_ref().is_none_or(|test| test.is_match(value))
                        && spec.requires.as_ref().is_none_or(|other| present(other))
                })
            });
        if drop {
            if !removed.contains(name) {
                removed.push(name.clone());
            }
        } else {
            kept.push(*segment);
        }
    }
    if removed.is_empty() {
        return unchanged();
    }
    let mut cleaned = url.clone();
    if kept.is_empty() || kept.iter().all(|segment| segment.is_empty()) {
        cleaned.set_query(None);
    } else {
        cleaned.set_query(Some(&kept.join("&")));
    }
    (cleaned, removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::parse_param_rules;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("the test URL is valid")
    }

    fn rules(json: &str) -> Vec<ParamRule> {
        parse_param_rules("test", json, false).expect("the test rules are valid")
    }

    fn cleaned(rules: &[ParamRule], text: &str) -> String {
        strip(&url(text), rules, Purpose::Navigate).0.to_string()
    }

    #[test]
    fn a_simple_prefix_rule_removes_the_family_and_keeps_the_rest() {
        let rules = rules(r#"[{"params": ["utm_*", "fbclid"]}]"#);
        assert_eq!(
            cleaned(
                &rules,
                "https://a.example/p?utm_source=x&id=7&UTM_Medium=m&fbclid=1#frag?x"
            ),
            "https://a.example/p?id=7#frag?x"
        );
    }

    #[test]
    fn an_empty_query_loses_its_question_mark() {
        let rules = rules(r#"[{"params": ["utm_source"]}]"#);
        assert_eq!(
            cleaned(&rules, "https://a.example/p?utm_source=x#top"),
            "https://a.example/p#top"
        );
    }

    #[test]
    fn what_stays_keeps_its_bytes_and_order() {
        let rules = rules(r#"[{"params": ["gclid"]}]"#);
        assert_eq!(
            cleaned(&rules, "https://a.example/p?b=%41%2f&gclid=1&a=x+y&&c"),
            "https://a.example/p?b=%41%2f&a=x+y&&c"
        );
        assert_eq!(
            cleaned(&rules, "https://a.example/p?a&&b"),
            "https://a.example/p?a&&b"
        );
    }

    #[test]
    fn a_value_with_no_equals_sign_is_still_a_name() {
        let rules = rules(r#"[{"params": ["fbclid"]}]"#);
        assert_eq!(
            cleaned(&rules, "https://a.example/?fbclid&x=1"),
            "https://a.example/?x=1"
        );
        assert_eq!(
            cleaned(&rules, "https://a.example/?fbclid="),
            "https://a.example/"
        );
    }

    #[test]
    fn a_scoped_rule_applies_only_inside_its_scope() {
        let rules = rules(
            r#"[{"include": ["*://*.facebook.com/*"], "exclude": [], "params": ["__tn__", "__cft__%5B0%5D", "ref"]}]"#,
        );
        assert_eq!(
            cleaned(
                &rules,
                "https://www.facebook.com/a?__tn__=x&ref=y&id=3&__cft__[0]=z"
            ),
            "https://www.facebook.com/a?id=3"
        );
        assert_eq!(
            cleaned(&rules, "https://example.com/a?ref=y"),
            "https://example.com/a?ref=y"
        );
    }

    #[test]
    fn a_conditional_rule_tests_the_value() {
        let rules = rules(
            r#"[{"include": ["*://*.twitter.com/*"], "params": [{"name": "s", "value_regex": "^[0-9]+$"}]}]"#,
        );
        assert_eq!(
            cleaned(&rules, "https://twitter.com/a/status/1?s=20"),
            "https://twitter.com/a/status/1"
        );
        assert_eq!(
            cleaned(&rules, "https://twitter.com/search?s=abc"),
            "https://twitter.com/search?s=abc"
        );
    }

    #[test]
    fn a_requires_rule_needs_the_other_parameter() {
        let rules = rules(r#"[{"params": ["mc_eid", {"name": "mc_cid", "requires": "mc_eid"}]}]"#);
        assert_eq!(
            cleaned(&rules, "https://a.example/?mc_cid=1&mc_eid=2&x=3"),
            "https://a.example/?x=3"
        );
        assert_eq!(
            cleaned(&rules, "https://a.example/?mc_cid=1&x=3"),
            "https://a.example/?mc_cid=1&x=3"
        );
    }

    #[test]
    fn a_copy_only_rule_is_for_copying() {
        let rules = parse_param_rules("test", r#"[{"params": ["si"]}]"#, true)
            .expect("the test rules are valid");
        let link = url("https://youtu.be/abc?si=xyz&t=5");
        assert!(strip(&link, &rules, Purpose::Navigate).1.is_empty());
        let (copied, removed) = strip(&link, &rules, Purpose::Copy);
        assert_eq!(copied.as_str(), "https://youtu.be/abc?t=5");
        assert_eq!(removed, ["si"]);
    }

    #[test]
    fn a_percent_encoded_name_matches_its_decoded_form() {
        let rules = rules(r#"[{"params": ["__cft__[0]"]}]"#);
        assert_eq!(
            cleaned(&rules, "https://a.example/?__cft__%5B0%5D=x&k=1"),
            "https://a.example/?k=1"
        );
    }

    #[test]
    fn a_url_without_a_query_is_left_alone() {
        let rules = rules(r#"[{"params": ["utm_source"]}]"#);
        let (unchanged, removed) = strip(
            &url("https://a.example/p#utm_source=1"),
            &rules,
            Purpose::Navigate,
        );
        assert_eq!(unchanged.as_str(), "https://a.example/p#utm_source=1");
        assert!(removed.is_empty());
    }
}
