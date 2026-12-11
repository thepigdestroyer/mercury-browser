# Patched servo-net-traits 0.8.0

This directory vendors `servo-net-traits` 0.8.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`80e6ac24573425319af0ac9dbc3ec7eec925b9da656902a15815506fd5e3e417`), built from https://github.com/servo/servo at commit
`4e136d8ef31b7c4748fbfac606ca463f3efd7537`, path `components/shared/net`,
plus Mercury's changes in `third_party/patches/servo-net-traits.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-net-traits` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

Changes made by lane net-1 (21 Nov 2026; third-party cookies and the request path).

### `document.cookie` carries the document's site — `lib.rs`

- **What:** two new `CoreResourceMsg` variants after `GetCookieStringForUrl` (0.8.0 line about 812):
  `GetCookieStringForDocument(ServoUrl, NetworkPartitionKey, Option<WebViewId>, GenericSender<Option<String>>, CookieSource)`
  and `SetCookiesForDocument(ServoUrl, NetworkPartitionKey, Option<WebViewId>, Vec<Serde<Cookie<'static>>>, CookieSource)`.
  The old variants stay, unfiltered, for WebDriver and the tests.
- **Why:** the resource thread has to know which top-level site a document belongs to before it can block a third-party
  `document.cookie` (EC5, EC6). The old messages carry the URL only.
- **Tested by:** `servo-net/tests/cookie_policy.rs` (blocked and allowed document reads and writes, over the real
  resource thread); `servo-script` sends them from `Document::GetCookie` and `SetCookie`.
- **Drop when:** Servo filters `document.cookie` by site itself (PR #44469 is the only upstream work on it and does not
  cover it).

### Who started a navigation — `request.rs`

- **What:** `RequestClient` gets `browser_initiated_navigation: bool` (0.8.0 line about 234), set by
  `servo-script/navigation.rs` for a load that did not come from a script (a typed address, a reload, a history traversal,
  WebDriver) and false in every other client.
- **Why:** the client's origin is opaque both for a typed address and for a script that navigates from a sandboxed frame or a
  `data:` document, so the network policy could not tell them apart and sent `SameSite=Strict` cookies on both (net-1 review,
  finding 2).
- **Tested by:** `servo-net/tests/cookie_policy.rs` (`a_script_navigation_from_an_opaque_origin_is_not_a_typed_address`).
- **Drop when:** Servo distinguishes user-initiated navigations from script ones in the request.

### Closing a site's HTTP cache entries and writing the cache to disk — `lib.rs`

- **What:** `CoreResourceMsg` gains `ClearCacheForSites(Vec<String>, GenericSender<()>)` and
  `StoreCacheToDisk(GenericSender<()>)`, and `ResourceThreads` gains `clear_cache_for_sites(&[&str])` and
  `store_cache_to_disk()` beside `clear_cache`.
- **Why:** the embedding layer must clear one site's HTTP cache (EC11) and persist the cache at quit (EF11).
- **Tested by:** the engine side in `servo-net/tests/http_cache.rs`; the shell side in `talaria-servo`.
- **Drop when:** Servo has the same messages (its #49033 has the store one).

### The certificate exceptions of the network state, for the shell (EC27) — `lib.rs`

Made by lane net-2 (2026-12-10). **What:** `CoreResourceMsg` gains
`CertificateExceptions(GenericSender<Vec<(String, [u8; 32])>>)`,
`RevokeCertificateException(String, GenericSender<usize>)` and
`RestoreCertificateException(String, Vec<u8>, GenericSender<Result<(), String>>)`; `ResourceThreads` gains
`certificate_exceptions()`, `revoke_certificate_exception(host)` and
`restore_certificate_exception(host, certificate)`. The list is the host and the SHA-256 of the accepted
certificate DER (never the certificate); a restore refusal is its stable code string.
**Why:** the browser cannot reach the network thread's `HttpState` any other way, and revoking with effect
is EC27. **Tested by:** the engine side in `servo-net/tests/certificate_exceptions.rs`; the shell side in
`talaria-servo`.
**Drop when:** Servo exposes certificate exceptions to the embedder itself.

### The ancestor chain of a document for SameSite (EC6b) — `request.rs`

Made by lane net-2 (2026-12-10). **What:** `RequestClient` gets `cross_site_ancestor: bool`
(`#[serde(default)]`, 0.8.0 line about 241): true when an ancestor of the document is on another site than it is.
Set by `servo-script` (`Document::cross_site_ancestor` for a window's requests,
`ScriptThread::cross_site_ancestor_of_load` for a nested navigation); false in every other client (workers inherit
nothing). `servo-net/mercury_cookies.rs` refuses `SameSite=Strict/Lax` cookies when it is set.
**Why:** the initiator-only comparison treated `a.test` framed by `b.test` inside a page of `a.test` as same-site.
**Tested by:** `servo-net/tests/cookie_policy.rs` (`a_frame_of_a_in_b_in_a_does_not_get_strict_cookies`,
`a_same_site_chain_still_gets_strict_cookies`, `a_typed_address_is_unaffected`).
**Drop when:** Servo implements the SameSite ancestor-chain check itself.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-net-traits.patch` and this directory
once Mercury no longer needs to change the crate.
