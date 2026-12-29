# Patched servo 0.9.0

This directory vendors `servo` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`5de0c1cc3153484a47e50d950e9e03c2b9137e38bb18914005bdb0b141973e4f`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/servo`,
plus Mercury's changes in `third_party/patches/servo.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

Changes made by lane K0 (engine base, 19 Nov 2026), part of the Mercury message scaffold (R14 section 3.4).

### Delegate hooks for the Mercury messages — `lib.rs`, `servo.rs`, `servo_delegate.rs`, `webview_delegate.rs`, new `mercury/mod.rs`

- **What:** `WebViewDelegate::notify_mercury_message(&self, WebView, MercuryEmbedderMsg)` and
  `ServoDelegate::notify_mercury_message(&self, MercuryEmbedderMsg)`, both defaulted no-ops. `servo.rs` has two arms,
  in `handle_embedder_message` (`EmbedderMsg::Mercury`) and `handle_constellation_embedder_message`
  (`ConstellationToEmbedderMsg::Mercury`), that look the web view up and call `mercury::deliver`. `mercury/mod.rs` (new) has
  `deliver` (the web view's delegate when the web view exists, else the `ServoDelegate`, with one `debug!` naming the
  variant path when the web view is gone), `Servo::send_mercury_message(MercuryEmbedderToConstellation)` (sends
  `EmbedderToConstellationMessage::Mercury`; an inherent `impl Servo` there, so `servo.rs` has no hook line for it) and a
  re-export of the constellation-side lane types. `lib.rs`: `#[path = "mercury/mod.rs"] mod mercury_delivery;` (not named `mercury`: `pub use embedder_traits::*` re-exports that crate's `mercury` module, which a private module of the same name hides) and `pub use crate::mercury_delivery::*;` (the embedder
  side, `MercuryEmbedderMsg` and `CoreMsg`, already arrives through `pub use embedder_traits::*`).
- **Why:** one path from the engine to Mercury's delegates and back for every lane; `ServoInner` is private to `servo.rs`,
  so `deliver` takes what it needs as arguments.
- **Tested by:** two unit tests of `deliver` in `mercury/mod.rs` (no web view; web view gone):
  they need a compiled `servo` crate and cargo refuses `-p servo` from the Mercury workspace (dev-dependencies), so they have not been run; `talaria-servo`'s `mercury_messages` tests cover the router behind the delegate hooks, not `deliver` itself; the first message sent by a lane is its end-to-end test.
- **Drop when:** never needed upstream; keep until Mercury stops patching Servo's message enums.

Changes made by lane a11y-1 (21 Nov 2026).

### A child document's tree is never grafted as the page — `webview.rs`

- **What:** `WebView::process_accessibility_tree_update` treats an update with a newer epoch as a new top-level document
  and grafts its tree as the page. An update whose epoch carries the child-document flag
  (`embedder_traits::top_level_epoch_of_child_document`) is passed to the delegate unchanged, or dropped when its
  top-level document is already replaced.
- **Why:** an iframe's first update can arrive before the page's own.
- **Tested by:** `crates/talaria-servo/tests/a11y_frames.rs` (ignored, needs a GL context).
- **Drop when:** upstream distinguishes child documents' updates.
Changes made by lane txt-1 (text, 21 Nov 2026).

### IME sequences and the state messages — `tests/mercury_ime.rs` (new), `tests/input_methods.rs`, `tests/common/mod.rs`, `tests/rustfmt.toml` (new)

