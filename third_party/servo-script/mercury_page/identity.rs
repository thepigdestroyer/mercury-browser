/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the page lane's document identity. Read after the window proxy is set up (H4).

use embedder_traits::{EmbedderMsg, MAX_ORIGIN_BYTES, MercuryEmbedderMsg, PageMsg, RequesterInfo};
use servo_url::ImmutableOrigin;
use servo_url::origin::DomainComparable;

use crate::dom::document::Document;

/// The ASCII serialisation of `origin`, or `"null"` when it is opaque or longer than
/// [`MAX_ORIGIN_BYTES`].
pub(crate) fn origin_string(origin: &ImmutableOrigin) -> String {
    let serialised = origin.ascii_serialization();
    if serialised.len() > MAX_ORIGIN_BYTES {
        return "null".to_owned();
    }
    serialised.into_owned()
}

/// The identity of `document`, read after its window proxy is set up.
pub(crate) fn requester_info(document: &Document) -> RequesterInfo {
    let window = document.window();
    let window_proxy = window.window_proxy();
    let top_level_origin = window_proxy
        .top()
        .document()
        .map(|top| origin_string(&top.origin().immutable()))
        .unwrap_or_else(|| "null".to_owned());

    RequesterInfo {
        pipeline_id: document.window().pipeline_id(),
        browsing_context_id: window_proxy.browsing_context_id(),
        origin: origin_string(&document.origin().immutable()),
        top_level_origin,
        is_top_level: window.is_top_level(),
    }
}

/// Sends the identity of `document` to the embedder, once per document.
pub(crate) fn announce(document: &Document) {
    let identity = requester_info(document);
    document.send_to_embedder(EmbedderMsg::Mercury(
        Some(document.window().webview_id()),
        MercuryEmbedderMsg::Page(PageMsg::DocumentIdentity(identity)),
    ));
}

#[cfg(test)]
mod tests {
    use servo_base::id::{PipelineNamespace, PipelineNamespaceId};
    use servo_url::{ImmutableOrigin, ServoUrl};

    use super::*;

    fn origin_of(input: &str) -> ImmutableOrigin {
        ServoUrl::parse(input).unwrap().origin()
    }

    #[test]
    fn origin_string_is_null_for_opaque() {
        PipelineNamespace::install(PipelineNamespaceId(1));
        assert_eq!(origin_string(&ImmutableOrigin::new_opaque()), "null");
    }

    #[test]
    fn origin_string_is_ascii_serialisation() {
        assert_eq!(
            origin_string(&origin_of("https://example.com:8443/path")),
            "https://example.com:8443"
        );
    }

    #[test]
    fn origin_string_is_capped() {
        let host = "a".repeat(3 * 1024);
        let origin = origin_of(&format!("https://{host}.example/"));
        assert_eq!(origin_string(&origin), "null");
    }
}
