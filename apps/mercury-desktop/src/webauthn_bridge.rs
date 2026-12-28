// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Browser-backed WebAuthn DOM bridge (`navigator.credentials.create` / `get` and
//! `PublicKeyCredential`) connecting live web pages to Mercury's desktop passkey service
//! (`crate::passkeys`, backed by macOS Keychain + Touch ID / login password).
//!
//! Security model:
//! - Only injected into secure contexts (`https://`, `http://localhost`, `http://127.0.0.1`).
//! - The browser process **never** trusts any page-supplied origin: it derives the authoritative
//!   origin and effective host from the tab's `BrowserState::url()`, and validates that the
//!   requested `rpId` is equal to or a registrable suffix of that host before invoking
//!   `crate::passkeys`.
//! - Responses are delivered back to the exact pending Promise id inside the page.

use serde::{Deserialize, Serialize};
use url::{Host, Url};

/// Maximum queued WebAuthn requests drained in one poll cycle.
const MAX_REQUESTS_PER_POLL: usize = 4;

/// A serialized WebAuthn request pulled from a page's bridge queue.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub(crate) enum WebAuthnBridgeRequest {
    Create {
        id: u64,
        rp_id: Option<String>,
        user_id_b64: String,
        user_name: String,
        user_display_name: String,
        challenge_b64: String,
    },
    Get {
        id: u64,
        rp_id: Option<String>,
        challenge_b64: String,
        #[serde(default)]
        allow_ids_b64: Vec<String>,
    },
}

/// Serialized response returned to resolve or reject the page's Promise.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub(crate) enum WebAuthnBridgeResponse {
    Created {
        id: u64,
        credential_id_b64: String,
        raw_id_b64: String,
        client_data_json_b64: String,
        attestation_object_b64: String,
    },
    Asserted {
        id: u64,
        credential_id_b64: String,
        raw_id_b64: String,
        client_data_json_b64: String,
        authenticator_data_b64: String,
        signature_b64: String,
        user_handle_b64: Option<String>,
    },
    Error {
        id: u64,
        name: String,
        message: String,
    },
}

