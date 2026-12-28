// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! On-demand page translation using a configurable LibreTranslate-compatible endpoint.
//!
//! Never sends page text automatically: translation runs only when the user explicitly clicks
//! **Translate Page**. Supports custom HTTPS endpoints and local loopback LibreTranslate instances
//! (`http://127.0.0.1:5000/translate`), optional API keys, and instant restore of the original DOM
//! text nodes.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use url::{Host, Url};

/// Default LibreTranslate-compatible endpoint (configurable in Mercury Tools).
pub(crate) const DEFAULT_ENDPOINT: &str = "https://libretranslate.com/translate";
/// Default target language code.
pub(crate) const DEFAULT_TARGET_LANG: &str = "en";
/// Maximum text segments translated in one page pass.
const MAX_SEGMENTS: usize = 160;
/// Maximum total UTF-8 bytes sent in one translation request (128 KiB).
const MAX_REQUEST_BYTES: usize = 128 * 1024;
/// Maximum response bytes accepted (512 KiB).
const MAX_RESPONSE_BYTES: usize = 512 * 1024;
const CONFIG_FILE: &str = "translation.json";

static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// Persisted translation configuration.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct TranslationConfig {
    pub(crate) endpoint: String,
    pub(crate) target_lang: String,
    pub(crate) api_key: String,
}

impl Default for TranslationConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_ENDPOINT.to_owned(),
            target_lang: DEFAULT_TARGET_LANG.to_owned(),
            api_key: String::new(),
        }
    }
}

#[derive(Default)]
struct TranslationState {
    config: TranslationConfig,
    profile_root: Option<PathBuf>,
}

thread_local! {
    static STATE: RefCell<TranslationState> = RefCell::new(TranslationState::default());
}

/// Loads saved translation settings from `profile_root`.
pub(crate) fn install(profile_root: Option<&Path>) {
    let config = profile_root
        .and_then(|root| std::fs::read_to_string(root.join(CONFIG_FILE)).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    STATE.with(|slot| {
        *slot.borrow_mut() = TranslationState {
            config,
            profile_root: profile_root.map(Path::to_path_buf),
        };
    });
}

/// Returns the current translation configuration.
pub(crate) fn config() -> TranslationConfig {
    STATE.with(|slot| slot.borrow().config.clone())
}

/// Validates and saves translation configuration.
pub(crate) fn save_config(
    endpoint: &str,
    target_lang: &str,
    api_key: &str,
) -> Result<TranslationConfig, String> {
    let endpoint = endpoint.trim();
    validate_endpoint(endpoint)?;
    let lang = target_lang.trim().to_ascii_lowercase();
    if lang.is_empty()
        || lang.len() > 12
        || !lang.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
    {
        return Err("Target language must be a short language code like 'en', 'es', 'fr'.".into());
    }
    let updated = TranslationConfig {
        endpoint: endpoint.to_owned(),
        target_lang: lang,
        api_key: api_key.trim().to_owned(),
    };
    STATE.with(|slot| {
        let mut s = slot.borrow_mut();
        s.config = updated.clone();
        if let Some(root) = s.profile_root.as_deref()
            && let Ok(json) = serde_json::to_string_pretty(&s.config)
        {
            let _ = write_atomic(&root.join(CONFIG_FILE), json.as_bytes());
        }
    });
    Ok(updated)
}

/// JavaScript that snapshots up to `MAX_SEGMENTS` visible text nodes on the page, remembers their
/// original text in `window.__mercuryTranslateNodes` (so Restore works cleanly), and returns a
/// JSON array of strings to translate.
pub(crate) fn extraction_script() -> String {
    format!(
        r#"(function() {{
  try {{
    var nodes = [];
    var texts = [];
    var totalBytes = 0;
    var skip = {{ SCRIPT:1, STYLE:1, NOSCRIPT:1, CODE:1, PRE:1, TEXTAREA:1, INPUT:1, SVG:1 }};
    var walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
    var n;
    while ((n = walker.nextNode()) && nodes.length < {MAX_SEGMENTS}) {{
      var p = n.parentElement;
      if (!p || skip[p.tagName]) continue;
      var raw = n.nodeValue || '';
      var trimmed = raw.trim();
      if (trimmed.length < 2) continue;
      if (totalBytes + trimmed.length > {MAX_REQUEST_BYTES}) break;
      totalBytes += trimmed.length;
      nodes.push({{ node: n, orig: raw }});
      texts.push(trimmed);
    }}
    if (!window.__mercuryTranslateOrig) {{
      window.__mercuryTranslateOrig = nodes;
    }}
    window.__mercuryTranslateActive = nodes;
    return JSON.stringify(texts);
  }} catch (e) {{
    return '[]';
  }}
}})()"#
    )
}

/// JavaScript that applies translated strings back to the extracted text nodes.
pub(crate) fn apply_translation_script(translated: &[String]) -> Result<String, String> {
    let json = serde_json::to_string(translated).map_err(|e| e.to_string())?;
    Ok(format!(
        r#"(function(items) {{
  var nodes = window.__mercuryTranslateActive || [];
  var count = Math.min(nodes.length, items.length);
  for (var i = 0; i < count; i++) {{
    if (typeof items[i] === 'string' && items[i].length > 0) {{
      nodes[i].node.nodeValue = items[i];
    }}
  }}
}})({json});"#
    ))
}

