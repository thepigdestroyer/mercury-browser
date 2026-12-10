/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the data half of Permissions Policy (PERM-1, EC18). Parsing and
// matching live in servo-script's `dom/permissionspolicy/`; this crate only
// carries the policy across the process boundary in `PolicyContainer`.

//! <https://w3c.github.io/webappsec-permissions-policy/>

use malloc_size_of_derive::MallocSizeOf;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

/// A policy-controlled feature Mercury can gate. The token is the feature's
/// name in the `Permissions-Policy` header and the iframe `allow` attribute.
///
/// <https://github.com/w3c/webappsec-permissions-policy/blob/main/features.md>
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, MallocSizeOf, PartialEq, Serialize)]
pub enum PolicyFeature {
    Accelerometer,
    AmbientLightSensor,
    Autoplay,
    Bluetooth,
    Camera,
    ClipboardRead,
    ClipboardWrite,
    DisplayCapture,
    DocumentDomain,
    EncryptedMedia,
    Fullscreen,
    Gamepad,
    Geolocation,
    Gyroscope,
    Hid,
    LocalNetworkAccess,
    Magnetometer,
    Microphone,
    Midi,
    Payment,
    PictureInPicture,
    PublickeyCredentialsCreate,
    PublickeyCredentialsGet,
    ScreenWakeLock,
    Serial,
    SpeakerSelection,
    SyncXhr,
    Usb,
    WebShare,
}

impl PolicyFeature {
    /// Every feature Mercury supports, in the order of the feature registry.
    pub const ALL: &'static [PolicyFeature] = &[
        Self::Accelerometer,
        Self::AmbientLightSensor,
        Self::Autoplay,
        Self::Bluetooth,
        Self::Camera,
        Self::ClipboardRead,
        Self::ClipboardWrite,
        Self::DisplayCapture,
        Self::DocumentDomain,
        Self::EncryptedMedia,
        Self::Fullscreen,
        Self::Gamepad,
        Self::Geolocation,
        Self::Gyroscope,
        Self::Hid,
        Self::LocalNetworkAccess,
        Self::Magnetometer,
        Self::Microphone,
        Self::Midi,
        Self::Payment,
        Self::PictureInPicture,
        Self::PublickeyCredentialsCreate,
        Self::PublickeyCredentialsGet,
        Self::ScreenWakeLock,
        Self::Serial,
        Self::SpeakerSelection,
        Self::SyncXhr,
        Self::Usb,
        Self::WebShare,
    ];

    /// The feature a policy token names, if Mercury supports it. Unknown
    /// tokens are ignored, as the specification requires.
    pub fn from_token(token: &str) -> Option<Self> {
        Some(match token.to_ascii_lowercase().as_str() {
            "accelerometer" => Self::Accelerometer,
            "ambient-light-sensor" => Self::AmbientLightSensor,
            "autoplay" => Self::Autoplay,
            "bluetooth" => Self::Bluetooth,
            "camera" => Self::Camera,
            "clipboard-read" => Self::ClipboardRead,
            "clipboard-write" => Self::ClipboardWrite,
            "display-capture" => Self::DisplayCapture,
            "document-domain" => Self::DocumentDomain,
            "encrypted-media" => Self::EncryptedMedia,
            "fullscreen" => Self::Fullscreen,
            "gamepad" => Self::Gamepad,
            "geolocation" => Self::Geolocation,
            "gyroscope" => Self::Gyroscope,
            "hid" => Self::Hid,
            "local-network-access" => Self::LocalNetworkAccess,
            "magnetometer" => Self::Magnetometer,
            "microphone" => Self::Microphone,
            "midi" => Self::Midi,
            "payment" => Self::Payment,
            "picture-in-picture" => Self::PictureInPicture,
            "publickey-credentials-create" => Self::PublickeyCredentialsCreate,
            "publickey-credentials-get" => Self::PublickeyCredentialsGet,
            "screen-wake-lock" => Self::ScreenWakeLock,
            "serial" => Self::Serial,
            "speaker-selection" => Self::SpeakerSelection,
            "sync-xhr" => Self::SyncXhr,
            "usb" => Self::Usb,
            "web-share" => Self::WebShare,
            _ => return None,
        })
    }

    /// The feature's token in headers and attributes.
    pub fn token(self) -> &'static str {
        match self {
            Self::Accelerometer => "accelerometer",
            Self::AmbientLightSensor => "ambient-light-sensor",
            Self::Autoplay => "autoplay",
            Self::Bluetooth => "bluetooth",
            Self::Camera => "camera",
            Self::ClipboardRead => "clipboard-read",
            Self::ClipboardWrite => "clipboard-write",
            Self::DisplayCapture => "display-capture",
            Self::DocumentDomain => "document-domain",
            Self::EncryptedMedia => "encrypted-media",
            Self::Fullscreen => "fullscreen",
            Self::Gamepad => "gamepad",
            Self::Geolocation => "geolocation",
            Self::Gyroscope => "gyroscope",
            Self::Hid => "hid",
            Self::LocalNetworkAccess => "local-network-access",
            Self::Magnetometer => "magnetometer",
            Self::Microphone => "microphone",
            Self::Midi => "midi",
            Self::Payment => "payment",
            Self::PictureInPicture => "picture-in-picture",
            Self::PublickeyCredentialsCreate => "publickey-credentials-create",
            Self::PublickeyCredentialsGet => "publickey-credentials-get",
            Self::ScreenWakeLock => "screen-wake-lock",
            Self::Serial => "serial",
            Self::SpeakerSelection => "speaker-selection",
            Self::SyncXhr => "sync-xhr",
            Self::Usb => "usb",
            Self::WebShare => "web-share",
        }
    }

    /// Whether the specification's default allowlist is `*` (true) or
    /// `'self'` (false).
    ///
    /// <https://github.com/w3c/webappsec-permissions-policy/blob/main/features.md>
    pub fn default_allowlist_is_all(self) -> bool {
        matches!(self, Self::DocumentDomain | Self::SyncXhr)
    }
}

