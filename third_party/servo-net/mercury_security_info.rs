// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: the TLS facts of a main-frame document, sent to the embedder (EC26, net-2 lane). A new Mercury
// file, written from the net-2 spec; nothing in it is copied from Servo or another project. The hook is one
// line in `fetch/methods.rs` beside `send_security_info_to_devtools`; `MERCURY.md` lists it.

//! The padlock facts of a main-frame document.
//!
//! Servo 0.8 builds `TlsSecurityInfo` for the devtools and keeps it on the response, but the embedder
//! never sees it. [`notify_main_frame_security_info`] converts it to the small serde type
//! `MainFrameTlsInfo` of `servo-embedder-traits` and sends `NetMsg::SecurityInfo` through the net lane's
//! channel. It sends one message per main-frame document response that has TLS information: never for a
//! subresource, a nested frame, a redirect hop or a plain-http document, and never for a request that has
//! no web view. The certificate bytes go to the browser process only, never to a log (`Debug` of the
//! message hides them).

use embedder_traits::{MainFrameTlsInfo, MercuryEmbedderMsg, NetMsg};
use net_traits::request::Request;
use net_traits::response::Response;

use crate::embedder::NetToEmbedderMsg;
use crate::fetch::methods::FetchContext;
use crate::mercury_rewrite::is_top_level_document;

/// Sends the TLS facts of `response` to the embedder if it is a main-frame document response.
pub(crate) fn notify_main_frame_security_info(
    request: &Request,
    context: &FetchContext,
    response: &Response,
) {
    let Some(webview_id) = request.target_webview_id else {
        return;
    };
    if !is_top_level_document(request) {
        return;
    }
    let response = response.actual_response();
    // A network error has no status and no TLS information; a redirect hop has no document of its own
    // to show a padlock for.
    let Some(status) = response.status.try_code() else {
        return;
    };
    if status.is_redirection() {
        return;
    }
    let Some(tls) = &response.tls_security_info else {
        return;
    };
    let Some(url) = response.url().cloned() else {
        return;
    };
    let info = MainFrameTlsInfo {
        // The inner rustls values: `TLS13`, `TLS13_AES_256_GCM_SHA384`, `X25519`.
        protocol_version: tls.protocol_version.as_ref().map(|version| format!("{:?}", version.0)),
        cipher_suite: tls.cipher_suite.as_ref().map(|suite| format!("{:?}", suite.0)),
        key_exchange_group: tls.kea_group_name.as_ref().map(|group| format!("{:?}", group.0)),
        alpn_protocol: tls.alpn_protocol.clone(),
        hsts: tls.hsts,
        certificate_chain_der: tls.certificate_chain_der.clone(),
    };
    context.state.embedder_proxy.send(NetToEmbedderMsg::Mercury(
        Some(webview_id),
        MercuryEmbedderMsg::Net(NetMsg::SecurityInfo {
            url,
            info: Box::new(info),
        }),
    ));
}
