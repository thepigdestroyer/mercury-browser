/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the page lane's document identity. Read after the window proxy is set up (H4).

use embedder_traits::{EmbedderMsg, MAX_ORIGIN_BYTES, MercuryEmbedderMsg, PageMsg, RequesterInfo};
use servo_url::origin::DomainComparable;
use servo_url::{ImmutableOrigin, ServoUrl};

use crate::dom::document::Document;

/// The top-level origin to report: the top-level document's when this script thread has it,
/// else the last entry of the internal ancestor origin objects list (the top-level browsing
/// context's origin, known even when it lives in another script thread), else the top-level
/// creation URL's origin.
///
/// This mirrors `Document::determine_the_network_partition_key` (`document.rs`). The window
/// proxy's `top().document()` must not be used instead: it resolves only the currently active
/// document, which the commit path updates after H4, so it names the previous document for an
/// existing browsing context and is `None` for a cross-origin (cross-thread) ancestor.
fn pick_top_level_origin(
    local_top_level: Option<ImmutableOrigin>,
    ancestor_origins: Option<&[ImmutableOrigin]>,
    top_level_creation_url: Option<&ServoUrl>,
) -> Option<ImmutableOrigin> {
    local_top_level
        .or_else(|| ancestor_origins.and_then(|ancestors| ancestors.last().cloned()))
        .or_else(|| top_level_creation_url.map(|url| url.origin()))
}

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
    let local_top_level = window
        .top_level_document_if_local()
        .map(|top_level| top_level.origin().immutable().clone());
    let ancestor_origins = document.internal_ancestor_origin_objects_list();
    let top_level_creation_url = window.as_global_scope().top_level_creation_url();
    let top_level_origin = pick_top_level_origin(
        local_top_level,
        ancestor_origins.as_deref(),
        top_level_creation_url.as_ref(),
    )
    .map(|origin| origin_string(&origin))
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

    #[test]
    fn top_level_origin_is_null_without_a_local_top_or_ancestors() {
        assert_eq!(pick_top_level_origin(None, None, None), None);
    }

    #[test]
    fn cross_thread_ancestor_falls_back_to_the_ancestor_origins() {
        // A nested frame whose top-level context lives in another script thread: no local
        // top-level document, but the ancestor list ends with the top-level origin.
        let parent = origin_of("https://parent.example/");
        let top = origin_of("https://top.example/");
        let ancestors = [parent, top.clone()];
        assert_eq!(
            pick_top_level_origin(None, Some(&ancestors), None),
            Some(top)
        );
    }

    #[test]
    fn cross_thread_ancestor_falls_back_to_the_creation_url_last() {
        // The ancestor list is filled while the document is parsed, which is after H4: the
        // top-level creation URL is the last resort, as in `document.rs`.
        let top = ServoUrl::parse("https://top.example/start").unwrap();
        assert_eq!(
            pick_top_level_origin(None, None, Some(&top)),
            Some(origin_of("https://top.example/"))
        );
    }

    #[test]
    fn existing_browsing_context_prefers_its_current_top_document() {
        // An existing browsing context reports the top document this thread has now, never the
        // stale origin the ancestor list or the creation URL was built from.
        let stale = origin_of("https://previous.example/");
        let current = origin_of("https://current.example/");
        let creation = ServoUrl::parse("https://creation.example/").unwrap();
        assert_eq!(
            pick_top_level_origin(Some(current.clone()), Some(&[stale]), Some(&creation)),
            Some(current)
        );
    }
}