/// Returns whether `raw_url` is a secure context eligible for WebAuthn.
pub(crate) fn is_secure_webauthn_url(raw_url: &str) -> bool {
    let Ok(url) = Url::parse(raw_url) else {
        return false;
    };
    match url.scheme() {
        "https" => url.host().is_some(),
        "http" => match url.host() {
            Some(Host::Domain(h)) => {
                h.eq_ignore_ascii_case("localhost") || h.ends_with(".localhost")
            }
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

/// Extracts the authoritative WebAuthn `(origin, effective_rp_id)` from the browser's URL and
/// validates any optional `requested_rp_id` per W3C WebAuthn §5.4.1 / §7.1.
pub(crate) fn resolve_origin_and_rp_id(
    authoritative_url: &str,
    requested_rp_id: Option<&str>,
) -> Result<(String, String), (&'static str, String)> {
    if !is_secure_webauthn_url(authoritative_url) {
        return Err((
            "SecurityError",
            "WebAuthn requires a secure context (HTTPS or localhost).".to_owned(),
        ));
    }
    let url = Url::parse(authoritative_url)
        .map_err(|e| ("SecurityError", format!("invalid page URL: {e}")))?;
    let origin = url.origin().ascii_serialization();
    let host = url
        .host_str()
        .ok_or(("SecurityError", "page URL has no host".to_owned()))?
        .trim_end_matches('.')
        .to_ascii_lowercase();

    let rp_id = match requested_rp_id.map(str::trim).filter(|s| !s.is_empty()) {
        None => host,
        Some(requested) => {
            let rp = requested.trim_end_matches('.').to_ascii_lowercase();
            if !rp_id_matches_host(&rp, &host) {
                return Err((
                    "SecurityError",
                    format!("RP ID '{rp}' is not a valid domain suffix of '{host}'."),
                ));
            }
            rp
        }
    };
    Ok((origin, rp_id))
}

/// Checks whether `rp_id` is equal to `host` or a registrable domain suffix of `host`.
fn rp_id_matches_host(rp_id: &str, host: &str) -> bool {
    if rp_id == host {
        return true;
    }
    // IP literals cannot use suffix matching.
    if host.parse::<std::net::IpAddr>().is_ok() || rp_id.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    // Must contain at least one dot (never allow bare TLDs like "com" as RP ID).
    if !rp_id.contains('.') {
        return false;
    }
    host.len() > rp_id.len()
        && host.ends_with(rp_id)
        && host.as_bytes()[host.len() - rp_id.len() - 1] == b'.'
}

/// Processes one WebAuthn bridge request using the browser-authoritative tab URL and
/// `crate::passkeys`.
pub(crate) fn handle_request(
    authoritative_url: &str,
    request: WebAuthnBridgeRequest,
) -> WebAuthnBridgeResponse {
    match request {
        WebAuthnBridgeRequest::Create {
            id,
            rp_id,
            user_id_b64,
            user_name,
            user_display_name,
            challenge_b64,
        } => {
            let (origin, effective_rp) =
                match resolve_origin_and_rp_id(authoritative_url, rp_id.as_deref()) {
                    Ok(pair) => pair,
                    Err((name, message)) => {
                        return WebAuthnBridgeResponse::Error {
                            id,
                            name: name.to_owned(),
                            message,
                        };
                    }
                };
            let Some(user_id) = decode_b64url(&user_id_b64) else {
                return WebAuthnBridgeResponse::Error {
                    id,
                    name: "TypeError".to_owned(),
                    message: "invalid user.id encoding".to_owned(),
                };
            };
            let Some(challenge) = decode_b64url(&challenge_b64) else {
                return WebAuthnBridgeResponse::Error {
                    id,
                    name: "TypeError".to_owned(),
                    message: "invalid challenge encoding".to_owned(),
                };
            };
            match crate::passkeys::create_passkey(
                &effective_rp,
                &origin,
                &user_id,
                &user_name,
                &user_display_name,
                &challenge,
            ) {
                Ok(created) => {
                    let cred_b64 = encode_b64url(&created.credential_id);
                    WebAuthnBridgeResponse::Created {
                        id,
                        credential_id_b64: cred_b64.clone(),
                        raw_id_b64: cred_b64,
                        client_data_json_b64: encode_b64url(created.client_data_json.as_bytes()),
                        attestation_object_b64: encode_b64url(&created.attestation_object),
                    }
                }
                Err(message) => WebAuthnBridgeResponse::Error {
                    id,
                    name: "NotAllowedError".to_owned(),
                    message,
                },
            }
        }
        WebAuthnBridgeRequest::Get {
            id,
            rp_id,
            challenge_b64,
            allow_ids_b64,
        } => {
            let (origin, effective_rp) =
                match resolve_origin_and_rp_id(authoritative_url, rp_id.as_deref()) {
                    Ok(pair) => pair,
                    Err((name, message)) => {
                        return WebAuthnBridgeResponse::Error {
                            id,
                            name: name.to_owned(),
                            message,
                        };
                    }
                };
            let Some(challenge) = decode_b64url(&challenge_b64) else {
                return WebAuthnBridgeResponse::Error {
                    id,
                    name: "TypeError".to_owned(),
                    message: "invalid challenge encoding".to_owned(),
                };
            };
            let _ = &allow_ids_b64;
            match crate::passkeys::assert_passkey(&effective_rp, &origin, &challenge) {
                Ok(asserted) => {
                    let cred_b64 = encode_b64url(&asserted.credential_id);
                    WebAuthnBridgeResponse::Asserted {
                        id,
                        credential_id_b64: cred_b64.clone(),
                        raw_id_b64: cred_b64,
                        client_data_json_b64: encode_b64url(asserted.client_data_json.as_bytes()),
                        authenticator_data_b64: encode_b64url(&asserted.authenticator_data),
                        signature_b64: encode_b64url(&asserted.signature),
                        user_handle_b64: asserted.user_handle.as_deref().map(encode_b64url),
                    }
                }
                Err(message) => WebAuthnBridgeResponse::Error {
                    id,
                    name: "NotAllowedError".to_owned(),
                    message,
                },
            }
        }
    }
}

/// Idempotent page script installed into secure-context pages providing `window.PublicKeyCredential`
/// and wiring `navigator.credentials.create({ publicKey })` / `get({ publicKey })` to Mercury's
/// native passkey service.
pub(crate) fn install_script() -> &'static str {
    r#"(function() {
  if (window.__mercuryWebAuthnInstalled || !window.isSecureContext) return;
  window.__mercuryWebAuthnInstalled = true;

  function toB64Url(buf) {
    var bytes = buf instanceof Uint8Array ? buf : (ArrayBuffer.isView(buf) ? new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength) : new Uint8Array(buf));
    var bin = '';
    for (var i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  }
  function fromB64Url(str) {
    var s = str.replace(/-/g, '+').replace(/_/g, '/');
    while (s.length % 4) s += '=';
    var bin = atob(s);
    var out = new Uint8Array(bin.length);
    for (var i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out.buffer;
  }

  var nextId = 1;
  var pending = Object.create(null);
  var queue = [];

  function PublicKeyCredential(init) {
    this.id = init.id;
    this.rawId = init.rawId;
    this.type = 'public-key';
    this.authenticatorAttachment = 'platform';
    this.response = init.response;
  }
  PublicKeyCredential.prototype.getClientExtensionResults = function() { return {}; };
  PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable = function() {
    return Promise.resolve(true);
  };
  PublicKeyCredential.isConditionalMediationAvailable = function() {
    return Promise.resolve(false);
  };
  if (typeof window.PublicKeyCredential === 'undefined') {
    window.PublicKeyCredential = PublicKeyCredential;
  }

  window.__mercuryWebAuthnDrain = function() {
    if (!queue.length) return '';
    var batch = queue.splice(0, 4);
    return JSON.stringify(batch);
  };

  window.__mercuryWebAuthnDeliver = function(resp) {
    var entry = pending[resp.id];
    if (!entry) return;
    delete pending[resp.id];
    if (resp.status === 'error') {
      entry.reject(new DOMException(resp.message || 'WebAuthn failed', resp.name || 'NotAllowedError'));
      return;
    }
    if (resp.status === 'created') {
      entry.resolve(new PublicKeyCredential({
        id: resp.credential_id_b64,
        rawId: fromB64Url(resp.raw_id_b64),
        response: {
          clientDataJSON: fromB64Url(resp.client_data_json_b64),
          attestationObject: fromB64Url(resp.attestation_object_b64),
          getTransports: function() { return ['internal']; }
        }
      }));
      return;
    }
    if (resp.status === 'asserted') {
      entry.resolve(new PublicKeyCredential({
        id: resp.credential_id_b64,
        rawId: fromB64Url(resp.raw_id_b64),
        response: {
          clientDataJSON: fromB64Url(resp.client_data_json_b64),
          authenticatorData: fromB64Url(resp.authenticator_data_b64),
          signature: fromB64Url(resp.signature_b64),
          userHandle: resp.user_handle_b64 ? fromB64Url(resp.user_handle_b64) : null
        }
      }));
    }
  };

  function enqueue(payload, signal) {
    return new Promise(function(resolve, reject) {
      if (signal && signal.aborted) {
        reject(new DOMException('Aborted', 'AbortError'));
        return;
      }
      var id = nextId++;
      payload.id = id;
      pending[id] = { resolve: resolve, reject: reject };
      if (signal) {
        signal.addEventListener('abort', function() {
          if (pending[id]) {
            delete pending[id];
            reject(new DOMException('Aborted', 'AbortError'));
          }
        }, { once: true });
      }
      queue.push(payload);
    });
  }

  var creds = navigator.credentials;
  if (!creds) {
    creds = {};
    try { Object.defineProperty(navigator, 'credentials', { value: creds, configurable: true }); } catch (_) {}
  }
  var origCreate = creds.create ? creds.create.bind(creds) : null;
  var origGet = creds.get ? creds.get.bind(creds) : null;

  creds.create = function(options) {
    if (options && options.publicKey) {
      var pk = options.publicKey;
      try {
        return enqueue({
          op: 'create',
          rp_id: pk.rp && pk.rp.id ? String(pk.rp.id) : null,
          user_id_b64: toB64Url(pk.user.id),
          user_name: String(pk.user.name || ''),
          user_display_name: String(pk.user.displayName || pk.user.name || ''),
          challenge_b64: toB64Url(pk.challenge)
        }, options.signal);
      } catch (e) {
        return Promise.reject(e);
      }
    }
    return origCreate ? origCreate(options) : Promise.reject(new DOMException('Not supported', 'NotSupportedError'));
  };

  creds.get = function(options) {
    if (options && options.publicKey) {
      var pk = options.publicKey;
      try {
        var allow = Array.isArray(pk.allowCredentials)
          ? pk.allowCredentials.map(function(c) { return toB64Url(c.id); })
          : [];
        return enqueue({
          op: 'get',
          rp_id: pk.rpId ? String(pk.rpId) : null,
          challenge_b64: toB64Url(pk.challenge),
          allow_ids_b64: allow
        }, options.signal);
      } catch (e) {
        return Promise.reject(e);
      }
    }
    return origGet ? origGet(options) : Promise.reject(new DOMException('Not supported', 'NotSupportedError'));
  };
})();"#
}

/// Script that drains queued WebAuthn requests as JSON (returns empty string when idle).
pub(crate) fn drain_script() -> &'static str {
    "typeof window.__mercuryWebAuthnDrain === 'function' ? window.__mercuryWebAuthnDrain() : ''"
}

