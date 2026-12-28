// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Local phishing and malware URL protection backed by community feeds (OpenPhish and URLhaus).
//!
//! Feeds are downloaded in the background at most once every 12 hours, stored locally under the
//! profile directory, and queried entirely in memory. No browsing URL is ever sent to any third
//! party. Automated runs and private windows never initiate network refreshes.

use std::cell::RefCell;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use url::{Host, Url};

/// Community feed URLs fetched locally when enabled (no API key required).
pub(crate) const DEFAULT_FEEDS: &[(&str, &str)] = &[
    ("OpenPhish", "https://openphish.com/feed.txt"),
    ("URLhaus", "https://urlhaus.abuse.ch/downloads/text_online/"),
];

/// Maximum bytes read from a single feed download (8 MiB).
const MAX_FEED_BYTES: usize = 8 * 1024 * 1024;
/// Maximum entries accepted across all feeds combined.
const MAX_TOTAL_ENTRIES: usize = 250_000;
/// Minimum interval between automatic background refreshes (12 hours).
const REFRESH_INTERVAL_SECS: u64 = 12 * 60 * 60;
/// Connect timeout per feed request.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Whole-request timeout per feed request.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(20);
/// File name of the local phishing configuration & cached feed index.
const CONFIG_FILE: &str = "phishing-protection.json";
const CACHE_FILE: &str = "phishing-feeds.txt";

static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// Why a URL matched the local phishing/malware list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PhishingMatch {
    pub(crate) matched_entry: String,
    pub(crate) exact_url: bool,
}

/// Persisted settings for local phishing protection.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct PhishingConfig {
    pub(crate) enabled: bool,
    pub(crate) last_updated_unix: u64,
}

impl Default for PhishingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            last_updated_unix: 0,
        }
    }
}

/// Snapshot of status shown in Mercury Tools.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PhishingStatus {
    pub(crate) enabled: bool,
    pub(crate) url_count: usize,
    pub(crate) host_count: usize,
    pub(crate) last_updated_unix: u64,
}

#[derive(Default)]
struct FeedIndex {
    urls: HashSet<String>,
    hosts: HashSet<String>,
    session_bypassed_hosts: HashSet<String>,
}

impl FeedIndex {
    fn load_lines(&mut self, lines: &str) {
        for raw in lines.lines() {
            if self.urls.len() >= MAX_TOTAL_ENTRIES {
                break;
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Ok(parsed) = Url::parse(trimmed)
                && matches!(parsed.scheme(), "http" | "https")
                && let Some(host) = normalized_host(&parsed)
            {
                let norm_url = normalize_url(&parsed);
                self.urls.insert(norm_url);
                // Only add host-level matches for non-shared-hosting paths (root or short path),
                // avoiding false positives on shared hosts when a feed lists a specific deep path.
                if parsed.path() == "/" || parsed.path().is_empty() {
                    self.hosts.insert(host);
                }
            }
        }
    }

    fn check(&self, raw_url: &str) -> Option<PhishingMatch> {
        let parsed = Url::parse(raw_url.trim()).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = normalized_host(&parsed)?;
        if is_local_host(&parsed) || self.session_bypassed_hosts.contains(&host) {
            return None;
        }
        let norm_url = normalize_url(&parsed);
        if self.urls.contains(&norm_url) {
            return Some(PhishingMatch {
                matched_entry: norm_url,
                exact_url: true,
            });
        }
        if self.hosts.contains(&host) {
            return Some(PhishingMatch {
                matched_entry: host,
                exact_url: false,
            });
        }
        None
    }
}

struct PhishingState {
    config: PhishingConfig,
    profile_root: Option<PathBuf>,
    automated: bool,
    private: bool,
    index: Arc<RwLock<FeedIndex>>,
}

impl Default for PhishingState {
    fn default() -> Self {
        Self {
            config: PhishingConfig::default(),
            profile_root: None,
            automated: true,
            private: false,
            index: Arc::new(RwLock::new(FeedIndex::default())),
        }
    }
}

thread_local! {
    static STATE: RefCell<PhishingState> = RefCell::new(PhishingState::default());
}

/// Initializes local phishing protection from `profile_root` and triggers a background feed refresh
/// if the cache is older than 12 hours (never in automated or private runs).
pub(crate) fn install(profile_root: Option<&Path>, automated: bool, private: bool) {
    let config = profile_root
        .and_then(|root| read_config(&root.join(CONFIG_FILE)))
        .unwrap_or_default();
    let index = Arc::new(RwLock::new(FeedIndex::default()));
    if let Some(root) = profile_root
        && let Ok(cached) = std::fs::read_to_string(root.join(CACHE_FILE))
        && let Ok(mut guard) = index.write()
    {
        guard.load_lines(&cached);
    }
    let needs_refresh = config.enabled
        && !automated
        && !private
        && now_unix_secs().saturating_sub(config.last_updated_unix) >= REFRESH_INTERVAL_SECS;

    STATE.with(|slot| {
        *slot.borrow_mut() = PhishingState {
            config,
            profile_root: profile_root.map(Path::to_path_buf),
            automated,
            private,
            index: Arc::clone(&index),
        };
    });

    if needs_refresh {
        refresh_in_background(|_| {});
    }
}

/// Returns current phishing protection status.
pub(crate) fn status() -> PhishingStatus {
    STATE.with(|slot| {
        let state = slot.borrow();
        let (url_count, host_count) = state
            .index
            .read()
            .map(|idx| (idx.urls.len(), idx.hosts.len()))
            .unwrap_or((0, 0));
        PhishingStatus {
            enabled: state.config.enabled,
            url_count,
            host_count,
            last_updated_unix: state.config.last_updated_unix,
        }
    })
}

/// Turns local phishing protection on or off and persists the choice.
pub(crate) fn set_enabled(enabled: bool) {
    STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        state.config.enabled = enabled;
        if let Some(root) = state.profile_root.as_deref() {
            let _ = write_config(&root.join(CONFIG_FILE), &state.config);
        }
    });
}

