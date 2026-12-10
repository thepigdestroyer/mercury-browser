// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: the TLS facts of a main-frame document to the embedder (EC26). New file; the only hook is
// the one call in `fetch/methods.rs` beside the devtools security info. `MERCURY.md` lists it.

//! The TLS facts of a main-frame document, for the padlock and the site information (EC26).
//!
//! Servo already builds a [`TlsSecurityInfo`] for every response that went over TLS
//! (`http_loader.rs`, from the rustls handshake) and sends it to devtools. The browser process has no
//! way to read it, so the padlock could not say anything about the connection of the page.
//! [`notify_main_frame_security_info`] sends it to the embedder as
//! `NetMsg::SecurityInfo { url, info }` (`servo-embedder-traits/mercury/net.rs`), converted to
//! [`MainFrameTlsInfo`] because the embedder-traits crate does not depend on this one.
//!
//! Exactly one message per top-level document response, and only when all of these hold: the request
//! has a web view (a worker's request has none), it is a top-level document ([`is_top_level_document`]:
//! a document request that is not in a nested browsing context), the response is not a redirect hop
//! (a manual redirect of a navigation returns its 3xx response here) and it carries TLS information.
//! A subresource, a frame and an `http` page send nothing.
//!
//! The certificate chain travels to the browser process only. It is never logged: the message's
//! `Debug` is the variant name, and [`MainFrameTlsInfo`]'s prints certificate lengths.
//!
//! Design reference (no code copied): Chromium's `SecurityStyleExplanations` / padlock model and
//! Firefox's `nsISSLStatus` carry the same facts to their browser processes.
//!
//! Drop with the hook in `fetch/methods.rs` if Servo sends TLS facts to the embedder itself.

use embedder_traits::{MainFrameTlsInfo, MercuryEmbedderMsg, NetMsg};
use net_traits::request::Request;
use net_traits::response::Response;

use crate::embedder::NetToEmbedderMsg;
use crate::fetch::methods::FetchContext;
use crate::mercury_rewrite::is_top_level_document;

/// Tell the embedder the TLS facts of the answer to `request`, a main-frame document, when there are
/// any. See the module documentation for the exact conditions; nothing is sent otherwise.
pub(crate) fn notify_main_frame_security_info(
    request: &Request,
    context: &FetchContext,
    response: &Response,
) {
    let Some(webview) = request.target_webview_id else {
        return;
    };
    if !is_top_level_document(request) {
        return;
    }
    let actual_response = response.actual_response();
    // A redirect hop is not the document: its 3xx answer has TLS facts of its own.
    if actual_response
        .status
        .try_code()
        .is_some_and(|code| code.is_redirection())
    {
        return;
    }
    let Ok(metadata) = response.metadata() else {
        return;
    };
    let Some(tls) = metadata.metadata().tls_security_info.as_ref() else {
        return;
    };
    let url = actual_response
        .url()
        .cloned()
        .unwrap_or_else(|| request.current_url());
    let info = MainFrameTlsInfo {
        // The engine's newtypes print their names ("TLS 1.3", "X25519"), not their numbers.
        protocol_version: tls.protocol_version.as_ref().map(|value| format!("{value:?}")),
        cipher_suite: tls.cipher_suite.as_ref().map(|value| format!("{value:?}")),
        key_exchange_group: tls.kea_group_name.as_ref().map(|value| format!("{value:?}")),
        alpn_protocol: tls.alpn_protocol.clone(),
        hsts: tls.hsts,
        certificate_chain_der: tls.certificate_chain_der.clone(),
    };
    context
        .state
        .embedder_proxy
        .send(NetToEmbedderMsg::Mercury(
            Some(webview),
            MercuryEmbedderMsg::Net(Box::new(NetMsg::SecurityInfo {
                url,
                info: Box::new(info),
            })),
        ));
}