- **What:** `tests/input_methods.rs` (Servo's own file) gets only the test of servo/servo#49400 (`test_commit_without_composition`).
  The rest is in the new `tests/mercury_ime.rs`, so that a Servo bump does not conflict with it: its own harness (a copy of
  `InputMethodTest` with a Servo that has `execCommand` on, helpers for marked text and commit) and 25 tests for Pinyin in
  `<input>`, `<textarea>` and `contenteditable`, Japanese clauses with a selected clause, Korean (marked text replaced in place),
  a dead key, cancel (`Commit("")` and `SetMarkedText("")`), `Dismissed`, `InsertText` with and without a replacement (a current
  sequence, a stale one, changed text, past the end, inside a surrogate pair), `beforeinput` `preventDefault` during a
  composition, a composition left behind by a focus change, and the state messages (on focus, typing, selection change, `None`
  on blur, no text for a password, a 4,096-unit window for a long text, no message for a reflow that changed nothing about the
  field, a document id on every state and on every "cleared" message, an iframe's field). `tests/common/mod.rs` records every
  `TextMsg::InputState` and `TextMsg::InputCleared` that arrives through `notify_mercury_message`. The tests use a
  `SoftwareRenderingContext` and no window. `tests/rustfmt.toml` is Servo's own rustfmt configuration, so that `cargo fmt --all`
  (which formats the test files through `crates/mercury-engine-tests`) leaves the upstream test files alone.
- **Why:** the engine side of EB11 had no test of its own.
- **Tested by (how they run):** `servo` has dev-dependencies and is not a workspace member, so cargo refuses `cargo test -p servo`,
  and `--manifest-path third_party/servo/Cargo.toml` would resolve the published, unpatched sibling crates. The workspace member
  `crates/mercury-engine-tests` has `[[test]]` targets that point at these files and builds them against the patched crates:
  **`make engine-tests`** (needs GStreamer; no window; `scripts/ci/engine-tests.sh` runs each test in a process of its own, because
  Servo keeps its options in a process-wide `OnceLock` and a second engine in a process panics with "Already initialized").
  `test = false` keeps them out of `make test`. Two hook lines in `tests/common/mod.rs`: the patched `servo-default-resources` does
  not register its resource reader (the browser registers its own), so the test binary registers Servo's default one
  (`submit_resource_reader!`; without it the engine panics with "No resource reader registered" on its constellation thread and
  the test hangs), and `ServoTest::spin` fails after two minutes instead of spinning forever.
- **Drop when:** the #49400 test at the bump that contains it; the rest stays.

Changes made by lane txt-1b (text follow-ups, 9 Dec 2026).

### List renumbering on a script change — `tests/mercury_lists.rs` (new)

- **What:** a new engine test file (target `mercury_lists` in `crates/mercury-engine-tests`, run by `make engine-tests`): a page
  whose `<li id="item">` shows `counter(list-item)` in `::before` is loaded, then `start`, `reversed` and `<li value>` are set by
  script; the x of the text after the number (a `<span>` in a plain list item, pushed right when the `::before` marker
  gets wider) must change each time. It covers the `attribute_mutated`
  hooks of `servo-script` (`htmlolistelement.rs`, `htmllielement.rs`; see `servo-script/MERCURY.md`) and the counter pass's
  dirty scan (`servo-layout/MERCURY.md`).
- **Why:** `<ol start>` and friends changed by script used to keep the old numbers.
- **Drop when:** never (it tests Mercury's counter pass; it goes with it).

Changes made by lane net-1 (21 Nov 2026).

### The net lane's channel, the rewrite answer and the policy re-export — `servo.rs`, `lib.rs`, `webview_delegate.rs`

- **What:** `handle_net_embedder_message` (0.8.0 line about 531) has one arm for `NetToEmbedderMsg::Mercury`, which calls K0's
  `mercury::deliver` (the net thread's channel was not part of the scaffold). `lib.rs` re-exports `net::net_policy::{NetPolicy,
  NetPolicyStats, SiteKey}` for Mercury. `webview_delegate.rs` has `WebResourceLoad::rewrite(self, WebResourceRewrite)` (EC37, the
  answer that changes the URL or headers and lets the load go on), the test literal of `WebResourceRequest` takes the three new
  fields, and there is one new test.
- **Why:** Mercury sets the network policy and receives the mixed-content report (EC5, EC17, EC37).
- **Tested by:** `webview_delegate`'s `test_web_resource_load_rewrite` (needs this crate's dev-dependencies, so it is run on a Servo
  upgrade, not in `make test`) and `talaria-servo`'s `net_messages` tests.
- **Drop when:** the scaffold is dropped and Servo has equivalents.

### The network manager exposes HSTS and certificate-exception removal (site-data lane) — `network_manager.rs`

- **What:** `NetworkManager::hsts_hosts()` (both browsing contexts, sorted and de-duplicated),
  `clear_hsts_host(host)` and `revoke_certificate_exception(host)`, each forwarding to the public and private
  `ResourceThreads`.
- **Why:** the Site data viewer (W2-17) removes one HSTS host, all of them, or one certificate exception.
- **Tested by:** `talaria-servo` compiles these wrappers; the behaviour is tested in
  `third_party/servo-net/tests/hsts.rs` (`make test-servo-net`).
- **Drop when:** Servo offers HSTS-list inspection and mutation in its embedder API.

Changes made by lane devtools-source (10 Dec 2026), for the Develop menu's remote debugging (M3).

### A handle that stops the devtools server while the engine runs — `servo.rs`, `lib.rs`, new `mercury_devtools.rs`

- **What:** `mercury_devtools.rs` (new) defines `DevtoolsShutdown`, a clonable handle around the
  devtools server (see `third_party/servo-devtools/MERCURY.md`). `ServoInner` keeps one
  (`devtools_shutdown`, set from `start_server` in `Servo::new`), and
  `Servo::devtools_shutdown()` returns it so the embedder can stop the server after start-up.
  `lib.rs` declares the module and re-exports the type.
- **Why:** Mercury's developer setting can be turned off while the browser runs; turning it off
  must stop the listener and disconnect allowed clients at once, not at the next start.
- **Upstream:** `servo.rs` `Servo::new` (the devtools server start, line ~1057), `ServoInner`
  (line ~258) and the `devtools_shutdown` method after `set_preference`; `lib.rs` module list.
- **Tested by:** `crates/talaria-servo/tests/devtools_engine.rs`
  (`a_client_connection_is_asked_about_and_denied_or_allowed`, ignored, real engine), and the
  handle's own tests in `crates/talaria-servo/src/devtools.rs`.
- **Drop when:** upstream gives the embedder a way to stop the devtools server.

Changes made by lane url-clean (26 Nov 2026).

### Allowing a navigation to a rewritten address — `webview_delegate.rs`

- **What:** `NavigationRequest::allow_rewritten(self, url: Url)`. It sends `CoreEmbedderMsg::RewriteNavigation` and then the allow response on the same channel, so the constellation applies the rewrite before it approves the navigation. `NavigationRequest` also carries the navigation's `method` and `is_top_level`, sent with `AllowNavigationRequest`, so the embedder only cleans a top-level GET.
- **Why:** the embedder's answer to `request_navigation` can change the address, not only allow or deny it.
- **Tested by:** the ignored engine test `crates/talaria-servo/tests/url_clean_engine.rs` (a POST form, a frame, a script navigation, a typed address). No unit test here (cargo refuses `-p servo`).
- **Drop when:** Servo offers a request-rewrite answer upstream.

Changes made by lane MED-7 (direct wave, 10 Dec 2026).

### A media-session action names its web view — `webview.rs`

- **What:** `WebView::notify_media_session_action_event` sends
  `EmbedderToConstellationMessage::MediaSessionAction(self.id(), event)` instead of the action alone.
- **Why:** the constellation could not tell which tab a play/pause/next action came from, so it sent
  it to whichever tab had reported last.
- **Tested by:** `cargo check` of the engine consumers; the routing is unit-tested in
  `servo-constellation-traits` (`cargo test -p servo-constellation-traits media_session`). The
  ignored engine test of the plan is not in this branch (it needs a GL context).
- **Drop when:** upstream Servo addresses media-session actions to their web view.
## Changes made by lane ext-engine-a (9-10 Dec 2026)

### The ext lane's embedder API (EE24, EE31) — `mercury/ext.rs` (new), `mercury/mod.rs`, `webview.rs`, `javascript_evaluator.rs`

- **What:** `WebView::frames`, `WebView::evaluate_javascript_in_frame`,
  `WebView::dispatch_extension_event` and `WebView::answer_extension_api_call`; the private table
  that answers `frames()` requests (in `mercury/ext.rs`, keyed by a process-unique id, so
  `deliver` runs the callback and never the delegate); `JavaScriptEvaluator::evaluate_in_frame`
  for the targeted evaluation. `WebView::servo()` becomes `pub(crate)` so the new file can reach
  the `Servo`; one `mod ext;` line in `mercury/mod.rs`.
- **Why:** R14e EE24/EE31: Mercury's shell needs to ask a web view for its frames, evaluate in one
  frame and world, deliver events and answer bridge calls.
- **Tested by:** `crates/talaria-servo/tests/ext_engine.rs` (ignored, needs a GL context); the
  frame-tree and evaluation paths have not been run in a window.
### Rich clipboard, picker controls and `fill_input` — `clipboard_delegate.rs`, `webview_delegate.rs`, `webview.rs`, `lib.rs`, `mercury/mod.rs`

- **What:** `ClipboardDelegate` gains `set_items`/`get_items`, which take the new `ClipboardWriteRequest`/`ClipboardReadRequest`
  wrappers. Both refuse on `Drop`, so a dropped request never leaves the caller waiting. The defaults refuse with
  `Unavailable`, so an embedder that does not implement them keeps the string-only behaviour. `deliver` routes
  `TextMsg::ClipboardWrite`/`ClipboardRead` to the web view's clipboard delegate, and refuses them with `NotAllowed` when no
  web view exists. `EmbedderControl` gains `DateTimePicker` (replied with `DateTimePicker::submit`, `Drop` cancels) and
  `ValidationBubble` (no reply), both exported from `lib.rs`. `WebView::fill_input` sends the `InputMethod` fill.
- **Why:** the browser needs the rich clipboard path, the date pickers and the field fill, which the string clipboard and the
  existing controls cannot carry.
- **Tested by:** `deliver_refuses_a_clipboard_request_without_a_web_view` in `mercury/mod.rs`. This test is written but not yet
  run: the `servo` crate is not a workspace member and cannot be tested with `cargo test -p servo`.
- **Drop when:** never needed upstream; keep with the scaffold.
Changes made by lane scr-1 (scrolling, 10 Dec 2026).

### Scrolling engine rows — `tests/mercury_scrolling.rs` (new)

- **What:** 14 headless-webview rows for ED20 (smooth scrolling: `scroll-behavior: smooth`, `behavior: 'smooth'`,
  clamping, an interrupted animation, a user scroll cancelling it, a removed element stopping it, one `scrollend`, the
  pref off meaning instant) and ED21 (scroll anchoring: content inserted above the viewport, inner scrollers, script
  scrolls not re-anchored, a removed anchor not jumping, the pref off not anchoring). Kept out of Servo's own test
  files so that a Servo bump does not conflict with them; built through `crates/mercury-engine-tests`
  (`[[test]] name = "mercury_scrolling"`) and run by `make engine-tests` (`scripts/ci/engine-tests.sh`, one test per
  process, since Servo allows one engine per process).
- **Why:** Mercury's scrolling spans servo-script, servo-layout and servo-config; only a real engine run proves the
  pieces together.
- **Tested by:** itself: `make engine-tests`, 14 rows, 0 failed.
- **Gap:** the `overflow-anchor: none` exclusion row waits for Stylo to be vendored (OD-10, T5).
- **Drop when:** the rows are ported to Servo's own `tests/` upstream, or Mercury stops patching these crates.
## Changes made by lane page-1 (page lifecycle, scaffold)

### The page lane's embedder API — `mercury/page.rs`, `servo.rs`, `webview_delegate.rs`

- **What:** `mercury/page.rs` adds the `WebView` page methods (`stop_loading`, `permit_unload` -> request id,
  `reload_bypassing_cache`, `load_with_policy`), `NavigationRequest::pipeline_id` and
  `allow_with_policy`, `PermissionRequest::pipeline_id` and `SimpleDialog::pipeline_id`. `servo.rs`:
  `ServoBuilder::wake_lock_delegate` (default `DefaultWakeLockDelegate`) and the permission arms bind the requesting
  pipeline. `webview_delegate.rs`: `PermissionRequest` gets `requested_pipeline`. `lib.rs` re-exports `PipelineId` (the
  page lane registry's key), and `webview.rs` makes `WebView::servo` crate-visible for the lane file.
- **Why:** Mercury's embedder needs the page lane's calls and the requesting pipeline of a request. The 30-second
  timeout of an unload question is the constellation's (`UnloadTracker` in `servo-constellation-traits`).
- **Tested by:** `cargo check`; the `mercury_page` engine tests.
- **Drop when:** the scaffold is dropped and Servo has equivalents.
### Site-data kinds and the HTTP cache behind them — `site_data_manager.rs`, `network_manager.rs`

- **What:** `StorageType` gains the bits `IndexedDb`, `CacheStorage`, `HttpCache` and `ServiceWorkers`;
  `SiteDataManager::clear_site_data` clears the client-side storage kinds through
  `StorageThreads::clear_client_storage_for_sites` and the HTTP cache through
  `ResourceThreads::clear_cache_for_sites`. `NetworkManager` gains `clear_cache_for_sites`,
  `store_http_cache_to_disk`, and the certificate-exception `list`/`revoke`/`restore` that go to both network stacks
  (each revoke rebuilds that stack's HTTP client). `site_data` lists a synthetic partition origin under the site of the
  host it holds. `site_data` also asks both client-storage threads for origins with databases so that
  sites with no cookies or web storage still appear in Settings and can be cleared.
- **Why:** EC11 (clear every kind of site data) and EF11 (store the HTTP cache at quit).
- **Tested by:** `servo-storage/tests` for the clearing itself, `servo-net/tests/http_cache.rs` for the cache, and
  `talaria-servo`'s tests for the flags the shell passes.
- **Drop when:** Servo implements full site-data clearing itself.
Changes made by lane sbx-1 (content sandbox, 26 Nov 2026), R14 EC1.

### The content process enters the embedder's sandbox on macOS — `servo.rs`

- **What:** on macOS, `create_sandbox()` starts GStreamer (`media_platform::init()` and `ServoMedia::get()`, under a
  20 s watchdog that exits 70), then calls `embedder_traits::enter_content_sandbox()` and exits 70 on failure, instead of
  gaol. The gaol `create_sandbox`, its `gaol` import and its `content_process_sandbox_profile` import exclude macOS. The
  call site (`if opts::get().sandbox { create_sandbox() }`) is unchanged, so with the sandbox off nothing runs.
- **Why:** macOS content confinement is the Seatbelt profile in `profiles/content.sb`, applied through the embedder's
  registered sandbox (`submit_content_sandbox!`), not gaol. GStreamer must be warm before the sandbox, per D7.
- **Tested by:** `cargo test --release -p servo-embedder-traits mercury::sandbox` (the fail-closed default and the
  registry lookup); the content-process behaviour is tested in `crates/mercury-sandbox/tests/process_*.rs` through the
  crate's own API. This crate itself is not compiled by its tests (see the `servo` entry above).
- **Drop when:** never needed upstream; keep until the content sandbox moves out of Mercury's embedder.

## Changes: paint tests (lane visual-fixes, 30 Dec 2026)

- **What:** new `tests/mercury_paint.rs`, which checks painted pixels for `mask-image` and for page styles on inline SVG.
- **Also:** `tests/common/mod.rs` handles the two controls that Mercury adds, without which no engine test compiled. The
  picker tests click like a user does, as a picker needs a user activation, and `reload_bypass` no longer counts the
  request for `/favicon.ico`.
- **Tested by:** `make engine-tests` runs it.
- **Drop when:** the `servo-layout` and `servo-script` changes it covers are dropped.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo.patch` and this directory
once Mercury no longer needs to change the crate.