/// Allows a specific host for the remainder of this browser session.
pub(crate) fn allow_host_for_session(raw_url_or_host: &str) {
    let host = Url::parse(raw_url_or_host)
        .ok()
        .and_then(|url| normalized_host(&url))
        .unwrap_or_else(|| raw_url_or_host.trim().to_ascii_lowercase());
    if host.is_empty() {
        return;
    }
    STATE.with(|slot| {
        if let Ok(mut idx) = slot.borrow().index.write() {
            idx.session_bypassed_hosts.insert(host);
        }
    });
}

/// Checks whether `raw_url` is blocked by the local phishing/malware list.
/// Returns `None` when protection is disabled or the URL is clean.
pub(crate) fn check_url(raw_url: &str) -> Option<PhishingMatch> {
    STATE.with(|slot| {
        let state = slot.borrow();
        if !state.config.enabled {
            return None;
        }
        state.index.read().ok()?.check(raw_url)
    })
}

/// Refreshes the local community phishing feeds on a background thread and invokes `on_done` on
/// the Slint UI thread with `Ok(entry_count)` or `Err(reason)`.
pub(crate) fn refresh_in_background(on_done: impl FnOnce(Result<usize, String>) + Send + 'static) {
    let (profile_root, automated, private, index) = STATE.with(|slot| {
        let s = slot.borrow();
        (
            s.profile_root.clone(),
            s.automated,
            s.private,
            Arc::clone(&s.index),
        )
    });
    if automated || private {
        on_done(Err(
            "Feed refresh is disabled in private or automated sessions.".to_owned(),
        ));
        return;
    }

    let _ = std::thread::Builder::new()
        .name("mercury-phishing-refresh".to_owned())
        .spawn(move || {
            let result = fetch_feeds_from(DEFAULT_FEEDS, profile_root.as_deref(), &index);
            let _ = slint::invoke_from_event_loop(move || {
                let _slint = crate::callback_scope::InSlintCallback::enter();
                if result.is_ok() {
                    STATE.with(|slot| {
                        let mut s = slot.borrow_mut();
                        s.config.last_updated_unix = now_unix_secs();
                        if let Some(root) = s.profile_root.as_deref() {
                            let _ = write_config(&root.join(CONFIG_FILE), &s.config);
                        }
                    });
                }
                on_done(result);
            });
        });
}

