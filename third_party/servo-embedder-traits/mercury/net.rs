/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the net lane. Add variants (and the payload types they need) here
// only, never in another lane's file or in a shared enum.

use std::fmt;

use content_security_policy::Destination;
use serde::{Deserialize, Serialize};
use servo_url::ServoUrl;
use strum::IntoStaticStr;

/// Messages from the engine to Mercury for the `net` lane (network policy, cookies, privacy).
///
/// Messages that come from the network thread rather than from script or the constellation reach the
/// embedder as `NetToEmbedderMsg::Mercury` in `servo-net`, which carries a [`MercuryEmbedderMsg`] and
/// ends in the same delivery function as the other lanes' messages.
///
/// `Debug` prints only the variant name, never a payload.
///
/// [`MercuryEmbedderMsg`]: crate::MercuryEmbedderMsg
#[derive(Deserialize, IntoStaticStr, Serialize)]
pub enum NetMsg {
    /// A request was blocked as mixed content: a secure page asked for something that is not
    /// potentially trustworthy, and the user has not allowed mixed content on the page's site (EC17).
    /// Sent once for each blocked request, naming the web view the request belongs to when it has one.
    MixedContentBlocked {
        /// The URL of the blocked request (of the request, not of a response that was blocked after
        /// it was answered).
        url: ServoUrl,
        /// What the blocked request was for (script, image, fetch and so on).
        destination: Destination,
    },
    /// The TLS facts of the answer to a main-frame document request that had them (EC26): the padlock
    /// and the site information read them. Sent once per top-level document response with TLS
    /// information and a web view, never for a subresource, a nested frame or a redirect hop.
    SecurityInfo {
        /// The URL of the response (the final URL, after any redirect).
        url: ServoUrl,
        /// The facts; boxed to keep this message, and the embedder message that carries it, small.
        info: Box<MainFrameTlsInfo>,
    },
}

/// The TLS facts of a main-frame document, for the padlock and the site information (EC26).
///
/// This is `servo-net-traits`' `TlsSecurityInfo` reduced to what the browser process needs:
/// `servo-embedder-traits` does not depend on `servo-net-traits`, so the network thread converts it.
/// The certificate chain is the server's, DER, leaf first.
///
/// `Debug` prints no certificate byte and neither do the log lines that use it; the message itself
/// (`NetMsg`) prints only its variant name.
#[derive(Clone, Deserialize, Serialize)]
pub struct MainFrameTlsInfo {
    /// The negotiated TLS protocol version, as the engine names it ("TLS 1.3").
    pub protocol_version: Option<String>,
    /// The negotiated cipher suite.
    pub cipher_suite: Option<String>,
    /// The negotiated key exchange group.
    pub key_exchange_group: Option<String>,
    /// The negotiated ALPN protocol ("h2", "http/1.1").
    pub alpn_protocol: Option<String>,
    /// Whether the host was reached through an HSTS upgrade.
    pub hsts: bool,
    /// The server certificate chain, DER, leaf first.
    pub certificate_chain_der: Vec<Vec<u8>>,
}

impl fmt::Debug for MainFrameTlsInfo {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        // Never the bytes: their lengths say as much as a log may.
        let lengths: Vec<usize> = self
            .certificate_chain_der
            .iter()
            .map(|certificate| certificate.len())
            .collect();
        formatter
            .debug_struct("MainFrameTlsInfo")
            .field("protocol_version", &self.protocol_version)
            .field("cipher_suite", &self.cipher_suite)
            .field("key_exchange_group", &self.key_exchange_group)
            .field("alpn_protocol", &self.alpn_protocol)
            .field("hsts", &self.hsts)
            .field("certificate_chain_der", &lengths)
            .finish()
    }
}

impl fmt::Debug for NetMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

/// How the embedder changes a request before it goes on: the payload of
/// `WebResourceResponseMsg::Rewrite` (EC37).
///
/// The network thread applies it with the rules of `servo-net/mercury_rewrite.rs` (the scheme must stay,
/// the origin must stay unless the request is a top-level navigation, only `http` and `https`, no
/// credential, cookie or connection headers, bounded sizes) and refuses the whole rewrite, leaving the
/// request as it was, when any part breaks a rule. An empty rewrite changes nothing.
///
/// `Debug` shows only which parts are set, never a URL or a header value.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct WebResourceRewrite {
    /// The new URL of the request's current hop. Must keep the scheme and, unless the request is a
    /// top-level navigation, the origin.
    pub url: Option<ServoUrl>,
    /// Headers to set (replacing any value the request has), as (name, value).
    pub set_headers: Vec<(String, String)>,
    /// Names of headers to remove. Removals are done before the headers are set.
    pub remove_headers: Vec<String>,
}

