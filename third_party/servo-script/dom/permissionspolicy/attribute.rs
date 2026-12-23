/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the iframe `allow` attribute (PERM-1, EC18).

//! The `allow` attribute of an iframe element.
//!
//! <https://w3c.github.io/webappsec-permissions-policy/#parse-policy-directive>

use net_traits::permissions_policy::{Allowlist, PolicyFeature};
use rustc_hash::FxHashMap;
use url::{Origin, Url};

/// Parse a serialized permissions policy (the `allow` attribute, PP §9.3)
/// into a policy directive. `container` is the origin of the document that
/// holds the element; `target` is the declared origin of the frame.
pub(crate) fn parse_allow_attribute(
    value: &str,
    container: &Origin,
    target: Option<&Origin>,
) -> FxHashMap<PolicyFeature, Allowlist> {
    let mut directive = FxHashMap::default();
    for declaration in value.split(';') {
        let mut tokens = declaration.split_ascii_whitespace();
        let Some(feature_name) = tokens.next() else {
            continue;
        };
        let Some(feature) = PolicyFeature::from_token(feature_name) else {
            continue;
        };
        // "If directive[feature] exists, then continue."
        if directive.contains_key(&feature) {
            continue;
        }
        let targetlist: Vec<&str> = tokens.collect();
        let mut allowlist = Allowlist::default();
        if targetlist.iter().any(|element| *element == "*") {
            allowlist = Allowlist::all();
        } else {
            if targetlist.is_empty()
                && let Some(target) = target
            {
                allowlist.src_origin = Some(target.ascii_serialization());
            }
            for element in targetlist {
                if element.eq_ignore_ascii_case("'self'") {
                    allowlist.self_origin = Some(container.ascii_serialization());
                    continue;
                }
                if element.eq_ignore_ascii_case("'src'")
                    && let Some(target) = target
                {
                    allowlist.src_origin = Some(target.ascii_serialization());
                    continue;
                }
                let Ok(url) = Url::parse(element) else {
                    continue;
                };
                if url.scheme() == "blob" || !url.username().is_empty() || url.password().is_some()
                {
                    continue;
                }
                let origin = url.origin();
                if origin.is_tuple() {
                    allowlist.expressions.push(origin.ascii_serialization());
                }
            }
        }
        directive.insert(feature, allowlist);
    }
    directive
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(url: &str) -> Origin {
        Url::parse(url).unwrap().origin()
    }

    #[test]
    fn permissionspolicy_a_bare_feature_allows_the_frames_own_origin() {
        let container = origin("https://parent.example");
        let target = origin("https://child.example");
        let directive = parse_allow_attribute("camera", &container, Some(&target));
        let camera = &directive[&PolicyFeature::Camera];
        assert_eq!(camera.src_origin.as_deref(), Some("https://child.example"));
        assert!(camera.self_origin.is_none());
        assert!(!camera.all);
    }

    #[test]
    fn permissionspolicy_self_is_the_container_document() {
        let container = origin("https://parent.example");
        let target = origin("https://child.example");
        let directive = parse_allow_attribute("camera 'self'", &container, Some(&target));
        assert_eq!(
            directive[&PolicyFeature::Camera].self_origin.as_deref(),
            Some("https://parent.example")
        );
    }

    #[test]
    fn permissionspolicy_star_and_none() {
        let container = origin("https://parent.example");
        let directive = parse_allow_attribute("camera *; microphone", &container, None);
        assert!(directive[&PolicyFeature::Camera].all);
        // No target origin: a bare feature has no `'src'` to resolve.
        assert!(directive[&PolicyFeature::Microphone].src_origin.is_none());
        assert!(!directive[&PolicyFeature::Microphone].all);
        let none = parse_allow_attribute("camera 'none'", &container, None);
        assert_eq!(none[&PolicyFeature::Camera], Allowlist::default());
    }

    #[test]
    fn permissionspolicy_duplicates_keep_the_first_and_unknown_features_are_skipped() {
        let container = origin("https://parent.example");
        let directive =
            parse_allow_attribute("camera *; camera; xr-spatial-tracking *", &container, None);
        assert!(directive[&PolicyFeature::Camera].all);
        assert_eq!(directive.len(), 1);
    }
}
