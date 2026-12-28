// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Opt-in DuckDuckGo search suggestions (OpenSearch JSON autocomplete).
//!
//! Off by default, and always suppressed in private windows, automated runs, and whenever the
//! user's input looks like a URL or contains credentials/paths.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use url::{Host, Url};

/// Keyless DuckDuckGo OpenSearch autocomplete endpoint.
pub(crate) const DDG_SUGGEST_ENDPOINT: &str = "https://duckduckgo.com/ac/";

/// Maximum response bytes accepted from the suggestion service (64 KiB).
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Maximum suggestions returned for one query.
const MAX_SUGGESTIONS: usize = 6;
/// Maximum query length sent to the suggest service.
const MAX_QUERY_CHARS: usize = 128;
const CONFIG_FILE: &str = "search-suggestions.json";

static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
struct SuggestConfig {
    enabled: bool,
}

#[derive(Default)]
struct SuggestState {
    config: SuggestConfig,
    profile_root: Option<PathBuf>,
    automated: bool,
    private: bool,
    latest_query: String,
    latest_suggestions: Vec<String>,
}

thread_local! {
    static STATE: RefCell<SuggestState> = RefCell::new(SuggestState::default());
}

/// Initializes search suggestions (off by default unless previously enabled in `profile_root`).
pub(crate) fn install(profile_root: Option<&Path>, automated: bool, private: bool) {
    let config = profile_root
        .and_then(|root| std::fs::read_to_string(root.join(CONFIG_FILE)).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    STATE.with(|slot| {
        *slot.borrow_mut() = SuggestState {
            config,
            profile_root: profile_root.map(Path::to_path_buf),
            automated,
            private,
            latest_query: String::new(),
            latest_suggestions: Vec::new(),
        };
    });
}

/// Whether live search suggestions are currently enabled for this window.
pub(crate) fn is_enabled() -> bool {
    STATE.with(|slot| {
        let s = slot.borrow();
        s.config.enabled && !s.automated && !s.private
    })
}

/// Whether the user has opted into search suggestions in settings.
pub(crate) fn setting_enabled() -> bool {
    STATE.with(|slot| slot.borrow().config.enabled)
}

/// Enables or disables search suggestions and persists the preference.
pub(crate) fn set_enabled(enabled: bool) {
    STATE.with(|slot| {
        let mut s = slot.borrow_mut();
        s.config.enabled = enabled;
        if !enabled {
            s.latest_query.clear();
            s.latest_suggestions.clear();
        }
        if let Some(root) = s.profile_root.as_deref()
            && let Ok(json) = serde_json::to_string_pretty(&s.config)
        {
            let _ = write_atomic(&root.join(CONFIG_FILE), json.as_bytes());
        }
    });
}

/// Returns cached suggestions for `query` if available.
pub(crate) fn cached_for(query: &str) -> Vec<String> {
    let trimmed = query.trim();
    STATE.with(|slot| {
        let s = slot.borrow();
        if s.latest_query == trimmed {
            s.latest_suggestions.clone()
        } else {
            Vec::new()
        }
    })
}

/// Returns whether `input` is a plain search query safe to send for autocomplete (never a URL,
/// domain with path, IP address, or credential-bearing string).
pub(crate) fn is_suggestable_query(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.len() < 2 || trimmed.chars().count() > MAX_QUERY_CHARS {
        return false;
    }
    if trimmed.starts_with('@')
        || trimmed.contains("://")
        || trimmed.contains('/')
        || trimmed.contains('@')
        || trimmed.starts_with("about:")
        || trimmed.starts_with("file:")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("javascript:")
        || trimmed.starts_with("localhost")
    {
        return false;
    }
    // Avoid sending bare hostnames like `example.com` or `127.0.0.1` to the search engine.
    if !trimmed.contains(' ') && trimmed.contains('.') {
        return false;
    }
    true
}

/// Fetches DuckDuckGo autocomplete suggestions from `endpoint` for `query`.
pub(crate) fn fetch_suggestions(endpoint: &str, query: &str) -> Result<Vec<String>, String> {
    if !is_suggestable_query(query) {
        return Ok(Vec::new());
    }
    let mut url = Url::parse(endpoint).map_err(|error| format!("invalid suggest URL: {error}"))?;
    let loopback = is_loopback(&url);
    if url.scheme() != "https" && !(loopback && url.scheme() == "http") {
        return Err("suggest endpoint must use HTTPS".to_owned());
    }
    url.query_pairs_mut()
        .append_pair("q", query.trim())
        .append_pair("type", "list");

    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(8))
        .redirect(Policy::none())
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

    let body = rt.block_on(async {
        let response = client
            .get(url)
            .send()
            .await
            .map_err(|error| format!("request failed: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status().as_u16()));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|error| format!("read failed: {error}"))?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err("suggestion response too large".to_owned());
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| "invalid UTF-8".to_owned())
    })?;

    parse_opensearch_suggestions(&body)
}

/// Requests suggestions asynchronously on a background thread and delivers them on the UI thread.
pub(crate) fn request_async(
    query: String,
    on_done: impl FnOnce(String, Vec<String>) + Send + 'static,
) {
    if !is_enabled() || !is_suggestable_query(&query) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("mercury-search-suggest".to_owned())
        .spawn(move || {
            let results = fetch_suggestions(DDG_SUGGEST_ENDPOINT, &query).unwrap_or_default();
            let query_copy = query.trim().to_owned();
            let _ = slint::invoke_from_event_loop(move || {
                let _slint = crate::callback_scope::InSlintCallback::enter();
                STATE.with(|slot| {
                    let mut s = slot.borrow_mut();
                    s.latest_query = query_copy.clone();
                    s.latest_suggestions = results.clone();
                });
                on_done(query_copy, results);
            });
        });
}

/// Parses OpenSearch JSON (`["query", ["s1", "s2", ...]]`), sanitizing control/bidi characters.
pub(crate) fn parse_opensearch_suggestions(body: &str) -> Result<Vec<String>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|error| format!("invalid JSON: {error}"))?;
    let Some(list) = value
        .as_array()
        .and_then(|arr| arr.get(1))
        .and_then(|v| v.as_array())
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in list {
        if out.len() >= MAX_SUGGESTIONS {
            break;
        }
        if let Some(raw) = item.as_str() {
            let clean = sanitize_suggestion(raw);
            if !clean.is_empty() && !out.contains(&clean) {
                out.push(clean);
            }
        }
    }
    Ok(out)
}

fn sanitize_suggestion(raw: &str) -> String {
    raw.chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}'
                )
        })
        .take(120)
        .collect::<String>()
        .trim()
        .to_owned()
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
    let tmp = parent.join(format!(".suggest-{}-{seq}.tmp", std::process::id()));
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
    fn never_sends_urls_domains_or_short_inputs() {
        assert!(!is_suggestable_query("a"));
        assert!(!is_suggestable_query("https://secret.example/token"));
        assert!(!is_suggestable_query("example.com"));
        assert!(!is_suggestable_query("user@host.com"));
        assert!(!is_suggestable_query("@wikipedia rust"));
        assert!(is_suggestable_query("rust programming"));
        assert!(is_suggestable_query("weather"));
    }

    #[test]
    fn parses_and_sanitizes_opensearch_response_from_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let body = r#"["rust",["rust lang","rust\u202Ebook","rust\ncargo"]]"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let endpoint = format!("http://127.0.0.1:{port}/ac/");
        let suggestions = fetch_suggestions(&endpoint, "rust").unwrap();
        assert_eq!(suggestions, vec!["rust lang", "rustbook", "rustcargo"]);
    }
}
