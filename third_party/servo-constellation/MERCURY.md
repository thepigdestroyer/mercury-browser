# Patched servo-constellation 0.9.0

This directory vendors `servo-constellation` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`6adad68f2692691a0e4ac3db314c3b9128aa7db3d9720974bb192d7582589323`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/constellation`,
plus Mercury's changes in `third_party/patches/servo-constellation.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-constellation` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

Changes made by lane K0 (engine base, 19 Nov 2026), part of the Mercury message scaffold (R14 section 3.4).

### Router for the Mercury messages — `constellation.rs`, `embedder.rs`, `tracing.rs`, new `mercury/`

- **What:** `mercury/mod.rs` dispatches each message to one `impl Constellation` function per lane file
  (`mercury/{core,a11y,media,page,text}.rs`; `Core::Probe` only traces; the others are `match message {}` until a
  lane gives them variants). `constellation.rs` declares the module with `#[path = "mercury/mod.rs"] mod mercury;`
  (not in `lib.rs`) so that it is a child of `constellation` and the lane files can use `Constellation`'s private
  fields and methods without editing this file again, and gets two match arms: `handle_request_from_embedder` (after
  `SetNetworkOnlineState`) and `handle_request_from_script` (after `ReleaseWakeLock`). `embedder.rs`:
  `ConstellationToEmbedderMsg::Mercury(Option<WebViewId>, MercuryEmbedderMsg)`. `tracing.rs`: two `LogTarget` arms
  (`constellation<embedder@Mercury`, `constellation<script@Mercury`). `lib.rs` is unchanged.
- **Why:** lanes implement their handlers only in `mercury/<lane>.rs`.
- **Tested by:** the `talaria-servo` router tests and the integration build; no unit test lives in this crate.
- **Drop when:** never needed upstream; keep until Mercury stops patching Servo's message enums.

Changes made by lane a11y-1 (21 Nov 2026).

### Accessibility of iframes (EE7) — `constellation.rs`, `mercury/a11y.rs`

