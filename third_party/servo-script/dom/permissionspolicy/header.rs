/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the Permissions-Policy header (PERM-1, EC18).

//! The `Permissions-Policy` HTTP header.
//!
//! <https://w3c.github.io/webappsec-permissions-policy/#process-response-policy>

use http::HeaderMap;
use hyper_serde::Serde;
use net_traits::permissions_policy::{Allowlist, PolicyFeature};
use rustc_hash::FxHashMap;
use sfv::{BareItem, Dictionary, ListEntry, Parser};
use url::Origin;

/// Parse the `Permissions-Policy` header of a response into a declared policy
/// (Permissions Policy §9.1 and §9.2). `origin` resolves the `self` keyword.
///
/// A header that is not a valid structured field dictionary is ignored, as
/// the specification's "get a structured field value" returns null.
pub(crate) fn parse_header(
    headers: &Option<Serde<HeaderMap>>,
    origin: &Origin,
) -> FxHashMap<PolicyFeature, Allowlist> {
    let mut declarations = FxHashMap::default();
    let Some(headers) = headers else {
        return declarations;
    };
    let mut dictionary = Dictionary::new();
    for value in headers.get_all("permissions-policy").iter() {
        let Ok(value) = value.to_str() else {
            return declarations;
        };
        let Ok(parsed) = Parser::new(value).parse_dictionary::<Dictionary>() else {
            return declarations;
        };
        dictionary.extend(parsed);
    }
    for (key, entry) in dictionary {
        let Some(feature) = PolicyFeature::from_token(key.as_str()) else {
            continue;
        };
        if let Some(allowlist) = allowlist_from_entry(&entry, origin) {
            declarations.insert(feature, allowlist);
        }
    }
    declarations
}

fn token_text(item: &BareItem) -> Option<String> {
    match item {
        BareItem::Token(token) => Some(token.clone().into()),
        _ => None,
    }
}

fn string_text(item: &BareItem) -> Option<String> {
    match item {
        BareItem::String(string) => Some(string.clone().into()),
        _ => None,
    }
}

fn push_expression(allowlist: &mut Allowlist, expression: &str) {
    if expression.is_empty() || expression.contains('@') {
        return;
    }
    allowlist.expressions.push(expression.to_owned());
}

fn allowlist_from_entry(entry: &ListEntry, origin: &Origin) -> Option<Allowlist> {
    match entry {
        ListEntry::Item(item) => {
            if let Some(token) = token_text(&item.bare_item) {
                match token.as_str() {
                    "*" => return Some(Allowlist::all()),
                    "self" => {
                        return Some(Allowlist {
                            self_origin: Some(origin.ascii_serialization()),
                            ..Allowlist::default()
                        });
                    }
                    _ => {}
                }
            }
            let mut allowlist = Allowlist::default();
            let expression =
                string_text(&item.bare_item).or_else(|| token_text(&item.bare_item))?;
            push_expression(&mut allowlist, &expression);
            Some(allowlist)
        }
        ListEntry::InnerList(inner) => {
            let mut allowlist = Allowlist::default();
            for item in &inner.items {
                if token_text(&item.bare_item).as_deref() == Some("*") {
                    return Some(Allowlist::all());
                }
                if token_text(&item.bare_item).as_deref() == Some("self") {
                    allowlist.self_origin = Some(origin.ascii_serialization());
                    continue;
                }
                if let Some(expression) =
                    string_text(&item.bare_item).or_else(|| token_text(&item.bare_item))
                {
                    push_expression(&mut allowlist, &expression);
                }
            }
            Some(allowlist)
        }
    }
}

#[cfg(test)]
mod tests {
    use http::header::HeaderValue;
    use url::Url;

    use super::*;

    fn origin(url: &str) -> Origin {
        Url::parse(url).unwrap().origin()
    }

    fn headers(values: &[&'static str]) -> Option<Serde<HeaderMap>> {
        let mut map = HeaderMap::new();
        for value in values {
            map.append("permissions-policy", HeaderValue::from_static(value));
        }
        Some(Serde(map))
    }

    #[test]
    fn permissionspolicy_self_star_and_empty_allowlists() {
        let origin = origin("https://doc.example");
        let parsed = parse_header(
            &headers(&[r#"camera=(self "https://a.example"), microphone=*, geolocation=()"#]),
            &origin,
        );
        let camera = &parsed[&PolicyFeature::Camera];
        assert_eq!(camera.self_origin.as_deref(), Some("https://doc.example"));
        assert_eq!(camera.expressions, vec!["https://a.example".to_owned()]);
        assert!(parsed[&PolicyFeature::Microphone].all);
        assert_eq!(parsed[&PolicyFeature::Geolocation], Allowlist::default());
    }

    #[test]
    fn permissionspolicy_unknown_features_and_non_text_members_are_ignored() {
        let origin = origin("https://doc.example");
        let parsed = parse_header(
            &headers(&["xr-spatial-tracking=*, fullscreen, camera=1"]),
            &origin,
        );
        assert!(parsed.is_empty());
    }

    #[test]
    fn permissionspolicy_a_malformed_header_is_ignored_whole() {
        let origin = origin("https://doc.example");
        assert!(parse_header(&headers(&["camera=("]), &origin).is_empty());
        assert!(parse_header(&None, &origin).is_empty());
    }

    #[test]
    fn permissionspolicy_several_header_lines_merge() {
        let origin = origin("https://doc.example");
        let parsed = parse_header(&headers(&["camera=*", "microphone=(self)"]), &origin);
        assert!(parsed[&PolicyFeature::Camera].all);
        assert_eq!(
            parsed[&PolicyFeature::Microphone].self_origin.as_deref(),
            Some("https://doc.example")
        );
    }
}
