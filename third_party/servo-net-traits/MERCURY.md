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

### The Site data viewer's HSTS and certificate-exception messages (site-data lane) — `lib.rs`

- **What:** three `CoreResourceMsg` variants after `SetCookiesForDocument`:
  `ListHstsHosts(GenericSender<Vec<String>>)`, `ClearHstsHost(String)` and
  `RevokeCertificateException(String)`, and `ResourceThreads::{hsts_hosts, clear_hsts_host,
  revoke_certificate_exception}` to send them.
- **Why:** the Site data viewer (W2-17) lists and removes HSTS hosts and certificate exceptions
  through the existing resource-thread channel.
- **Tested by:** the handling in `servo-net/tests/hsts.rs` (`make test-servo-net`) and the
  `talaria-servo` wrappers.
- **Drop when:** Servo offers HSTS-list inspection and mutation in its embedder API.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-net-traits.patch` and this directory
once Mercury no longer needs to change the crate.