- **What:** upstream activates accessibility for the top-level document of a `WebView` only. `mercury/a11y.rs`
  (the lane's K0 scaffold file) activates every document of the active frame tree below it, with the top-level epoch plus
  a flag (`embedder_traits::epoch_for_child_document`), and deactivates the ones that leave it. `constellation.rs` has four
  hook lines (a field, and calls in `set_accessibility_active`, `set_frame_tree_for_webview` and `close_pipeline`); one
  warning no longer prints the whole action request, which can carry typed text.
- **Why:** an iframe's content must be in the tree that VoiceOver reads.
- **Tested by:** unit tests of the pure planner in `mercury/a11y.rs`; `crates/talaria-servo/tests/a11y_frames.rs`
  (ignored, needs a GL context).
- **Drop when:** upstream Servo activates child documents itself.

Changes made by lane url-clean (26 Nov 2026).

### The rewrite of a pending navigation — `mercury/core.rs`

- **What:** `handle_core_embedder_message` handles `CoreEmbedderMsg::RewriteNavigation` with `rewrite_pending_navigation`, which replaces the URL of the navigation in `pending_approval_navigations` only when the pure predicate `may_rewrite` allows it: a top-level `GET`, both addresses `http(s)`, no https-to-http downgrade, no credentials in the new address, the address changed. Anything else leaves the navigation as it was. `AllowNavigationRequest` (`embedder.rs`) also carries the navigation's method and whether its pipeline is the web view's top-level one, so the embedder can decide before it cleans (Mercury's `talaria-servo` hook).
- **Why:** url-clean removes tracking and unwraps bounce links before the navigation loads, without a second navigation.
- **Tested by:** the `may_rewrite` unit tests in `mercury/core.rs`, run with `cargo test --release -p servo-constellation --lib` (also part of `make vendored-tests`). The engine test `crates/talaria-servo/tests/url_clean_engine.rs` is the end-to-end proof (ignored: needs a GL context).
- **Drop when:** Servo offers a request-rewrite answer upstream.

Changes made by lane MED-7 (direct wave, 10 Dec 2026).

### One media session per web view, and addressed actions (EA20) — `constellation.rs`, `mercury/media.rs`

- **What:** the global `active_media_session: Option<PipelineId>` becomes
  `media_sessions: MediaSessions<WebViewId, PipelineId>`; the `MediaSessionEvent` arm calls
  `note_media_session_event` (the per-web-view filter and record) before forwarding; the
  `MediaSessionAction` arm and `handle_media_session_action_msg` pass the action's `WebViewId` to
  `media_session_action`, which sends it to that web view's session or logs that none is
  registered; `close_pipeline` calls `forget_media_session`. `tracing.rs` matches the action with
  `(..)` now that it has two fields. The three adapter methods are appended to `mercury/media.rs`
  and are `pub(crate)`, like the a11y lane's, because `constellation.rs` calls them.
- **Why:** a media key or Now Playing action must reach the tab it was pressed for, and one tab's
  metadata must not take another tab's session.
- **Tested by:** `cargo check -p servo-constellation`; the pure routing is unit-tested in
  `servo-constellation-traits` (`cargo test -p servo-constellation-traits media_session`). The
  ignored engine test of the plan is not in this branch (it needs a GL context).
- **Drop when:** upstream Servo keeps a media session per web view and routes actions by web view.
## Changes made by lane ext-engine-a (9-10 Dec 2026)

### The ext lane's handlers (EE24, EE31) — `mercury/ext.rs` (new), `mercury/mod.rs`

- **What:** the frame tree of a web view (`GetFrames`, answered with `ExtMsg::Frames`), targeted
  evaluation (`EvaluateInFrame`: the page world reuses `ScriptThreadMessage::EvaluateJavaScript`, an
  isolated world answers `InternalError` until the constellation-to-script channel (spec D3,
  `servo-script-traits`) is in the build), and API calls from script, whose sender is built from the
  constellation's own pipeline records (never from script or the page, spec D11) before the embedder is
  asked. Two `Debug`-safe arms in `mercury/mod.rs`.
- **Why:** R14e EE24/EE31: the engine half of the extension bridge and of frame targeting.
- **Tested by:** the unit tests of the pure parts (`FrameId` from a browsing context is tested in
  `servo-embedder-traits`); `crates/talaria-servo/tests/ext_engine.rs` (ignored, needs a GL context) for
  the frame tree and targeted evaluation.
- **Drop once:** never upstream; keep with the scaffold.
## Changes made by lane page-1 (page lifecycle, scaffold)

### Hooks to the page lane — `constellation.rs`, `mercury/page.rs`

- **What:** the wake-lock acquire, release and pipeline-exit hooks (`handle_pipeline_exited`), the unload-question hook
  there too, the refused-navigation hook in `handle_allow_navigation_response`, and the open-hints hook in
  `handle_script_new_auxiliary`. `mercury/page.rs` implements them: the wake-lock ledger holds the screen locks per
  pipeline and calls the provider only on the first acquire and the last release (the legacy global counter is gone);
  an acquire from an exited pipeline is ignored; the unload tracker holds at most 64 questions, answers them from the
  page, and otherwise answers them itself after 30 s, on pipeline exit, or when the question cannot be delivered; stop,
  cache-bypassing reload, policy load and policy navigation are handled here too. The ledger and the unload questions
  are thread-local and cleared when the `Constellation` is dropped.
- **Why:** the constellation keeps the page lane's state (wake-lock ledger, pending unload questions).
- **Tested by:** `cargo check`; unit tests of the wake-lock helpers and the policy flags in `mercury/page.rs`, and of
  the ledger and the unload tracker in `servo-constellation-traits`.
- **Drop when:** the scaffold is dropped and Servo has equivalents.
Changes made by lane sbx-1 (content sandbox, 26 Nov 2026), R14 EC1.

### The macOS content process starts through the embedder's sandbox — `sandboxing.rs`, `mercury_sandbox.rs` (new), `lib.rs`

- **What:** `spawn_multiprocess` for macOS is a new arm that calls `mercury_sandbox::spawn_multiprocess`. The gaol arm and
  the unsandboxed arm exclude macOS so it has exactly one definition. `setup_common` and `CommandMethods` are `pub(crate)`
  so the new module can reuse them. `mercury_sandbox.rs` (new) starts the child with the embedder's registered
  `content_process_command` when `opts().sandbox` is set (a missing implementation panics, never an unsandboxed
  start), and with a plain `Command` otherwise. It returns `Process::Unsandboxed(child)` in both cases so the
  existing `Child::wait` reaps the child. `lib.rs` registers the module.
- **Why:** the Seatbelt profile is applied by the child through the embedder's sandbox, so the parent has to start the
  child with that sandbox's command and environment rather than with gaol.
- **Tested by:** `crates/mercury-sandbox` process tests (the child confines itself through the crate's API);
  `servo-embedder-traits mercury::sandbox`. This crate's own code is not compiled by those tests.
- **Drop when:** never needed upstream; keep until the content sandbox moves out of Mercury's embedder.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-constellation.patch` and this directory
once Mercury no longer needs to change the crate.