impl fmt::Debug for WebResourceRewrite {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter
            .debug_struct("WebResourceRewrite")
            .field("url", &self.url.as_ref().map(|_| "<set>"))
            .field("set_headers", &self.set_headers.len())
            .field("remove_headers", &self.remove_headers.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_content_message_debug_is_the_variant_name_only() {
        let message = NetMsg::MixedContentBlocked {
            url: ServoUrl::parse("http://insecure.example/script.js?token=secret").unwrap(),
            destination: Destination::Script,
        };
        assert_eq!(format!("{message:?}"), "MixedContentBlocked");
        let wrapped = crate::MercuryEmbedderMsg::Net(Box::new(message));
        assert_eq!(format!("{wrapped:?}"), "Net::MixedContentBlocked");
    }

    #[test]
    fn mixed_content_message_is_send_and_static() {
        fn assert_send_static<T: Send + 'static>() {}
        assert_send_static::<NetMsg>();
        assert_send_static::<WebResourceRewrite>();
    }

    #[test]
    fn an_empty_rewrite_is_the_default_and_sets_nothing() {
        let rewrite = WebResourceRewrite::default();
        assert!(rewrite.url.is_none());
        assert!(rewrite.set_headers.is_empty());
        assert!(rewrite.remove_headers.is_empty());
    }

    #[test]
    fn rewrite_debug_shows_no_url_and_no_header_value() {
        let rewrite = WebResourceRewrite {
            url: Some(ServoUrl::parse("https://a.example/?session=hunter2").unwrap()),
            set_headers: vec![("X-Token".to_owned(), "hunter2".to_owned())],
            remove_headers: vec!["X-Other".to_owned()],
        };
        let printed = format!("{rewrite:?}");
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(!printed.contains("a.example"), "{printed}");
        assert!(!printed.contains("X-Token"), "{printed}");
        assert!(printed.contains("set_headers: 1"), "{printed}");
        assert!(printed.contains("remove_headers: 1"), "{printed}");
    }

    #[test]
    fn the_security_info_debug_shows_no_certificate_bytes() {
        let info = MainFrameTlsInfo {
            protocol_version: Some("TLS 1.3".to_owned()),
            cipher_suite: Some("TLS13_AES_256_GCM_SHA384".to_owned()),
            key_exchange_group: Some("X25519".to_owned()),
            alpn_protocol: Some("h2".to_owned()),
            hsts: true,
            // Bytes that are recognisable when printed as numbers.
            certificate_chain_der: vec![vec![222, 173, 190, 239], vec![222, 173]],
        };
        let printed = format!("{info:?}");
        assert!(!printed.contains("222"), "{printed}");
        assert!(!printed.contains("173"), "{printed}");
        assert!(!printed.contains("190"), "{printed}");
        assert!(printed.contains("TLS 1.3"), "{printed}");
        assert!(printed.contains("[4, 2]"), "the lengths are shown: {printed}");
        // The message around it shows only its variant name, not even that.
        let message = NetMsg::SecurityInfo {
            url: ServoUrl::parse("https://a.example/private?token=hunter2").unwrap(),
            info: Box::new(info),
        };
        let printed = format!("{message:?}");
        assert_eq!(printed, "SecurityInfo");
    }

    #[test]
    fn the_net_message_did_not_make_the_wrapper_large() {
        // `EmbedderMsg` and `NetToEmbedderMsg` carry `(Option<WebViewId>, MercuryEmbedderMsg)`.
        // `Option<WebViewId>` is 12 bytes, padded to 16 for the message's 8-byte alignment, and
        // `MercuryEmbedderMsg` is 24: an 8-byte discriminant plus a 16-byte lane payload. A lane
        // enum's payload is 16 whenever a variant carries an 8-byte value behind its own
        // discriminant (the text lane's `InputState(Box<_>)`/`InputCleared(u64)`, this file's URL
        // pointer and destination), so the pair is 40 and boxing one net field would not shrink
        // it. What matters for the channel is `EmbedderMsg` itself, pinned in `mercury/mod.rs`.
        #[cfg(target_pointer_width = "64")]
        {
            let size = std::mem::size_of::<(
                Option<servo_base::id::WebViewId>,
                crate::MercuryEmbedderMsg,
            )>();
            assert!(size <= 40, "{size} bytes");
        }
    }
}