/// JavaScript that restores all translated text nodes back to their original text.
pub(crate) fn restore_original_script() -> &'static str {
    r#"(function() {
  var nodes = window.__mercuryTranslateOrig || [];
  for (var i = 0; i < nodes.length; i++) {
    nodes[i].node.nodeValue = nodes[i].orig;
  }
  window.__mercuryTranslateOrig = null;
  window.__mercuryTranslateActive = null;
})();"#
}

/// Translates `segments` synchronously against `cfg.endpoint` (LibreTranslate JSON API).
pub(crate) fn translate_segments(
    cfg: &TranslationConfig,
    segments: &[String],
) -> Result<Vec<String>, String> {
    if segments.is_empty() {
        return Ok(Vec::new());
    }
    let url = validate_endpoint(&cfg.endpoint)?;
    let loopback = is_loopback(&url);

    let mut payload = serde_json::json!({
        "q": segments,
        "source": "auto",
        "target": cfg.target_lang,
        "format": "text",
    });
    if !cfg.api_key.is_empty()
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(
            "api_key".to_owned(),
            serde_json::Value::String(cfg.api_key.clone()),
        );
    }

    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(Policy::limited(3))
        .user_agent(format!("MercuryBrowser/{}", env!("CARGO_PKG_VERSION")));
    let builder = if loopback {
        builder.no_proxy()
    } else {
        mercury_proxy::apply_process_proxy(builder)
            .map_err(|error| format!("proxy error: {error}"))?
    };
    let client = builder
        .build()
        .map_err(|error| format!("HTTP client error: {error}"))?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("runtime error: {error}"))?;

    let json_body = serde_json::to_string(&payload).map_err(|error| error.to_string())?;
    let body = rt.block_on(async {
        let response = client
            .post(url)
            .header("Content-Type", "application/json")
            .body(json_body)
            .send()
            .await
            .map_err(|error| format!("translation request failed: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status().as_u16()));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|error| format!("read failed: {error}"))?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err("translation response exceeded size cap".to_owned());
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| "invalid UTF-8 response".to_owned())
    })?;

    parse_libretranslate_response(&body, segments.len())
}

/// Runs translation on a background thread and invokes `on_done` on the UI thread.
pub(crate) fn translate_segments_async(
    cfg: TranslationConfig,
    segments: Vec<String>,
    on_done: impl FnOnce(Result<Vec<String>, String>) + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("mercury-translate".to_owned())
        .spawn(move || {
            let result = translate_segments(&cfg, &segments);
            let _ = slint::invoke_from_event_loop(move || {
                let _slint = crate::callback_scope::InSlintCallback::enter();
                on_done(result);
            });
        });
}

fn parse_libretranslate_response(body: &str, expected: usize) -> Result<Vec<String>, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(body).map_err(|error| format!("invalid JSON: {error}"))?;
    let Some(field) = parsed.get("translatedText") else {
        if let Some(err) = parsed.get("error").and_then(|v| v.as_str()) {
            return Err(err.to_owned());
        }
        return Err("missing translatedText in response".to_owned());
    };
    if let Some(arr) = field.as_array() {
        let out: Vec<String> = arr
            .iter()
            .take(expected)
            .map(|v| v.as_str().unwrap_or_default().to_owned())
            .collect();
        return Ok(out);
    }
    if let Some(single) = field.as_str() {
        return Ok(vec![single.to_owned()]);
    }
    Err("unexpected translatedText format".to_owned())
}

fn validate_endpoint(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|error| format!("invalid endpoint URL: {error}"))?;
    let loopback = is_loopback(&url);
    if url.scheme() != "https" && !(loopback && url.scheme() == "http") {
        return Err("translation endpoint must use HTTPS (or http://127.0.0.1 / localhost)".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("translation endpoint must not include embedded credentials".into());
    }
    Ok(url)
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(h)) => h.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Err("missing parent".to_owned());
    };
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".translate-{}-{seq}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn rejects_remote_http_and_accepts_https_or_loopback() {
        assert!(validate_endpoint("http://example.com/translate").is_err());
        assert!(validate_endpoint("https://libretranslate.com/translate").is_ok());
        assert!(validate_endpoint("http://127.0.0.1:5000/translate").is_ok());
        assert!(validate_endpoint("https://user:pass@example.com/translate").is_err());
    }

    #[test]
    fn translates_batch_via_loopback_libretranslate_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let body = r#"{"translatedText":["Hello","World"]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let cfg = TranslationConfig {
            endpoint: format!("http://127.0.0.1:{port}/translate"),
            target_lang: "en".to_owned(),
            api_key: String::new(),
        };
        let out = translate_segments(&cfg, &["Bonjour".into(), "Monde".into()]).unwrap();
        assert_eq!(out, vec!["Hello", "World"]);
        let script = apply_translation_script(&out).unwrap();
        assert!(script.contains("\"Hello\""));
    }
}