/// The allowlist of one policy directive (Permissions Policy §4.7). Origins and
/// source expressions are kept as strings; servo-script matches them.
#[derive(Clone, Debug, Default, Deserialize, MallocSizeOf, PartialEq, Serialize)]
pub struct Allowlist {
    /// The special value `*`: every origin matches.
    pub all: bool,
    /// The serialized origin of the document that declared `'self'`.
    pub self_origin: Option<String>,
    /// The serialized origin of the iframe's target for `'src'`.
    pub src_origin: Option<String>,
    /// Source expressions (for example `https://*.example.com:8443`).
    pub expressions: Vec<String>,
}

impl Allowlist {
    /// The special value `*`.
    pub fn all() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }
}

/// A document's permissions policy (Permissions Policy §4.2).
#[derive(Clone, Debug, Default, Deserialize, MallocSizeOf, PartialEq, Serialize)]
pub struct PermissionsPolicy {
    /// Each supported feature's inherited state: whether it is enabled for
    /// this document's origin by its ancestors and container.
    pub inherited: FxHashMap<PolicyFeature, bool>,
    /// The declarations of this document's own `Permissions-Policy` header.
    pub declared: FxHashMap<PolicyFeature, Allowlist>,
    /// The inputs of §9.7 for a frame, kept on the child's policy until its
    /// response origin is known, so that a redirect can be re-resolved
    /// against the final origin (PERM-1, EC18).
    pub frame_resolution: Option<FrameResolution>,
}

/// The inputs of Permissions Policy §9.7 ("define an inherited policy for
/// feature in container at origin") for one frame.
#[derive(Clone, Debug, Default, Deserialize, MallocSizeOf, PartialEq, Serialize)]
pub struct FrameResolution {
    /// The parent document's origin, serialized.
    pub parent_origin: String,
    /// The parent document's inherited policy map.
    pub parent_inherited: FxHashMap<PolicyFeature, bool>,
    /// The parent document's `Permissions-Policy` header declarations.
    pub parent_declared: FxHashMap<PolicyFeature, Allowlist>,
    /// The iframe's `allow`/`allowfullscreen` container policy.
    pub container: FxHashMap<PolicyFeature, Allowlist>,
}

impl PermissionsPolicy {
    /// The enabled state of `feature` for `origin` (Permissions Policy §9.10,
    /// "is feature enabled in document for origin").
    ///
    /// `origin` is `None` for an opaque origin. `matches_allowlist` decides
    /// whether an allowlist matches an origin; it is a parameter because the
    /// matching needs the URL crate, which lives in servo-script.
    pub fn is_feature_enabled<O: ?Sized>(
        &self,
        feature: PolicyFeature,
        origin: Option<&O>,
        matches_allowlist: impl Fn(&Allowlist, &O) -> bool,
    ) -> bool {
        if !self.inherited.get(&feature).copied().unwrap_or(true) {
            return false;
        }
        match (self.declared.get(&feature), origin) {
            (Some(allowlist), Some(origin)) => matches_allowlist(allowlist, origin),
            // An opaque origin: only the special value `*` can match.
            (Some(allowlist), None) => allowlist.all,
            (None, _) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy_with(
        feature: PolicyFeature,
        inherited: Option<bool>,
        allowlist: Option<Allowlist>,
    ) -> PermissionsPolicy {
        let mut inherited_map = FxHashMap::default();
        if let Some(value) = inherited {
            inherited_map.insert(feature, value);
        }
        let mut declared = FxHashMap::default();
        if let Some(allowlist) = allowlist {
            declared.insert(feature, allowlist);
        }
        PermissionsPolicy {
            inherited: inherited_map,
            declared,
            ..Default::default()
        }
    }

    #[test]
    fn every_feature_round_trips_through_its_token() {
        for feature in PolicyFeature::ALL {
            assert_eq!(PolicyFeature::from_token(feature.token()), Some(*feature));
        }
        assert_eq!(PolicyFeature::from_token("xr-spatial-tracking"), None);
        assert_eq!(
            PolicyFeature::from_token("CAMERA"),
            Some(PolicyFeature::Camera)
        );
    }

    #[test]
    fn default_allowlists_are_the_registry_s() {
        assert!(PolicyFeature::SyncXhr.default_allowlist_is_all());
        assert!(PolicyFeature::DocumentDomain.default_allowlist_is_all());
        assert!(!PolicyFeature::Camera.default_allowlist_is_all());
        assert!(!PolicyFeature::Geolocation.default_allowlist_is_all());
    }

    #[test]
    fn an_opaque_origin_matches_only_the_special_value() {
        let policy = policy_with(PolicyFeature::Camera, None, None);
        assert!(policy.is_feature_enabled::<str>(PolicyFeature::Camera, None, |_, _| false));
        let policy = policy_with(PolicyFeature::Camera, None, Some(Allowlist::default()));
        assert!(!policy.is_feature_enabled::<str>(PolicyFeature::Camera, None, |_, _| false));
        let policy = policy_with(PolicyFeature::Camera, None, Some(Allowlist::all()));
        assert!(policy.is_feature_enabled::<str>(PolicyFeature::Camera, None, |_, _| false));
    }

    #[test]
    fn a_disabled_inherited_policy_wins_over_a_declaration() {
        let policy = policy_with(PolicyFeature::Camera, Some(false), Some(Allowlist::all()));
        assert!(!policy.is_feature_enabled(
            PolicyFeature::Camera,
            Some("https://a.example"),
            |_, _| true
        ));
    }
}
