# Patched servo-constellation-traits 0.9.0

This directory vendors `servo-constellation-traits` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`cba3350c51ef6ad4a11556194dd0f51b9386c2d5699d02c6dde061344d512bd4`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/shared/constellation`,
plus Mercury's changes in `third_party/patches/servo-constellation-traits.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-constellation-traits` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

### Form-submission marker on `LoadData` (PERM-1, EC19) — `from_script_message.rs`

- **What:** `LoadData` gains `is_form_submission: bool` (after `history_navigation`), `false` in
  `LoadData::new`, set to `true` by `servo-script`'s `HTMLFormElement::submit`.
- **Why:** the Content Security Policy pre-navigation check must know whether it is checking a form
  submission, so that `form-action` applies (`NavigationCheckType::FormSubmission`).
- **Tested by:** `servo-script`'s `dom/security/mercury_csp_navigation.rs` unit test.
- **Drop when:** Servo carries the navigation type on `LoadData` itself.
- **Mercury:** PERM-1 (EC19), lane `lane/perm-1`.

Changes made by lane K0 (engine base, 19 Nov 2026), part of the Mercury message scaffold (R14 section 3.4).

### Mercury messages between the script thread, the embedder and the constellation — `lib.rs`, `from_script_message.rs`, new `mercury/`

- **What:** `pub mod mercury;` and `pub use mercury::*;` in `lib.rs`; new variants
  `ScriptToConstellationMessage::Mercury(MercuryScriptToConstellation)` (`from_script_message.rs`, after
  `ReleaseWakeLock`; the enum is `Serialize + Deserialize`, so the script-side lane enums are too) and
  `EmbedderToConstellationMessage::Mercury(MercuryEmbedderToConstellation)` (`lib.rs`, after `SetNetworkOnlineState`).
  `mercury/` has, per lane `Core`, `A11y`, `Media`, `Page`, `Text`, one file with `<Lane>ScriptMsg` and
  `<Lane>EmbedderMsg`; both `CoreScriptMsg` and `CoreEmbedderMsg` have `Probe(u64)` (tests). The lane files are private
  modules whose public items are re-exported by glob; `mercury` itself is public so `servo` can re-export the lane types.
  `Debug` prints only the variant path, as in `servo-embedder-traits`.
- **Why:** a lane adds its messages in its own file and none edits the shared enums.
- **Tested by:** `cargo test --release -p servo-constellation-traits mercury` (3 tests).
- **Drop when:** never needed upstream; keep until Mercury stops patching Servo's message enums.

Changes made by lane net-1 (21 Nov 2026).

### The creator's partition key in `WorkerGlobalScopeInit` — `from_script_message.rs`

- **What:** `WorkerGlobalScopeInit` gets `network_partition_key: Option<Site>` (0.8.0 line about 580), filled by
  `prepare_workerscope_init` in `servo-script` from the document (or worker) that creates the worker, and used as the
  `network_partition_key` of the worker's own requests (dedicated and shared workers; a worklet's module fetch takes the
  document's key too).
- **Why:** a worker's request had no key, so the network layer could not tell its first-party requests from its third-party ones
  without guessing from a record of what its web view was loading, which a page could poison (net-1 review, finding 1).
- **Tested by:** compiling `servo-script`; the network policy's side is `servo-net/tests/net_policy.rs` and `cookie_policy.rs`.
- **Drop when:** Servo gives workers the network partition key of their creator.

Changes made by lane url-clean (26 Nov 2026).

### The rewrite message for a pending navigation — `mercury/core.rs`

- **What:** `CoreEmbedderMsg::RewriteNavigation(PipelineId, ServoUrl)`, the one new variant of the `core` lane.
- **Why:** an embedder changes the URL of a navigation the page asked to make, before it is allowed (url-clean).
- **Tested by:** the constellation's `may_rewrite` tests (`cargo test --release -p servo-constellation --lib`, see its MERCURY.md; also part of `make vendored-tests`) and the ignored engine test `crates/talaria-servo/tests/url_clean_engine.rs`.
- **Drop when:** Servo offers a request-rewrite answer upstream.

Changes made by lane MED-7 (direct wave, 10 Dec 2026).

### One media session per web view — `mercury/media.rs`, `lib.rs`

- **What:** `mercury/media.rs` gains `MediaSessions<View, Pipeline>`, a `HashMap` wrapper with
  `note_event(view, pipeline, &event) -> bool` (upstream's playback-state filter applied to one web
  view at a time, then the sender becomes that web view's session), `action_target(view)` and
  `forget_pipeline(pipeline)`. `lib.rs`'s `EmbedderToConstellationMessage::MediaSessionAction` now
  carries the `WebViewId` it is addressed to.
- **Why:** upstream keeps one active media session for all web views (the last sender), so a media
  key or Now Playing action from one tab reaches another tab's page. The map keeps the same
  last-sender state per web view, and the action names its web view so it can be routed there.
- **Tested by:** `cargo test -p servo-constellation-traits media_session` (9 unit tests; part of
  `make vendored-tests`). The engine test of the plan is not in this branch: it starts an engine.
- **Drop when:** upstream Servo keeps a media session per web view and addresses actions to it.
## Changes made by lane ext-engine-a (9-10 Dec 2026)

### The ext lane's messages (EE24, EE31) — `mercury/ext.rs` (new), `mercury/mod.rs`

- **What:** `ExtScriptMsg` (an API call from a script thread, crossing the process boundary) and
  `ExtEmbedderMsg` (the answer, an event, a frame-tree request, a targeted evaluation) are the ext lane's
  file; `MercuryScriptToConstellation` and `MercuryEmbedderToConstellation` each get one `Ext` variant and
  one `Debug` arm in `mercury/mod.rs`.
- **Why:** the bridge and the frame tree need a script <-> constellation <-> embedder path of their own,
  without editing a shared enum.
- **Tested by:** the unit tests in `mercury/ext.rs` (the variant path only in `Debug`, serde on the
  script message); the routing is tested in `talaria-servo`.
- **Drop when:** never needed upstream; keep with the scaffold.
## Changes made by lane page-1 (page lifecycle, scaffold)

### The page lane's constellation types — new `mercury/page.rs`

- **What:** `mercury/page.rs` (Mercury's file) holds `PageScriptMsg::UnloadChecked` and
  `UnloadTimeout` (the constellation's own timer), `PageEmbedderMsg` (`StopLoading`, `PermitUnload`,
  `ReloadBypassingCache`, `LoadWithPolicy`, `AllowNavigationWithPolicy`), `apply_scripts_policy`,
  `WakeLockLedger`, `UnloadTracker` (keyed by the pipeline asked and the request id, with each
  question's deadline) and `UNLOAD_TIMEOUT`. `Debug` on both messages prints only the variant name.
- **Why:** the constellation's state for the page lane (wake locks per pipeline, unload questions
  with their askers and deadlines).
- **Tested by:** the unit tests in `mercury/page.rs`.
- **Drop when:** never needed upstream; keep with the scaffold.

### `AuxiliaryWebViewCreationRequest` carries the open hints — `from_script_message.rs`

- **What:** the struct gets `page_hints: embedder_traits::OpenHints`.
- **Why:** the embedder must see how a window was opened (a link, a middle click, a `window.open` with features).
- **Tested by:** the page lane's open tests.
- **Drop when:** never needed upstream; keep until Mercury stops patching this message.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-constellation-traits.patch` and this directory
once Mercury no longer needs to change the crate.
