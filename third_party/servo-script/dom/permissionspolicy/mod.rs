/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: Permissions Policy for documents (PERM-1, EC18).

//! Permissions Policy (PERM-1, EC18) in `servo-script`.
//!
//! <https://w3c.github.io/webappsec-permissions-policy/>
//!
//! The policy data lives in `servo-net-traits`' `PolicyContainer` (it travels
//! with `LoadData` across processes); this module parses the header and the
//! iframe `allow` attribute, matches allowlists, and answers
//! `Document::allowed_to_use_feature`.

mod allowlist;
mod attribute;
mod header;

use std::sync::Arc;

use content_security_policy::sandboxing_directive::SandboxingFlagSet;
use html5ever::local_name;
use http::HeaderMap;
use hyper_serde::Serde;
use net_traits::permissions_policy::{
    Allowlist, FrameResolution, PermissionsPolicy, PolicyFeature,
};
use net_traits::policy_container::PolicyContainer;
use rustc_hash::FxHashMap;
use servo_url::ServoUrl;
use url::{Origin, Url};

use crate::dom::bindings::codegen::Bindings::PermissionStatusBinding::PermissionName;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::document::Document;
use crate::dom::element::Element;
use crate::dom::html::embedded_content::htmliframeelement::HTMLIFrameElement;
use crate::dom::node::NodeTraits;

pub(crate) use self::allowlist::allowlist_matches;

/// The policy-controlled feature a `PermissionName` names, if Mercury gates
/// it. Features not listed here keep today's behaviour (allowed).
pub(crate) fn policy_feature(feature: PermissionName) -> Option<PolicyFeature> {
    Some(match feature {
        PermissionName::Camera => PolicyFeature::Camera,
        PermissionName::Microphone => PolicyFeature::Microphone,
        PermissionName::Geolocation => PolicyFeature::Geolocation,
        PermissionName::Midi => PolicyFeature::Midi,
        PermissionName::Bluetooth => PolicyFeature::Bluetooth,
        PermissionName::Gamepad => PolicyFeature::Gamepad,
        PermissionName::Screen_wake_lock => PolicyFeature::ScreenWakeLock,
        PermissionName::Speaker => PolicyFeature::SpeakerSelection,
        _ => return None,
    })
}

/// Whether `document` may use `feature`, for entry points that have no
/// `PermissionName` (fullscreen, autoplay, clipboard).
pub(crate) fn allows_policy_feature(document: &Document, feature: PolicyFeature) -> bool {
    let origin = document.origin().immutable().clone().into_url_origin();
    let container = document.policy_container();
    let policy = &container.permissions_policy;
    let origin = if origin.is_tuple() {
        Some(&origin)
    } else {
        None
    };
    policy.is_feature_enabled(feature, origin, allowlist_matches)
}

/// Whether `document` may use `feature` (PP §9.10, "is feature enabled in
/// document for origin?").
pub(crate) fn allows(document: &Document, feature: PermissionName) -> bool {
    let Some(feature) = policy_feature(feature) else {
        return true;
    };
    allows_policy_feature(document, feature)
}

/// Apply a response's `Permissions-Policy` header to its document's policy
/// container (PP §9.1, §9.2 and §9.6). Only features enabled by the inherited
/// policy can be declared.
pub(crate) fn apply_response_policy(
    container: &mut PolicyContainer,
    headers: &Option<Serde<HeaderMap>>,
    origin: &Origin,
    inherited: &PermissionsPolicy,
) {
    let declared = header::parse_header(headers, origin);
    // The inherited map was resolved for the URL the frame was created for. A
    // redirect may end at another origin, so re-run §9.7 for the origin of the
    // final response when the frame's resolution inputs are available.
    let mut inherited_map = inherited.inherited.clone();
    if let Some(frame) = &inherited.frame_resolution
        && let Ok(parent_url) = Url::parse(&frame.parent_origin)
    {
        let parent_origin = parent_url.origin();
        let parent_policy = PermissionsPolicy {
            inherited: frame.parent_inherited.clone(),
            declared: frame.parent_declared.clone(),
            ..Default::default()
        };
        for feature in PolicyFeature::ALL {
            inherited_map.insert(
                *feature,
                define_inherited_policy(
                    *feature,
                    &parent_policy,
                    &parent_origin,
                    &frame.container,
                    origin,
                ),
            );
        }
    }
    let declared: FxHashMap<_, _> = declared
        .into_iter()
        .filter(|(feature, _)| inherited_map.get(feature).copied().unwrap_or(true))
        .collect();
    container.permissions_policy = PermissionsPolicy {
        inherited: inherited_map,
        declared,
        ..Default::default()
    };
}

