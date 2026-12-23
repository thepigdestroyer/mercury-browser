/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the page lane's main-document response.

use embedder_traits::{
    EmbedderMsg, MAX_STATUS_TEXT_BYTES, MainDocumentResponse, MercuryEmbedderMsg, PageMsg,
    allow_listed_headers,
};
use http::HeaderMap;
use net_traits::Metadata;
use net_traits::http_status::HttpStatus;
use servo_base::id::PipelineId;
use servo_url::ServoUrl;

use crate::dom::document::Document;

/// The response of the main document: final URL without user-info, status, and the
/// allow-listed headers.
pub(crate) fn build(
    pipeline_id: PipelineId,
    url: &ServoUrl,
    status: &HttpStatus,
    headers: Option<&HeaderMap>,
) -> MainDocumentResponse {
    let mut url = url.clone();
    let _ = url.set_username("");
    let _ = url.set_password(None);

    let status_text = String::from_utf8_lossy(status.message());
    let status_text = truncate_at_char_boundary(&status_text, MAX_STATUS_TEXT_BYTES);

    let headers: Vec<(&str, &str)> = headers
        .into_iter()
        .flat_map(|headers| headers.iter())
        .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
        .collect();
    let headers = allow_listed_headers(headers);
    let content_type = headers
        .iter()
        .find(|(name, _)| name == "content-type")
        .map(|(_, value)| value.clone());

    MainDocumentResponse {
        pipeline_id,
        url: url.into_string(),
        status: status.raw_code(),
        status_text,
        content_type,
        headers,
    }
}

fn truncate_at_char_boundary(value: &str, max_bytes: usize) -> String {
    let mut end = value.len().min(max_bytes);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

/// Sends the main-document response of `document` to the embedder, once per document.
pub(crate) fn announce(document: &Document, metadata: &Metadata) {
    let response = build(
        document.pipeline_id(),
        &metadata.final_url,
        &metadata.status,
        metadata.headers.as_deref(),
    );
    document.send_to_embedder(EmbedderMsg::Mercury(
        Some(document.webview_id()),
        MercuryEmbedderMsg::Page(PageMsg::MainDocumentResponse(response)),
    ));
}

#[cfg(test)]
mod tests {
    use http::HeaderValue;
    use http::header::{CONTENT_TYPE, SET_COOKIE};
    use servo_base::id::{PipelineId, PipelineNamespace, PipelineNamespaceId};

    use super::*;

    fn url(input: &str) -> ServoUrl {
        ServoUrl::parse(input).unwrap()
    }

    fn test_pipeline_id() -> PipelineId {
        PipelineNamespace::install(PipelineNamespaceId(1));
        PipelineId::new()
    }

    #[test]
    fn response_build_strips_user_info_and_set_cookie() {
        let mut headers = HeaderMap::new();
        headers.insert(SET_COOKIE, HeaderValue::from_static("session=secret"));
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );

        let response = build(
            test_pipeline_id(),
            &url("https://u:p@h.example/x?y"),
            &HttpStatus::new_raw(200, b"OK".to_vec()),
            Some(&headers),
        );

        assert_eq!(response.url, "https://h.example/x?y");
        assert!(
            response
                .headers
                .iter()
                .all(|(name, _)| name != "set-cookie")
        );
        assert_eq!(
            response.content_type.as_deref(),
            Some("text/html; charset=utf-8")
        );
    }

    #[test]
    fn response_build_reports_a_404() {
        let response = build(
            test_pipeline_id(),
            &url("https://h.example/missing"),
            &HttpStatus::new_raw(404, b"Not Found".to_vec()),
            None,
        );

        assert_eq!(response.status, 404);
        assert_eq!(response.status_text, "Not Found");
        assert_eq!(response.content_type, None);
        assert!(response.headers.is_empty());
    }

    #[test]
    fn response_status_text_is_capped() {
        let response = build(
            test_pipeline_id(),
            &url("https://h.example/"),
            &HttpStatus::new_raw(500, vec![b'x'; 300]),
            None,
        );

        assert_eq!(response.status_text.len(), MAX_STATUS_TEXT_BYTES);
    }
}