/// Fetches feeds from `feeds`, updates `index`, and caches combined lines under `profile_root`.
fn fetch_feeds_from(
    feeds: &[(&str, &str)],
    profile_root: Option<&Path>,
    index: &Arc<RwLock<FeedIndex>>,
) -> Result<usize, String> {
    let mut combined = String::new();
    let mut fetched_any = false;
    let mut last_error = None;

    for (name, raw_url) in feeds {
        match fetch_one_feed(raw_url) {
            Ok(body) => {
                fetched_any = true;
                combined.push_str("# ");
                combined.push_str(name);
                combined.push('\n');
                combined.push_str(&body);
                combined.push('\n');
            }
            Err(error) => {
                log::warn!("phishing: could not fetch {name} feed: {error}");
                last_error = Some(format!("{name}: {error}"));
            }
        }
    }

    if !fetched_any {
        return Err(last_error.unwrap_or_else(|| "no phishing feeds configured".to_owned()));
    }

    let mut fresh = FeedIndex::default();
    fresh.load_lines(&combined);
    let count = fresh.urls.len();

    if let Ok(mut guard) = index.write() {
        fresh.session_bypassed_hosts = guard.session_bypassed_hosts.clone();
        *guard = fresh;
    }

    if let Some(root) = profile_root {
        let _ = write_atomic(&root.join(CACHE_FILE), combined.as_bytes());
    }

    Ok(count)
}

fn fetch_one_feed(raw_url: &str) -> Result<String, String> {
    let url = Url::parse(raw_url).map_err(|error| format!("invalid feed URL: {error}"))?;
    let loopback = is_local_host(&url);
    if url.scheme() != "https" && !(loopback && url.scheme() == "http") {
        return Err("feed URL must use HTTPS".to_owned());
    }
    let builder = Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TOTAL_TIMEOUT)
        .redirect(Policy::limited(5))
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

    rt.block_on(async {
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
        if bytes.len() > MAX_FEED_BYTES {
            return Err(format!("feed exceeds {MAX_FEED_BYTES} byte cap"));
        }
        let mut bounded = Vec::new();
        bytes
            .as_ref()
            .take((MAX_FEED_BYTES + 1) as u64)
            .read_to_end(&mut bounded)
            .map_err(|error| error.to_string())?;
        Ok(String::from_utf8_lossy(&bounded).into_owned())
    })
}

fn normalized_host(url: &Url) -> Option<String> {
    match url.host()? {
        Host::Domain(domain) => Some(domain.trim_end_matches('.').to_ascii_lowercase()),
        Host::Ipv4(ip) => Some(ip.to_string()),
        Host::Ipv6(ip) => Some(ip.to_string()),
    }
}

fn normalize_url(url: &Url) -> String {
    let mut copy = url.clone();
    copy.set_fragment(None);
    copy.as_str().trim_end_matches('/').to_owned()
}

fn is_local_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(host)) => {
            host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost")
        }
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_config(path: &Path) -> Option<PhishingConfig> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_config(path: &Path, config: &PhishingConfig) -> Result<(), String> {
    let json = serde_json::to_string_pretty(config).map_err(|error| error.to_string())?;
    write_atomic(path, json.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Err("missing parent directory".to_owned());
    };
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".phishing-{}-{seq}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, path).map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        error.to_string()
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    fn serve_once(body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        format!("http://127.0.0.1:{port}/feed.txt")
    }

    #[test]
    fn local_feed_matches_exact_url_and_root_host_and_respects_session_bypass() {
        let mut idx = FeedIndex::default();
        idx.load_lines(
            "# comment\n\
             https://evil.example/\n\
             https://shared-host.example/phish/login\n\
             not-a-url\n",
        );

        assert!(idx.check("https://evil.example/anything").is_some());
        assert!(
            idx.check("https://shared-host.example/phish/login#frag")
                .is_some()
        );
        assert!(idx.check("https://shared-host.example/safe-page").is_none());
        assert!(idx.check("https://benign.example/").is_none());
        assert!(idx.check("http://127.0.0.1:8080/test").is_none());

        idx.session_bypassed_hosts.insert("evil.example".to_owned());
        assert!(idx.check("https://evil.example/anything").is_none());
    }

    #[test]
    fn fetches_and_caches_feed_from_loopback_server() {
        let url = serve_once("https://phish.test/steal\nhttps://malware.test/\n");
        let dir = std::env::temp_dir().join(format!("mercury-phish-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let index = Arc::new(RwLock::new(FeedIndex::default()));

        let count = fetch_feeds_from(&[("TestFeed", &url)], Some(&dir), &index).unwrap();
        assert_eq!(count, 2);
        assert!(
            index
                .read()
                .unwrap()
                .check("https://phish.test/steal")
                .is_some()
        );
        assert!(
            index
                .read()
                .unwrap()
                .check("https://malware.test/a/b")
                .is_some()
        );
        assert!(dir.join(CACHE_FILE).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