/// Builds the JS call delivering a `WebAuthnBridgeResponse` back into the page.
pub(crate) fn deliver_response_script(response: &WebAuthnBridgeResponse) -> Result<String, String> {
    let json = serde_json::to_string(response).map_err(|e| e.to_string())?;
    Ok(format!(
        "if (typeof window.__mercuryWebAuthnDeliver === 'function') window.__mercuryWebAuthnDeliver({json});"
    ))
}

/// Parses a drained JSON batch (capped at `MAX_REQUESTS_PER_POLL`).
pub(crate) fn parse_drained_requests(json: &str) -> Vec<WebAuthnBridgeRequest> {
    let trimmed = json.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut requests: Vec<WebAuthnBridgeRequest> =
        serde_json::from_str(trimmed).unwrap_or_default();
    requests.truncate(MAX_REQUESTS_PER_POLL);
    requests
}

fn encode_b64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        }
    }
    out
}

fn decode_b64url(text: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(text.len());
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => continue,
            _ => return None,
        };
        vals.push(v);
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    for chunk in vals.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        out.push((chunk[0] << 2) | (chunk[1] >> 4));
        if chunk.len() >= 3 {
            out.push((chunk[1] << 4) | (chunk[2] >> 2));
        }
        if chunk.len() == 4 {
            out.push((chunk[2] << 6) | chunk[3]);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_secure_origins_and_rp_id_suffixes() {
        assert!(is_secure_webauthn_url("https://login.example.com/auth"));
        assert!(is_secure_webauthn_url("http://localhost:8080/"));
        assert!(is_secure_webauthn_url("http://127.0.0.1:3000/"));
        assert!(!is_secure_webauthn_url("http://example.com/"));

        assert_eq!(
            resolve_origin_and_rp_id("https://app.example.com/login", Some("example.com")).unwrap(),
            (
                "https://app.example.com".to_owned(),
                "example.com".to_owned()
            )
        );
        assert!(
            resolve_origin_and_rp_id("https://app.example.com/login", Some("other.com")).is_err()
        );
        assert!(resolve_origin_and_rp_id("https://app.example.com/login", Some("com")).is_err());
        assert!(resolve_origin_and_rp_id("http://example.com/login", None).is_err());
    }

    #[test]
    fn round_trips_passkey_registration_and_assertion_through_bridge() {
        crate::passkeys::install(true, false);
        let challenge = encode_b64url(b"test-challenge-32-bytes-01234567");
        let user_id = encode_b64url(b"user-42");

        let created = handle_request(
            "https://webauthn.example.test/register",
            WebAuthnBridgeRequest::Create {
                id: 1,
                rp_id: Some("example.test".to_owned()),
                user_id_b64: user_id,
                user_name: "alice@example.test".to_owned(),
                user_display_name: "Alice".to_owned(),
                challenge_b64: challenge.clone(),
            },
        );
        let cred_id = match created {
            WebAuthnBridgeResponse::Created {
                id,
                credential_id_b64,
                attestation_object_b64,
                ..
            } => {
                assert_eq!(id, 1);
                assert!(!credential_id_b64.is_empty());
                assert!(!attestation_object_b64.is_empty());
                credential_id_b64
            }
            other => panic!("expected Created, got {other:?}"),
        };

        let asserted = handle_request(
            "https://webauthn.example.test/login",
            WebAuthnBridgeRequest::Get {
                id: 2,
                rp_id: Some("example.test".to_owned()),
                challenge_b64: challenge,
                allow_ids_b64: vec![cred_id],
            },
        );
        match asserted {
            WebAuthnBridgeResponse::Asserted {
                id,
                authenticator_data_b64,
                signature_b64,
                ..
            } => {
                assert_eq!(id, 2);
                assert!(!authenticator_data_b64.is_empty());
                assert!(!signature_b64.is_empty());
            }
            other => panic!("expected Asserted, got {other:?}"),
        }
    }
}
