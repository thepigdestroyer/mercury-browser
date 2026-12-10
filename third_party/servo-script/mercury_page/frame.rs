/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the frame gate for powerful features (lane ENG-FG, EF16). One file per concern;
// Mercury-only.

use servo_url::MutableOrigin;

use crate::dom::document::Document;

/// Whether a document with `origin` may use a feature whose default allowlist is `'self'`,
/// the Permissions Policy default of geolocation, camera, microphone and the clipboard: the
/// top-level document and documents same origin with it.
///
/// `top_level_origin` is the origin of the top-level document, or `None` when that document
/// is not in this process (site isolation): then nothing can be shown to be same origin with
/// it, and the answer is no.
pub(crate) fn permits_self_allowlist(
    origin: &MutableOrigin,
    top_level_origin: Option<&MutableOrigin>,
) -> bool {
    top_level_origin.is_some_and(|top_level_origin| origin.same_origin(top_level_origin))
}

/// [`permits_self_allowlist`] for `document`, read from its window.
///
/// <https://html.spec.whatwg.org/multipage/#allowed-to-use>
pub(crate) fn document_permits_self_allowlist(document: &Document) -> bool {
    // The top-level document is not in this process: it cannot be shown to be same origin
    // with this one, so the answer is no (the same rule as for the camera and the microphone).
    let Some(top_level) = document.window().top_level_document_if_local() else {
        return false;
    };
    permits_self_allowlist(&document.origin(), Some(&top_level.origin()))
}

#[cfg(test)]
mod tests {
    use servo_url::{ImmutableOrigin, ServoUrl};

    use super::*;

    fn origin_of(input: &str) -> MutableOrigin {
        MutableOrigin::new(ServoUrl::parse(input).unwrap().origin())
    }

    #[test]
    fn only_the_top_level_document_and_same_origin_frames_may_use_self_features() {
        let page = origin_of("https://example.com/page");
        let same = origin_of("https://example.com:443/other");
        let other = origin_of("https://advert.example/");

        assert!(permits_self_allowlist(&page, Some(&page)));
        assert!(permits_self_allowlist(&same, Some(&page)));
        assert!(!permits_self_allowlist(&other, Some(&page)));
    }

    #[test]
    fn a_frame_whose_top_level_document_is_not_local_may_not_use_self_features() {
        let page = origin_of("https://example.com/");
        let same = origin_of("https://example.com/");
        assert!(!permits_self_allowlist(&same, None));
        assert!(!permits_self_allowlist(&page, None));
    }

    #[test]
    fn a_frame_with_an_opaque_origin_may_not_use_self_features() {
        let page = origin_of("https://example.com/");
        let opaque = MutableOrigin::new(ImmutableOrigin::new_opaque());
        assert!(!permits_self_allowlist(&opaque, Some(&page)));
        // Opaque origins are only equal to themselves.
        assert!(permits_self_allowlist(&opaque, Some(&opaque.clone())));
    }
}