/// The policy container a document keeps when it navigates its own browsing
/// context (reload, `location`, form submission, meta refresh): the current
/// document's inherited policy.
///
/// `LoadData::new` leaves `policy_container` empty, and an empty policy means
/// every feature is enabled, so without this a frame that was denied camera,
/// microphone or geolocation could regain them by navigating itself. The
/// document's own `Permissions-Policy` header is re-applied from the new
/// response; only the inherited map has to survive.
///
/// The §9.7 inputs ([`FrameResolution`]) are kept too: the navigated document
/// may have another origin, so `apply_response_policy` re-resolves the
/// inherited map for it (a same-origin frame that goes cross-origin loses its
/// grants, and the reverse regains them) exactly as it does for a redirect.
pub(crate) fn policy_container_for_self_navigation(
    container: &PolicyContainer,
) -> Option<Arc<PolicyContainer>> {
    Some(Arc::new(PolicyContainer {
        permissions_policy: PermissionsPolicy {
            inherited: container.permissions_policy.inherited.clone(),
            declared: Default::default(),
            frame_resolution: container.permissions_policy.frame_resolution.clone(),
        },
        ..container.clone()
    }))
}

/// The policy container a child document loads with: the parent's, with the
/// inherited policy resolved against the iframe's `allow`/`allowfullscreen`
/// attributes and the child's origin (PP §9.4 and §9.7).
pub(crate) fn policy_container_for_iframe(
    iframe: &HTMLIFrameElement,
    parent: &PolicyContainer,
    child_url: &ServoUrl,
) -> Arc<PolicyContainer> {
    let document = iframe.owner_document();
    let parent_origin = document.origin().immutable().clone().into_url_origin();
    let child_origin = declared_origin(iframe, child_url);
    let container_policy = container_policy_for_element(iframe, &parent_origin, &child_origin);

    let mut inherited = FxHashMap::default();
    for feature in PolicyFeature::ALL {
        inherited.insert(
            *feature,
            define_inherited_policy(
                *feature,
                &parent.permissions_policy,
                &parent_origin,
                &container_policy,
                &child_origin,
            ),
        );
    }

    let mut policy_container = parent.clone();
    policy_container.permissions_policy = PermissionsPolicy {
        inherited,
        declared: Default::default(),
        // Kept until the response origin is known, so that a redirect is
        // re-resolved against the final origin (§9.7 again).
        frame_resolution: Some(FrameResolution {
            parent_origin: parent_origin.ascii_serialization(),
            parent_inherited: parent.permissions_policy.inherited.clone(),
            parent_declared: parent.permissions_policy.declared.clone(),
            container: container_policy,
        }),
    };
    Arc::new(policy_container)
}

/// The origin the frame is expected to load (PP §7.2, "declared origin").
fn declared_origin(iframe: &HTMLIFrameElement, url: &ServoUrl) -> Origin {
    let document = iframe.owner_document();
    let parent_origin = document.origin().immutable().clone().into_url_origin();
    if iframe
        .sandboxing_flag_set()
        .contains(SandboxingFlagSet::SANDBOXED_ORIGIN_BROWSING_CONTEXT_FLAG)
    {
        return Origin::new_opaque();
    }
    if matches!(url.scheme(), "about" | "javascript") {
        return parent_origin;
    }
    url.origin().into_url_origin()
}

/// PP §9.4, "process permissions policy attributes".
fn container_policy_for_element(
    element: &HTMLIFrameElement,
    container: &Origin,
    target: &Origin,
) -> FxHashMap<PolicyFeature, Allowlist> {
    let element = element.upcast::<Element>();
    let allow = element.get_string_attribute(&local_name!("allow"));
    let allow = allow.str();
    let allowfullscreen = element.has_attribute(&local_name!("allowfullscreen"));
    container_policy(&allow, allowfullscreen, container, target)
}

