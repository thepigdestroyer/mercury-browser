// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Password breach check using the Have I Been Pwned (HIBP) Pwned Passwords v2 k-anonymity API.
//!
//! Only the first 5 uppercase hex characters of the SHA-1 hash are ever transmitted over HTTPS
//! (with `Add-Padding: true` to obscure response sizes). Neither the plaintext password nor the
//! remaining 35 hex characters of the hash ever leave the device.

use std::time::Duration;

use reqwest::Client;
use reqwest::redirect::Policy;
use url::{Host, Url};

/// Official keyless HIBP k-anonymity range endpoint.
pub(crate) const HIBP_RANGE_BASE: &str = "https://api.pwnedpasswords.com/range";

/// Maximum response bytes accepted for one 5-hex-prefix range (~512 KiB).
const MAX_RANGE_BYTES: usize = 512 * 1024;

/// Result of checking one password against the HIBP k-anonymity range endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BreachResult {
    /// Not present in known data breaches (or matched a zero-count padding line).
    Safe,
    /// Found in known data breaches `count` times.
    Breached { count: u64 },
    /// Check could not be completed (network or server error).
    Failed(String),
}

/// Checks `password` synchronously against `base_url` (e.g. `HIBP_RANGE_BASE` or a loopback test
/// server) using k-anonymity (5-char SHA-1 prefix only).
pub(crate) fn check_password_with_base(base_url: &str, password: &str) -> BreachResult {
    if password.is_empty() {
        return BreachResult::Failed("Enter a password to check.".to_owned());
    }
    let hex = sha1_upper_hex(password.as_bytes());
    let (prefix, suffix) = hex.split_at(5);
    let url_str = format!("{}/{prefix}", base_url.trim_end_matches('/'));
    let url = match Url::parse(&url_str) {
        Ok(u) => u,
        Err(error) => return BreachResult::Failed(format!("invalid breach-check URL: {error}")),
    };
    let loopback = is_loopback(&url);
    if url.scheme() != "https" && !(loopback && url.scheme() == "http") {
        return BreachResult::Failed("breach-check endpoint must use HTTPS".to_owned());
    }

    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .redirect(Policy::none())
        .user_agent(format!("MercuryBrowser/{}", env!("CARGO_PKG_VERSION")));
    let builder = if loopback {
        builder.no_proxy()
    } else {
        match mercury_proxy::apply_process_proxy(builder) {
            Ok(b) => b,
            Err(error) => return BreachResult::Failed(format!("proxy error: {error}")),
        }
    };
    let client = match builder.build() {
        Ok(c) => c,
        Err(error) => return BreachResult::Failed(format!("HTTP client error: {error}")),
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(error) => return BreachResult::Failed(format!("runtime error: {error}")),
    };

    let body = rt.block_on(async {
        let response = client
            .get(url)
            .header("Add-Padding", "true")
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
        if bytes.len() > MAX_RANGE_BYTES {
            return Err("range response exceeded size cap".to_owned());
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| "invalid UTF-8 response".to_owned())
    });

    match body {
        Ok(text) => match_suffix_in_range(&text, suffix),
        Err(reason) => BreachResult::Failed(reason),
    }
}

/// Runs a k-anonymity HIBP check on a background thread and invokes `on_done` on the UI thread.
pub(crate) fn check_password_async(
    password: String,
    on_done: impl FnOnce(BreachResult) + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("mercury-hibp-check".to_owned())
        .spawn(move || {
            let result = check_password_with_base(HIBP_RANGE_BASE, &password);
            let _ = slint::invoke_from_event_loop(move || {
                let _slint = crate::callback_scope::InSlintCallback::enter();
                on_done(result);
            });
        });
}

fn match_suffix_in_range(range_body: &str, target_suffix: &str) -> BreachResult {
    for line in range_body.lines() {
        let Some((suffix, count_str)) = line.trim().split_once(':') else {
            continue;
        };
        if suffix.eq_ignore_ascii_case(target_suffix) {
            let count = count_str.trim().parse::<u64>().unwrap_or(0);
            if count > 0 {
                return BreachResult::Breached { count };
            }
            return BreachResult::Safe;
        }
    }
    BreachResult::Safe
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(h)) => h.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// RFC 3174 SHA-1 rendered as 40 uppercase hex characters (used solely for HIBP k-anonymity).
pub(crate) fn sha1_upper_hex(input: &[u8]) -> String {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(input.len() + 72);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.as_chunks::<64>().0 {
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    format!("{h0:08X}{h1:08X}{h2:08X}{h3:08X}{h4:08X}")
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn sha1_matches_known_hibp_vector() {
        // SHA-1("password") = 5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8
        assert_eq!(
            sha1_upper_hex(b"password"),
            "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8"
        );
    }

    #[test]
    fn k_anonymity_sends_only_five_char_prefix_and_detects_breach_and_padding() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen_requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_clone = Arc::clone(&seen_requests);
        std::thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    seen_clone.lock().unwrap().push(req);
                    let body = "1E4C9B93F3F0682250B6CF8331B7EE68FD8:9545824\r\n\
                                AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA:0\r\n";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });
        let base = format!("http://127.0.0.1:{port}/range");

        assert_eq!(
            check_password_with_base(&base, "password"),
            BreachResult::Breached { count: 9_545_824 }
        );
        assert_eq!(
            check_password_with_base(&base, "correct-horse-battery-staple-9999"),
            BreachResult::Safe
        );

        let reqs = seen_requests.lock().unwrap();
        assert!(reqs[0].starts_with("GET /range/5BAA6 "));
        assert!(!reqs[0].contains("1E4C9B93F3"));
        assert!(reqs[0].to_ascii_lowercase().contains("add-padding: true"));
    }
}
