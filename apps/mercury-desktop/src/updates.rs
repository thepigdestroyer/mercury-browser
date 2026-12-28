// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Signed update checks for Mercury Browser.
//!
//! Fetches `update.json` and `update.json.minisig` from the latest GitHub Release (through the
//! process-wide proxy settings), strictly caps both response sizes, verifies the minisign
//! signature and version monotonicity with `mercury_release`, and reports the result on the
//! Slint UI thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use mercury_release::{Asset, Error as ReleaseError, MAX_MANIFEST_BYTES, MAX_TEXT_BYTES};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use url::{Host, Url};

/// The release update signing public keys trusted by Mercury Browser.
///
/// Supports multiple entries so a signing-key rotation can ship a release that trusts
/// both the retiring key and the replacement key before switching the release secrets.
const UPDATE_PUBLIC_KEYS: &[&str] = &[include_str!("../resources/update-key.pub")];

/// Where the latest published `update.json` and `update.json.minisig` live.
pub(crate) const RELEASES_BASE_URL: &str =
    "https://github.com/thepigdestroyer/mercury-browser/releases/latest/download";

/// Connect time limit for each update-check request.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Whole-request time limit (headers + body) for each update-check request.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(20);

/// Maximum number of HTTP redirects followed when fetching a release asset.
const MAX_REDIRECTS: usize = 5;

/// Outcome of one update check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateCheckResult {
    UpToDate,
    UpdateAvailable {
        version: String,
        download_url: String,
        asset_name: Option<String>,
        sha256: Option<String>,
    },
    #[cfg_attr(not(test), allow(dead_code))]
    Disabled,
    Failed(String),
}

type DoneCallback = Box<dyn FnOnce(UpdateCheckResult)>;

thread_local! {
    static PENDING_CHECKS: RefCell<HashMap<u64, DoneCallback>> = RefCell::new(HashMap::new());
}

static NEXT_CHECK_TOKEN: AtomicU64 = AtomicU64::new(1);

/// The manifest platform key for the running operating system and CPU architecture.
pub(crate) fn current_platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "macos-arm64",
        ("macos", "x86_64") => "macos-x86_64",
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-arm64",
        ("windows", "x86_64") => "windows-x86_64",
        ("windows", "aarch64") => "windows-arm64",
        _ => "unknown",
    }
}

/// Whether automatic update checks may run: disabled when turned off in settings, during
/// automated runs (screenshots, background runs, diagnostics), or in private windows.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn should_auto_check(
    enabled_in_settings: bool,
    automated: bool,
    private_window: bool,
) -> bool {
    enabled_in_settings && !automated && !private_window
}

/// Fetches and verifies `update.json` and `update.json.minisig` from `base_url` against
/// `public_key`, `current_version`, and `platform`.
///
/// Fails closed on any network error, HTTP non-200 status, oversized response, bad signature,
/// wrong key, tampered manifest, or downgrade/replay. Returns [`UpdateCheckResult::UpToDate`]
/// only when the fetched manifest is validly signed for `current_version`.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn check_from_base_url(
    base_url: &str,
    public_key: &str,
    current_version: &str,
    platform: &str,
) -> UpdateCheckResult {
    check_from_base_url_with_keys(base_url, &[public_key], current_version, platform)
}

/// Like [`check_from_base_url`], accepting any of `public_keys` for safe signing-key rotation.
pub(crate) fn check_from_base_url_with_keys(
    base_url: &str,
    public_keys: &[&str],
    current_version: &str,
    platform: &str,
) -> UpdateCheckResult {
    let trimmed = base_url.trim_end_matches('/');
    let manifest_url = match parse_allowed_url(&format!("{trimmed}/update.json")) {
        Ok(url) => url,
        Err(reason) => return UpdateCheckResult::Failed(reason),
    };
    let signature_url = match parse_allowed_url(&format!("{trimmed}/update.json.minisig")) {
        Ok(url) => url,
        Err(reason) => return UpdateCheckResult::Failed(reason),
    };

    let (manifest_bytes, signature_bytes) =
        match fetch_pair(&manifest_url, &signature_url, is_loopback(&manifest_url)) {
            Ok(pair) => pair,
            Err(reason) => return UpdateCheckResult::Failed(reason),
        };

    let signature_text = match String::from_utf8(signature_bytes) {
        Ok(text) => text,
        Err(_) => {
            return UpdateCheckResult::Failed("update.json.minisig is not valid UTF-8".to_owned());
        }
    };

    match mercury_release::verify_update_for_platform_any_key(
        &manifest_bytes,
        &signature_text,
        public_keys,
        current_version,
        platform,
    ) {
        Ok(verified) => {
            let download_url =
                download_url_for(base_url, &verified.version, verified.asset.as_ref());
            let (asset_name, sha256) = match verified.asset {
                Some(asset) => (Some(asset.name), Some(asset.sha256)),
                None => (None, None),
            };
            UpdateCheckResult::UpdateAvailable {
                version: verified.version,
                download_url,
                asset_name,
                sha256,
            }
        }
        Err(ReleaseError::Invalid(_))
            if mercury_release::verify_signed_manifest_any_key(
                &manifest_bytes,
                &signature_text,
                public_keys,
            )
            .is_ok_and(|signed| signed == current_version) =>
        {
            UpdateCheckResult::UpToDate
        }
        Err(error) => UpdateCheckResult::Failed(error.to_string()),
    }
}