fn container_policy(
    allow: &str,
    allowfullscreen: bool,
    container: &Origin,
    target: &Origin,
) -> FxHashMap<PolicyFeature, Allowlist> {
    let mut policy = attribute::parse_allow_attribute(allow, container, Some(target));
    if allowfullscreen && !policy.contains_key(&PolicyFeature::Fullscreen) {
        policy.insert(PolicyFeature::Fullscreen, Allowlist::all());
    }
    policy
}

/// PP §9.7, "define an inherited policy for feature in container at origin".
fn define_inherited_policy(
    feature: PolicyFeature,
    parent_policy: &PermissionsPolicy,
    parent_origin: &Origin,
    container_policy: &FxHashMap<PolicyFeature, Allowlist>,
    origin: &Origin,
) -> bool {
    // The container is never null in this call path (a document has an
    // iframe element or it is top-level, where this is not called).
    //
    // Steps 2-3: the parent document's policy must allow both the origin that
    // will be loaded and the parent's own origin.
    if !get_feature_value(feature, parent_policy, origin) {
        return false;
    }
    if !get_feature_value(feature, parent_policy, parent_origin) {
        return false;
    }
    // Steps 4-5: the container policy (the `allow` attribute).
    if let Some(allowlist) = container_policy.get(&feature) {
        return allowlist_matches(allowlist, origin);
    }
    // Steps 6-8: the default allowlist.
    if feature.default_allowlist_is_all() {
        return true;
    }
    origin == parent_origin
}

/// PP §9.8, "get feature value for origin".
fn get_feature_value(feature: PolicyFeature, policy: &PermissionsPolicy, origin: &Origin) -> bool {
    if !policy.inherited.get(&feature).copied().unwrap_or(true) {
        return false;
    }
    match policy.declared.get(&feature) {
        Some(allowlist) => allowlist_matches(allowlist, origin),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use url::Url;

    fn origin(url: &str) -> Origin {
        Url::parse(url).unwrap().origin()
    }

    fn declaration(feature: PolicyFeature, allowlist: Allowlist) -> PermissionsPolicy {
        let mut policy = PermissionsPolicy::default();
        policy.declared.insert(feature, allowlist);
        policy
    }

    #[test]
    fn permissionspolicy_permission_names_map_to_their_features() {
        assert_eq!(
            policy_feature(PermissionName::Camera),
            Some(PolicyFeature::Camera)
        );
        assert_eq!(
            policy_feature(PermissionName::Geolocation),
            Some(PolicyFeature::Geolocation)
        );
        assert_eq!(policy_feature(PermissionName::Notifications), None);
        assert_eq!(policy_feature(PermissionName::Push), None);
    }

    #[test]
    fn permissionspolicy_cross_origin_frames_get_the_self_default() {
        let parent = origin("https://a.example");
        let same = origin("https://a.example");
        let cross = origin("https://b.example");
        let empty = FxHashMap::default();
        let default = PermissionsPolicy::default();
        assert!(define_inherited_policy(
            PolicyFeature::Camera,
            &default,
            &parent,
            &empty,
            &same
        ));
        assert!(!define_inherited_policy(
            PolicyFeature::Camera,
            &default,
            &parent,
            &empty,
            &cross
        ));
        // `sync-xhr` keeps its `*` default.
        assert!(define_inherited_policy(
            PolicyFeature::SyncXhr,
            &default,
            &parent,
            &empty,
            &cross
        ));
    }

    #[test]
    fn permissionspolicy_allow_grants_the_frames_own_origin_only() {
        let parent = origin("https://a.example");
        let cross = origin("https://b.example");
        let container = attribute::parse_allow_attribute("camera", &parent, Some(&cross));
        assert!(define_inherited_policy(
            PolicyFeature::Camera,
            &PermissionsPolicy::default(),
            &parent,
            &container,
            &cross
        ));
        let other = origin("https://c.example");
        assert!(!define_inherited_policy(
            PolicyFeature::Camera,
            &PermissionsPolicy::default(),
            &parent,
            &container,
            &other
        ));
    }

    #[test]
    fn permissionspolicy_a_restricted_parent_cannot_be_regranted() {
        let parent = origin("https://a.example");
        let cross = origin("https://b.example");
        // The parent declares the child's origin, so the child-origin check
        // passes; only the parent-origin check (§9.7 step 3) can deny.
        let parent_policy = declaration(
            PolicyFeature::Camera,
            Allowlist {
                expressions: vec!["https://b.example".to_owned()],
                ..Allowlist::default()
            },
        );
        let container = attribute::parse_allow_attribute("camera", &parent, Some(&cross));
        assert!(!define_inherited_policy(
            PolicyFeature::Camera,
            &parent_policy,
            &parent,
            &container,
            &cross
        ));
    }

    #[test]
    fn permissionspolicy_allowfullscreen_grants_fullscreen_and_allow_wins() {
        let parent = origin("https://a.example");
        let cross = origin("https://b.example");
        let container = container_policy("", true, &parent, &cross);
        assert!(define_inherited_policy(
            PolicyFeature::Fullscreen,
            &PermissionsPolicy::default(),
            &parent,
            &container,
            &cross
        ));
        let container = container_policy("fullscreen 'self'", true, &parent, &cross);
        assert!(!define_inherited_policy(
            PolicyFeature::Fullscreen,
            &PermissionsPolicy::default(),
            &parent,
            &container,
            &cross
        ));
    }

    #[test]
    fn permissionspolicy_an_opaque_origin_matches_only_the_special_value() {
        let parent = origin("https://a.example");
        let opaque = Origin::new_opaque();
        let container = attribute::parse_allow_attribute("camera *", &parent, Some(&opaque));
        assert!(define_inherited_policy(
            PolicyFeature::Camera,
            &PermissionsPolicy::default(),
            &parent,
            &container,
            &opaque
        ));
        let container = attribute::parse_allow_attribute("camera 'self'", &parent, Some(&opaque));
        assert!(!define_inherited_policy(
            PolicyFeature::Camera,
            &PermissionsPolicy::default(),
            &parent,
            &container,
            &opaque
        ));
    }

    #[test]
    fn permissionspolicy_a_redirect_is_rechecked_against_the_final_origin() {
        let parent_origin = origin("https://parent.example");
        let declared_child = origin("https://frame.example");
        let redirected = origin("https://evil.example");
        let parent_policy = PermissionsPolicy::default();
        let container =
            attribute::parse_allow_attribute("camera", &parent_origin, Some(&declared_child));

        let mut inherited = FxHashMap::default();
        for feature in PolicyFeature::ALL {
            inherited.insert(
                *feature,
                define_inherited_policy(
                    *feature,
                    &parent_policy,
                    &parent_origin,
                    &container,
                    &declared_child,
                ),
            );
        }
        let mut policy_container = PolicyContainer::default();
        policy_container.permissions_policy = PermissionsPolicy {
            inherited,
            frame_resolution: Some(FrameResolution {
                parent_origin: parent_origin.ascii_serialization(),
                parent_inherited: parent_policy.inherited.clone(),
                parent_declared: parent_policy.declared.clone(),
                container,
            }),
            ..Default::default()
        };
        let inherited = policy_container.permissions_policy.clone();
        assert!(inherited.is_feature_enabled(
            PolicyFeature::Camera,
            Some(&declared_child),
            allowlist_matches
        ));

        // The response is for another origin after a redirect: the `allow`
        // attribute no longer matches, so camera must be denied.
        apply_response_policy(&mut policy_container, &None, &redirected, &inherited);
        assert!(!policy_container.permissions_policy.is_feature_enabled(
            PolicyFeature::Camera,
            Some(&redirected),
            allowlist_matches
        ));
    }

    #[test]
    fn permissionspolicy_a_denied_frame_cannot_regain_features_by_navigating_itself() {
        let frame_origin = origin("https://frame.example");
        let denied = [
            PolicyFeature::Camera,
            PolicyFeature::Microphone,
            PolicyFeature::Geolocation,
        ];
        let mut container = PolicyContainer::default();
        for feature in denied {
            container
                .permissions_policy
                .inherited
                .insert(feature, false);
        }

        // A reload carries the current policy container in its load data.
        let carried = policy_container_for_self_navigation(&container)
            .expect("a self-navigation must carry the current policy container");
        let mut reloaded = (*carried).clone();
        // The reload's response has no Permissions-Policy header.
        apply_response_policy(
            &mut reloaded,
            &None,
            &frame_origin,
            &carried.permissions_policy,
        );

        for feature in denied {
            assert!(
                !reloaded.permissions_policy.is_feature_enabled(
                    feature,
                    Some(&frame_origin),
                    allowlist_matches
                ),
                "{feature:?} was regained by a self-navigation"
            );
        }
    }

    #[test]
    fn permissionspolicy_self_navigation_re_resolves_for_the_new_origin() {
        let parent_origin = origin("https://parent.example");
        let cross_origin = origin("https://frame.example");
        let parent_policy = PermissionsPolicy::default();
        let empty_container = FxHashMap::default();

        // The policy container of a frame whose inherited policy was resolved
        // for `initial_origin`, with the §9.7 inputs kept for the next origin.
        let frame_container = |initial_origin: &Origin| {
            let mut inherited = FxHashMap::default();
            for feature in PolicyFeature::ALL {
                inherited.insert(
                    *feature,
                    define_inherited_policy(
                        *feature,
                        &parent_policy,
                        &parent_origin,
                        &empty_container,
                        initial_origin,
                    ),
                );
            }
            let mut container = PolicyContainer::default();
            container.permissions_policy = PermissionsPolicy {
                inherited,
                frame_resolution: Some(FrameResolution {
                    parent_origin: parent_origin.ascii_serialization(),
                    parent_inherited: parent_policy.inherited.clone(),
                    parent_declared: parent_policy.declared.clone(),
                    container: empty_container.clone(),
                }),
                ..Default::default()
            };
            container
        };

        // Same-origin frame (camera allowed by the 'self' default) navigates
        // cross-origin: the carried policy is re-resolved and camera is lost.
        let carried = policy_container_for_self_navigation(&frame_container(&parent_origin))
            .expect("a self-navigation must carry the current policy container");
        let mut navigated = (*carried).clone();
        apply_response_policy(
            &mut navigated,
            &None,
            &cross_origin,
            &carried.permissions_policy,
        );
        assert!(
            frame_container(&parent_origin)
                .permissions_policy
                .is_feature_enabled(
                    PolicyFeature::Camera,
                    Some(&parent_origin),
                    allowlist_matches
                )
        );
        assert!(!navigated.permissions_policy.is_feature_enabled(
            PolicyFeature::Camera,
            Some(&cross_origin),
            allowlist_matches
        ));

        // The reverse: a cross-origin frame that was denied navigates to the
        // parent's origin and regains camera.
        let carried = policy_container_for_self_navigation(&frame_container(&cross_origin))
            .expect("a self-navigation must carry the current policy container");
        let mut navigated = (*carried).clone();
        apply_response_policy(
            &mut navigated,
            &None,
            &parent_origin,
            &carried.permissions_policy,
        );
        assert!(
            !frame_container(&cross_origin)
                .permissions_policy
                .is_feature_enabled(
                    PolicyFeature::Camera,
                    Some(&cross_origin),
                    allowlist_matches
                )
        );
        assert!(navigated.permissions_policy.is_feature_enabled(
            PolicyFeature::Camera,
            Some(&parent_origin),
            allowlist_matches
        ));
    }

    #[test]
    fn permissionspolicy_the_response_header_cannot_widen_the_inherited_policy() {
        let mut container = PolicyContainer::default();
        let inherited = PermissionsPolicy {
            inherited: FxHashMap::from_iter([(PolicyFeature::Camera, false)]),
            ..PermissionsPolicy::default()
        };
        let mut headers = HeaderMap::new();
        headers.insert("permissions-policy", "camera=*".parse().unwrap());
        apply_response_policy(
            &mut container,
            &Some(Serde(headers)),
            &origin("https://a.example"),
            &inherited,
        );
        assert!(container.permissions_policy.declared.is_empty());
        assert_eq!(
            container
                .permissions_policy
                .inherited
                .get(&PolicyFeature::Camera),
            Some(&false)
        );
    }
}