/// Runs a signed update check on a background thread and delivers the result to `on_done` on
/// the Slint UI thread via `slint::invoke_from_event_loop`.
pub(crate) fn check_now(on_done: impl FnOnce(UpdateCheckResult) + 'static) {
    let token = NEXT_CHECK_TOKEN.fetch_add(1, Ordering::Relaxed);
    PENDING_CHECKS.with(|pending| {
        pending.borrow_mut().insert(token, Box::new(on_done));
    });

    let spawned = std::thread::Builder::new()
        .name("mercury-update-check".to_owned())
        .spawn(move || {
            let result = check_from_base_url_with_keys(
                RELEASES_BASE_URL,
                UPDATE_PUBLIC_KEYS,
                env!("CARGO_PKG_VERSION"),
                current_platform(),
            );
            let _queued = slint::invoke_from_event_loop(move || {
                let _slint = crate::callback_scope::InSlintCallback::enter();
                deliver_check_result(token, result);
            });
        });

    if let Err(error) = spawned {
        let message = format!("could not start update check: {error}");
        if slint::invoke_from_event_loop(move || {
            let _slint = crate::callback_scope::InSlintCallback::enter();
            deliver_check_result(token, UpdateCheckResult::Failed(message));
        })
        .is_err()
        {
            PENDING_CHECKS.with(|pending| {
                pending.borrow_mut().remove(&token);
            });
        }
    }
}

fn deliver_check_result(token: u64, result: UpdateCheckResult) {
    let callback = PENDING_CHECKS.with(|pending| pending.borrow_mut().remove(&token));
    if let Some(callback) = callback {
        callback(result);
    }
}

fn parse_allowed_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|error| format!("invalid update URL: {error}"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("update URL must not contain credentials".to_owned());
    }
    if url.scheme() == "https" && url.host().is_some() {
        return Ok(url);
    }
    if is_loopback(&url) {
        return Ok(url);
    }
    Err("update URL must use HTTPS".to_owned())
}

fn is_loopback(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && match url.host() {
            Some(Host::Ipv4(address)) => address.is_loopback(),
            Some(Host::Ipv6(address)) => address.is_loopback(),
            Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
            None => false,
        }
}

fn download_url_for(base_url: &str, version: &str, asset: Option<&Asset>) -> String {
    let trimmed = base_url.trim_end_matches('/');
    if let Some(prefix) = trimmed.strip_suffix("/releases/latest/download") {
        match asset {
            Some(asset) => format!("{prefix}/releases/download/v{version}/{}", asset.name),
            None => format!("{prefix}/releases/tag/v{version}"),
        }
    } else {
        match asset {
            Some(asset) => format!("{trimmed}/{}", asset.name),
            None => trimmed.to_owned(),
        }
    }
}

fn fetch_pair(
    manifest_url: &Url,
    signature_url: &Url,
    allow_loopback_redirects: bool,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("could not initialize HTTP runtime: {error}"))?;

    let client = {
        let _context = runtime.enter();
        let builder = Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TOTAL_TIMEOUT)
            .redirect(Policy::custom(move |attempt| {
                if attempt.previous().len() >= MAX_REDIRECTS {
                    return attempt.stop();
                }
                let target = attempt.url();
                let no_credentials = target.username().is_empty() && target.password().is_none();
                let scheme_ok = (target.scheme() == "https" && target.host().is_some())
                    || (allow_loopback_redirects && is_loopback(target));
                if no_credentials && scheme_ok {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .referer(false)
            .user_agent(concat!(
                "MercuryBrowser/",
                env!("CARGO_PKG_VERSION"),
                " (update-checker)"
            ));

        mercury_proxy::apply_process_proxy(builder)
            .and_then(reqwest::ClientBuilder::build)
            .map_err(|error| format!("could not build HTTP client: {error}"))?
    };

    runtime.block_on(async {
        let manifest = fetch_bounded(&client, manifest_url, MAX_MANIFEST_BYTES)
            .await
            .map_err(|error| format!("update.json: {error}"))?;
        let signature = fetch_bounded(&client, signature_url, MAX_TEXT_BYTES)
            .await
            .map_err(|error| format!("update.json.minisig: {error}"))?;
        Ok((manifest, signature))
    })
}

async fn fetch_bounded(client: &Client, url: &Url, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|error| format!("network error: {error}"))?;

    let status = response.status();
    if status != StatusCode::OK {
        return Err(format!("server answered with HTTP {}", status.as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err(format!("response exceeded {max_bytes} bytes"));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("network error: {error}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("response exceeded {max_bytes} bytes"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;

    use mercury_release::{Release, generate_unencrypted_keypair, manifest_json, sign_manifest};

    use super::*;

    const DIGEST_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const DIGEST_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    #[derive(Clone)]
    struct Reply {
        status: u16,
        body: Vec<u8>,
        send_content_length: bool,
    }

    impl Reply {
        fn ok(body: impl Into<Vec<u8>>) -> Self {
            Self {
                status: 200,
                body: body.into(),
                send_content_length: true,
            }
        }

        fn ok_without_content_length(body: impl Into<Vec<u8>>) -> Self {
            Self {
                status: 200,
                body: body.into(),
                send_content_length: false,
            }
        }

        fn status(status: u16) -> Self {
            Self {
                status,
                body: Vec::new(),
                send_content_length: true,
            }
        }
    }

    struct LoopbackServer {
        addr: SocketAddr,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl LoopbackServer {
        fn start(routes: HashMap<String, Reply>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            listener.set_nonblocking(true).expect("non-blocking");
            let addr = listener.local_addr().expect("local addr");
            let stop = Arc::new(AtomicBool::new(false));
            let routes = Arc::new(Mutex::new(routes));
            let thread = {
                let stop = Arc::clone(&stop);
                let routes = Arc::clone(&routes);
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                let routes = Arc::clone(&routes);
                                std::thread::spawn(move || serve(stream, &routes));
                            }
                            Err(_) => std::thread::sleep(Duration::from_millis(5)),
                        }
                    }
                })
            };
            Self {
                addr,
                stop,
                thread: Some(thread),
            }
        }

        fn base_url(&self) -> String {
            format!("http://{}", self.addr)
        }
    }

    impl Drop for LoopbackServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn serve(mut stream: TcpStream, routes: &Mutex<HashMap<String, Reply>>) {
        let _ = stream.set_nonblocking(false);
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            return;
        }
        let path = request_line
            .split_whitespace()
            .nth(1)
            .unwrap_or("/")
            .to_owned();
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                break;
            }
        }
        let reply = routes
            .lock()
            .unwrap()
            .get(&path)
            .cloned()
            .unwrap_or_else(|| Reply::status(404));
        let mut head = format!("HTTP/1.1 {} OK\r\nConnection: close\r\n", reply.status);
        if reply.send_content_length {
            head.push_str(&format!("Content-Length: {}\r\n", reply.body.len()));
        }
        head.push_str("\r\n");
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&reply.body);
        let _ = stream.flush();
    }

    fn signed_fixture(version: &str) -> (String, String, String) {
        let (public, secret) = generate_unencrypted_keypair().expect("keypair");
        let release = Release {
            version: version.to_owned(),
            published: "2026-12-20".to_owned(),
            platforms: vec![
                (
                    "macos-arm64".to_owned(),
                    Asset {
                        name: format!("Mercury-Browser-{version}-macos-arm64.dmg"),
                        sha256: DIGEST_A.to_owned(),
                        size: 123_456_789,
                    },
                ),
                (
                    "linux-x86_64".to_owned(),
                    Asset {
                        name: format!("mercury-browser-{version}-linux-x86_64.tar.gz"),
                        sha256: DIGEST_B.to_owned(),
                        size: 98_765_432,
                    },
                ),
            ],
        };
        let manifest = manifest_json(&release).expect("manifest");
        let signature = sign_manifest(manifest.as_bytes(), version, &secret, None).expect("sign");
        (manifest, signature, public)
    }

    fn routes_for(manifest: Reply, signature: Reply) -> HashMap<String, Reply> {
        let mut routes = HashMap::new();
        routes.insert("/update.json".to_owned(), manifest);
        routes.insert("/update.json.minisig".to_owned(), signature);
        routes
    }

    #[test]
    fn embedded_public_key_is_valid_minisign_box() {
        assert!(!UPDATE_PUBLIC_KEYS.is_empty());
        for key in UPDATE_PUBLIC_KEYS {
            let lines: Vec<&str> = key
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            assert_eq!(lines.len(), 2);
            assert!(lines[0].starts_with("untrusted comment:"));
            assert!(lines[1].starts_with("RW"));
            let err = mercury_release::verify_signed_manifest(b"{}", "not-a-sig", key).unwrap_err();
            assert!(
                matches!(err, ReleaseError::Signature(_)),
                "expected signature parse failure after valid public key parse, got {err:?}"
            );
        }
    }

    #[test]
    fn newer_signed_update_returns_update_available() {
        let (manifest, signature, public) = signed_fixture("0.3.0");
        let server = LoopbackServer::start(routes_for(
            Reply::ok(manifest.into_bytes()),
            Reply::ok(signature.into_bytes()),
        ));

        let result = check_from_base_url(&server.base_url(), &public, "0.2.0", "macos-arm64");
        assert_eq!(
            result,
            UpdateCheckResult::UpdateAvailable {
                version: "0.3.0".to_owned(),
                download_url: format!(
                    "{}/Mercury-Browser-0.3.0-macos-arm64.dmg",
                    server.base_url()
                ),
                asset_name: Some("Mercury-Browser-0.3.0-macos-arm64.dmg".to_owned()),
                sha256: Some(DIGEST_A.to_owned()),
            }
        );

        // Missing platform still reports the verified update with no asset digest.
        let missing = check_from_base_url(&server.base_url(), &public, "0.2.0", "windows-x86_64");
        assert_eq!(
            missing,
            UpdateCheckResult::UpdateAvailable {
                version: "0.3.0".to_owned(),
                download_url: server.base_url(),
                asset_name: None,
                sha256: None,
            }
        );
    }

    #[test]
    fn same_signed_version_returns_up_to_date() {
        let (manifest, signature, public) = signed_fixture("0.2.0");
        let server = LoopbackServer::start(routes_for(
            Reply::ok(manifest.into_bytes()),
            Reply::ok(signature.into_bytes()),
        ));

        let result = check_from_base_url(&server.base_url(), &public, "0.2.0", "macos-arm64");
        assert_eq!(result, UpdateCheckResult::UpToDate);
    }

    #[test]
    fn downgrade_or_replay_is_refused() {
        let (manifest, signature, public) = signed_fixture("0.1.0");
        let server = LoopbackServer::start(routes_for(
            Reply::ok(manifest.into_bytes()),
            Reply::ok(signature.into_bytes()),
        ));

        let result = check_from_base_url(&server.base_url(), &public, "0.2.0", "macos-arm64");
        assert!(
            matches!(result, UpdateCheckResult::Failed(_)),
            "expected downgrade refusal, got {result:?}"
        );
    }

    #[test]
    fn wrong_public_key_is_refused() {
        let (manifest, signature, _public) = signed_fixture("0.3.0");
        let (other_public, _) = generate_unencrypted_keypair().expect("other keypair");
        let server = LoopbackServer::start(routes_for(
            Reply::ok(manifest.into_bytes()),
            Reply::ok(signature.into_bytes()),
        ));

        let result = check_from_base_url(&server.base_url(), &other_public, "0.2.0", "macos-arm64");
        assert!(
            matches!(result, UpdateCheckResult::Failed(_)),
            "expected wrong-key refusal, got {result:?}"
        );
    }

    #[test]
    fn tampered_manifest_is_refused() {
        let (manifest, signature, public) = signed_fixture("0.3.0");
        let tampered = manifest.replace("123456789", "123456788");
        let server = LoopbackServer::start(routes_for(
            Reply::ok(tampered.into_bytes()),
            Reply::ok(signature.into_bytes()),
        ));

        let result = check_from_base_url(&server.base_url(), &public, "0.2.0", "macos-arm64");
        assert!(
            matches!(result, UpdateCheckResult::Failed(_)),
            "expected tampered-manifest refusal, got {result:?}"
        );
    }

    #[test]
    fn tampered_signature_is_refused() {
        let (manifest, signature, public) = signed_fixture("0.3.0");
        let tampered_sig = signature.replace("update 0.3.0", "update 0.9.9");
        let server = LoopbackServer::start(routes_for(
            Reply::ok(manifest.into_bytes()),
            Reply::ok(tampered_sig.into_bytes()),
        ));

        let result = check_from_base_url(&server.base_url(), &public, "0.2.0", "macos-arm64");
        assert!(
            matches!(result, UpdateCheckResult::Failed(_)),
            "expected tampered-signature refusal, got {result:?}"
        );
    }

    #[test]
    fn oversized_manifest_and_signature_are_refused() {
        let (manifest, signature, public) = signed_fixture("0.3.0");

        // Manifest > 64 KiB with Content-Length header.
        let huge = vec![b' '; MAX_MANIFEST_BYTES + 1];
        let server = LoopbackServer::start(routes_for(
            Reply::ok(huge.clone()),
            Reply::ok(signature.as_bytes().to_vec()),
        ));
        let result = check_from_base_url(&server.base_url(), &public, "0.2.0", "macos-arm64");
        assert!(
            matches!(result, UpdateCheckResult::Failed(ref msg) if msg.contains("exceeded")),
            "expected size refusal, got {result:?}"
        );

        // Manifest > 64 KiB streamed without Content-Length header.
        let streamed_server = LoopbackServer::start(routes_for(
            Reply::ok_without_content_length(huge),
            Reply::ok(signature.as_bytes().to_vec()),
        ));
        let streamed =
            check_from_base_url(&streamed_server.base_url(), &public, "0.2.0", "macos-arm64");
        assert!(
            matches!(streamed, UpdateCheckResult::Failed(ref msg) if msg.contains("exceeded")),
            "expected streamed size refusal, got {streamed:?}"
        );

        // Signature > 4 KiB.
        let huge_sig = vec![b'x'; MAX_TEXT_BYTES + 1];
        let sig_server = LoopbackServer::start(routes_for(
            Reply::ok(manifest.into_bytes()),
            Reply::ok(huge_sig),
        ));
        let sig_result =
            check_from_base_url(&sig_server.base_url(), &public, "0.2.0", "macos-arm64");
        assert!(
            matches!(sig_result, UpdateCheckResult::Failed(ref msg) if msg.contains("exceeded")),
            "expected signature size refusal, got {sig_result:?}"
        );
    }

    #[test]
    fn http_404_and_network_errors_fail_closed() {
        let (_, _, public) = signed_fixture("0.3.0");
        let server = LoopbackServer::start(HashMap::new());
        let not_found = check_from_base_url(&server.base_url(), &public, "0.2.0", "macos-arm64");
        assert!(
            matches!(not_found, UpdateCheckResult::Failed(ref msg) if msg.contains("404")),
            "expected 404 failure, got {not_found:?}"
        );

        // Bind then drop a listener to get an unused loopback port for a deterministic refusal.
        let closed_port = {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
            listener.local_addr().expect("local addr").port()
        };
        let network_err = check_from_base_url(
            &format!("http://127.0.0.1:{closed_port}"),
            &public,
            "0.2.0",
            "macos-arm64",
        );
        assert!(
            matches!(network_err, UpdateCheckResult::Failed(_)),
            "expected network error, got {network_err:?}"
        );
    }

    #[test]
    fn should_auto_check_suppresses_automated_private_and_disabled_runs() {
        assert!(should_auto_check(true, false, false));
        assert!(!should_auto_check(false, false, false));
        assert!(!should_auto_check(true, true, false));
        assert!(!should_auto_check(true, false, true));
        assert!(!should_auto_check(true, true, true));
        assert!(!should_auto_check(false, true, false));
        assert!(!should_auto_check(false, false, true));
        assert!(!should_auto_check(false, true, true));
    }

    #[test]
    fn release_download_urls_pin_to_verified_tag() {
        let asset = Asset {
            name: "Mercury-Browser-0.3.0-macos-arm64.dmg".to_owned(),
            sha256: DIGEST_A.to_owned(),
            size: 123,
        };
        assert_eq!(
            download_url_for(RELEASES_BASE_URL, "0.3.0", Some(&asset)),
            "https://github.com/thepigdestroyer/mercury-browser/releases/download/v0.3.0/Mercury-Browser-0.3.0-macos-arm64.dmg"
        );
        assert_eq!(
            download_url_for(RELEASES_BASE_URL, "0.3.0", None),
            "https://github.com/thepigdestroyer/mercury-browser/releases/tag/v0.3.0"
        );
    }
}
