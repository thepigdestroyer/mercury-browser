# Patched servo-embedder-traits 0.9.0

This directory vendors `servo-embedder-traits` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`4b54dbe0a750b1ec1306e9350521d71f3223f28c22294840de4184835707a9e7`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/shared/embedder`,
plus Mercury's changes in `third_party/patches/servo-embedder-traits.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-embedder-traits` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

The context menu request in `embedder_controls.rs` is boxed so its two URLs and field details
do not enlarge every `EmbedderMsg`. The channel size tests in `mercury/mod.rs` and `talaria-servo`
cover this limit. Revisit if upstream changes the request layout.

Changes made by lane K0 (engine base, 19 Nov 2026), part of the Mercury message scaffold (R14 section 3.4); the same
scaffold is in `servo-constellation-traits`, `servo-constellation` and `servo`.

### One `Mercury` message variant and one file per lane — `lib.rs`, new `mercury/`

- **What:** `pub mod mercury;` and `pub use crate::mercury::*;` next to the other modules (`lib.rs` lines about 14 and 58)
  and a new variant `EmbedderMsg::Mercury(Option<WebViewId>, MercuryEmbedderMsg)` after `AccessibilityTreeUpdate` (line
  about 570). `mercury/mod.rs` defines `MercuryEmbedderMsg` with one sub-enum per Mercury lane (`Core`, `A11y`, `Media`,
  `Net`, `Page`, `Text`), each in its own file (`mercury/<lane>.rs`, a private module re-exported by glob). All are empty
  except `CoreMsg::Probe(u64)` (tests only). The `Debug` output of every type in the directory is the variant path only
  (`Core::Probe`), so a page's data cannot reach a log. `size_of::<EmbedderMsg>()` is 248 bytes in 0.8.0 and 248 with the
  variant (measured, 64-bit).
- **Why:** every wave-1 engine lane adds its messages in its own file; none edits a shared enum, `EmbedderMsg` or
  `servo.rs`. The lane files are private modules so that `core` and `net` do not shadow the real crates through the glob
  re-export.
- **Tested by:** `cargo test --release -p servo-embedder-traits mercury` (5 tests: `Send + 'static`, `Debug`, the wrapper names
  only itself, size) and `talaria-servo` `mercury_messages::tests` (serde round trip, wire format, size of `EmbedderMsg`).
- **Drop when:** never needed upstream; keep until Mercury stops patching Servo's message enums.

### The net lane's message is boxed — `mercury/mod.rs` (made by lane net-2, 10 Dec 2026)

- **What:** `MercuryEmbedderMsg::Net(Box<NetMsg>)` instead of `Net(NetMsg)`. `NetMsg` holds a URL and a boxed TLS record
  (`SecurityInfo`, EC26), so unboxed it would grow the wrapper far past the lane payload it carries now. The wrapper's
  bound is 40 bytes since train 23 (for the text lane's messages); the Box keeps the net lane at 16. The `Debug` arm prints
  the variant name of the inner message (`(&**message).into()`), so the output is unchanged (`Net::SecurityInfo`).
- **Why:** every message in the channel costs the size of the wrapper; the scaffold's size test forbids growth.
- **Tested by:** `mercury::tests::the_mercury_variant_did_not_grow_the_embedder_message` and
  `mercury::net::tests::the_net_message_did_not_make_the_wrapper_large` (`make vendored-tests`).
- **Drop when:** `NetMsg` fits in a pointer again (it will not while `SecurityInfo` carries a URL), or the wrapper's bound
  is raised by design.

Changes made by lane a11y-1 (21 Nov 2026).

### The epoch of a child document's accessibility tree — `mercury/a11y.rs`

- **What:** `epoch_for_child_document` and `top_level_epoch_of_child_document`: a child (iframe) document's updates carry
  its top-level document's epoch with the top bit set, so `WebView` can tell them from a new top-level document without a
  new message.
- **Drop when:** the constellation change in `servo-constellation` is dropped.
Changes made by lane txt-1 (text, 21 Nov 2026): input methods (EB11).

### IME events: commit, marked text, insert text — `input_events.rs`

- **What:** `ImeEvent` gains `Commit(String)` (**backport of servo/servo#49400**, merge commit `13fbe153e`, 5 Nov 2026: "can be
  sent without an active composition") and Mercury's `SetMarkedText { text, selected, clauses, replacement }` and
  `InsertText { text, replacement }`, with `ImeClause`, `ImeClauseKind` (`Raw`, `Converted`, `SelectedRaw`,
  `SelectedConverted`) and `ImeReplacement { range, sequence }`; every range is in UTF-16 code units. `Composition(..)` and
  `Dismissed` keep their meaning, so Servo's own tests and servoshell are unaffected.
- **Why:** macOS gives the selected range, the clause attributes and a replacement range, and inserts text without a composition
  (emoji picker, dictation, accent menu); winit 0.30 and the old events could not carry them. Composition in text controls and in
  `contenteditable` (EB11) needs them.
- **`Debug`:** `ImeEvent` has no derived `Debug` (`input_events.rs`: the derive is removed). Upstream logs whole messages at `debug`
  level (`script_thread.rs`: "Handling event: {event:?}"), and a derived `Debug` prints the typed text, as `Commit`,
  `SetMarkedText`, `InsertText` and `Composition` carry it. `impl Debug for ImeEvent` (in `mercury/text.rs`) prints the variant and
  the length of its strings.
- **Tested by:** `servo/tests/mercury_ime.rs` (see `servo/MERCURY.md`; `make engine-tests`), and `mercury/text.rs` for `Debug`.
- **Drop when:** the `Commit` variant at the Servo bump that contains #49400 (B1); the rest stays (Mercury's feature).

### The text lane's message and the text input state — new `mercury/text.rs` (the lane's own file of the scaffold)

- **What:** `TextMsg::InputState(Box<TextInputState>)` (boxed: unboxed it would grow `EmbedderMsg`, and the size test in
  `mercury/mod.rs` forbids that), `TextMsg::InputCleared(u64)` (nothing editable is focused in that document) and
  `TextInputState { document, sequence, text, text_start, selection, marked, caret_rect, multiline, is_password }`. `document` is
  the document's pipeline id, on every state and on the "cleared" message: a page and an iframe each send their own messages,
  which reach the browser in either order when the focus moves between them, and a late "cleared" of the page must not hide the
  frame's field (the browser clears only the state of the document named). The state is the text of the focused editable as a window of at most 4,096 UTF-16 units around the marked text or the
  selection, never cutting a surrogate pair; **empty for a password field**. `TextWindow` (utf16/byte offset helpers, the window
  rule, a caret rectangle estimate). `Debug` of both prints sizes and flags only, so the text of a page cannot reach a log.
- **Why:** AppKit's accent menu, dictation corrections and reconversion ask the text field for its text and selection, and the
  candidate window needs the caret rectangle; the browser process has neither without this message.
- **Tested by:** 14 unit tests in `mercury/text.rs` (windowing, surrogate pairs, password, `Debug`, `same_content_as`).
- **Drop when:** never needed upstream.

Changes made by lane txt-1b (text follow-ups, 9 Dec 2026): the caret rectangle.

### The caret rectangle in right-to-left and vertical text (TXT-1b) — `mercury/text.rs`

- **What:** `TextWindow::estimate_caret_rect` (the horizontal left-to-right case) now delegates to the new
  `estimate_caret_rect_in_direction(rects, caret, total, axis, is_rtl)` with `CaretAxis::{Horizontal, Vertical}`: a
  right-to-left line is measured from the right edge of each line box, and in a vertical writing mode the inline axis
  is `y` (the caret is a horizontal segment as wide as the column, and `is_rtl` means bottom to top). The caller
  `measure_caret_rect` (`servo-script`, `dom/document/text_input_state.rs`) reads the writing mode and direction of
  the editable and passes them.
- **Why:** the candidate window of an input method should sit at the caret in right-to-left and vertical text too.
- **Tested by:** the unit tests of `mercury/text.rs` (the existing horizontal ones and two new ones for RTL and
  vertical; `make vendored-tests`). Not seen in a window.
- **Drop when:** never needed upstream.
Changes made by lane TXT-2 (text: clipboard, forms, context menu; task T1, message and control types).

### Clipboard, form and context-menu message types — new `mercury/clipboard.rs` and `mercury/forms.rs`, hooks in `mercury/text.rs` and `embedder_controls.rs`

- **What:** `TextMsg` gains four boxed variants (`ClipboardWrite`, `ClipboardRead`, `FieldFocus`, `PasswordSubmitted`), so the
  enum does not grow. `mercury/clipboard.rs` holds `ClipboardSource`, `ClipboardOrigin` (with `allows_async_access`),
  `ClipboardItem`, `RawImage`, `ClipboardWrite`/`ClipboardRead`, `ClipboardRefusal`, the two reply enums and the messages
  `ClipboardWriteMsg`/`ClipboardReadMsg` (each with a `GenericCallback` reply). Its caps are `MAX_CLIPBOARD_ITEMS` (8),
  `MAX_CLIPBOARD_ITEM_BYTES` (8 MiB), `MAX_CLIPBOARD_TOTAL_BYTES` (32 MiB), `MAX_RAW_IMAGE_PIXELS` and
  `MAX_COPIED_HTML_BYTES`, enforced by `clamp_items` and `clamp_chars`. `mercury/forms.rs` holds `DateTimeKind`,
  `DateTimePickerRequest`, `ValidationMessage` (at most 300 characters), `ContextMenuDetails` with `MediaDetails`,
  `EditableDetails` and `MediaContextAction`, `FieldFocus`, `PasswordSubmission` and `InputMethodResponse::Fill`.
  `embedder_controls.rs` gains `EmbedderControlRequest::{DateTimePicker, ValidationMessage}`,
  `EmbedderControlResponse::{DateTimePicker, InputMethod}`, `ContextMenuAction::{CopyImage, Media(MediaContextAction)}`, and
  `ContextMenuElementInformation.details: Option<Box<ContextMenuDetails>>`. Each hook carries a `Mercury:` comment.
- **Why:** the browser needs the clipboard and form messages from the content process: a page's copy and paste, the
  asynchronous clipboard API's origin gate, password submissions and focus, the date pickers, and the context menu's page
  details. None of these existed in the engine's messages.
- **`Debug`:** every type that holds clipboard bytes, pixels, typed text, passwords or a selection prints its sizes and flags
  only (`ClipboardItem`, `RawImage`, `ClipboardWrite`, `ClipboardReadReply`, `ValidationMessage`, `FieldFocus`,
  `PasswordSubmission`, `InputMethodResponse`, `ContextMenuDetails`). A test in each file checks the content is not printed.
- **Tested by:** the unit tests in `mercury/clipboard.rs` (caps, the origin gate, char clamping, `Debug`), `mercury/forms.rs`
  (`Debug` leaks), `mercury/text.rs` (the new variants' `Debug`), and `embedder_controls.rs` (the `details` default); the
  `EmbedderMsg` size test in `mercury/mod.rs` still holds.
- **Drop when:** never needed upstream; keep with the scaffold.

Changes made by lane net-1 (frame identity, the rewrite hook and the mixed-content report).

### Frame identity and a rewrite message on `WebResourceRequest` (EC38, EC37) — `lib.rs`

- **What:** `WebResourceRequest` (0.8.0 line about 693) gains `top_level_site: Option<String>`, `initiator_origin:
  Option<String>` and `is_third_party: Option<bool>`; `WebResourceResponseMsg` gains the terminal variant
  `Rewrite(WebResourceRewrite)` (after `DoNotIntercept`, line about 733). `WebResourceRewrite { url, set_headers,
  remove_headers }` is defined in `mercury/net.rs` (Mercury's file; its `Debug` prints no URL and no header value). Two
  existing fields change meaning, with a comment each: `url` is the URL of the **current hop** (0.8.0 reported the first URL
  of the redirect chain, so a rewrite of a redirect hop was meaningless), and `is_for_main_frame` is true only for a
  navigation of the top-level frame (a frame navigated by a script or a link is also fetched with destination `Document`).
- **Why:** the content blocker needs to know whether a request is third party and which frame it belongs to without
  guessing from the web view's URL, and EC37 needs a point where a URL can be rewritten (`$removeparam`).
- **Tested by:** `servo-net/tests/mercury_request_path.rs` (the fields for first-party, third-party, main-frame, nested and
  worker requests; the rewrite round trip), `cargo test -p servo webview_delegate`, and `talaria-servo`'s `adblocker` tests.
- **Drop when:** Servo has frame identity and a rewrite point in `WebResourceRequest`.

### `NetMsg::MixedContentBlocked` — `mercury/net.rs`

- **What:** the net lane's file of the K0 scaffold now has `NetMsg::MixedContentBlocked { url, destination }` (its `Debug`
  prints the variant path only) and `WebResourceRewrite`.
- **Why:** EC17 reports a blocked mixed-content request to Mercury, which counts them per tab.
- **Tested by:** the unit tests in `mercury/net.rs`, `servo-net/tests/mercury_request_path.rs` and `talaria-servo`'s `net_messages`.
- **Drop when:** never needed upstream; keep with the scaffold.

### `NetMsg::SecurityInfo` and `MainFrameTlsInfo` (EC26) — `mercury/net.rs`

- **What:** `NetMsg::SecurityInfo { url, info: Box<MainFrameTlsInfo> }` and the serde type `MainFrameTlsInfo` (protocol
  version, cipher suite, key exchange group, ALPN, HSTS, certificate chain DER). Its `Debug` prints the negotiation facts and
  the number of certificates, never the bytes.
- **Why:** the padlock details of a main-frame document (EC26); the message is boxed so the wrapper stays small.
- **Tested by:** the unit tests in `mercury/net.rs` and `servo-net/tests/mercury_request_path.rs`.
- **Drop when:** never needed upstream; keep with the scaffold.
Changes made by lane sbx-1 (content sandbox, 26 Nov 2026), R14 EC1.

### The content sandbox hook — `mercury/sandbox.rs` (new), `mercury/mod.rs`

- **What:** `ContentSandboxMethods` (the content process command and `enter`), `ContentSandbox` (the `inventory`
  registration), `content_sandbox()`, `enter_content_sandbox()` (fails closed with no sandbox registered) and the
  `submit_content_sandbox!` macro. `mercury/mod.rs` registers the module and re-exports it.
- **Why:** the engine asks for the sandbox through this trait and never names a platform, so the embedder (`talaria-servo`)
  supplies the Seatbelt sandbox.
- **Tested by:** `cargo test --release -p servo-embedder-traits mercury::sandbox` (2 tests: the empty registry fails
  closed; a registered implementation's result passes through).
- **Drop when:** never needed upstream; keep until the content sandbox moves out of Mercury's embedder.

### The wrapper size test's documented bound (train 23 integration, 10 Dec 2026)

- **What:** the pair assertions in `mercury/net.rs` and `mercury/mod.rs` allow 40 bytes instead of 32, and their comments
  now give the arithmetic: the 12-byte `Option<WebViewId>` padded to 16, plus the 24-byte `MercuryEmbedderMsg` (an 8-byte
  discriminant and a 16-byte lane payload).
- **Why:** the 32-byte scaffold bound was already unreachable before the net lane: the text lane's `InputState(Box<_>)`
  and `InputCleared(u64)` make a lane payload 16 bytes, so the message is 24. Boxing one net field cannot shrink it. The
  channel is `EmbedderMsg`, still within Servo 0.8.0's 248 bytes, and that is asserted in the same test.
- **Tested by:** `cargo test --release -p servo-embedder-traits mercury`.

### `MercuryEmbedderMsg::Print` — `mercury/print.rs`

- **What:** the print lane's file of the scaffold: `PrintMsg::Requested { initiated_by_script }` (its `Debug` prints the
  variant name only), and the `Print(PrintMsg)` variant of `MercuryEmbedderMsg`, in `mercury/mod.rs`.
- **Why:** `window.print()` asks the browser to print; the browser decides what to do (print-1 prints the page).
- **Tested by:** the unit tests in `mercury/print.rs`, the `Send`/`'static` and `EmbedderMsg` size checks in `mercury/mod.rs`,
  and `talaria-servo`'s `mercury_messages` tests.

## Changes made by lane ext-engine-a (9 Dec 2026)

### The pure user-script injection model and the ext messages (EE20, EE24, EE31) — `mercury/ext/` (new), `mercury/mod.rs`, `user_contents.rs`

- **What:** the new `mercury/ext/` directory holds `InjectionOptions` (with its caps), `RunAt`,
  `ScriptWorld`, `CssOrigin`, `MatchPatternSet` (Chrome/MDN grammar), `GlobSet` (Greasemonkey globs),
  `DocumentFacts`, `select_injections`, `is_blocked_surface`, `ISOLATED_WORLD_LEVEL` and the ext bridge and
  frame message types (`ExtMsg`, `FrameInfo`, `ExtensionSender`, `ExtensionApiRequest`, ...). `UserScript`
  and `UserStyleSheet` gain an optional `injection: Option<InjectionOptions>` with `with_injection` and
  `injection()`; `new` leaves it `None`, so legacy behaviour is unchanged.
- **Why:** R14e EE20/EE24/EE31: one pure, Servo-free model the script thread, the constellation and the
  shell can share; the engine cannot depend on `mercury-extensions`.
- **Tested by:** the unit tests in `mercury/ext/` (`cargo test -p servo-embedder-traits --lib`); the parity
  with `mercury-extensions::match_pattern` is a `talaria-servo` test.
- **Drop when:** never needed upstream; keep with the scaffold.
Changes made by lane page-1 (page lifecycle, scaffold).

### The page lane's types — new `mercury/page.rs`

- **What:** `mercury/page.rs` (Mercury's file) holds `PageMsg` (`DocumentIdentity`, `MainDocumentResponse`, `LoadStopped`,
  `UnloadPermission`, `OpenWebViewRequested`), `RequesterInfo`, `MainDocumentResponse`, `OpenHints`, `OpenDisposition`,
  `UnloadReason` and the caps `MAX_ORIGIN_BYTES`, `MAX_RESPONSE_HEADERS`, `MAX_HEADER_VALUE_BYTES` with the header
  allow-list. `Debug` on each prints no URL, origin or header value.
- **Why:** the page lane's messages between the engine and Mercury.
- **Tested by:** the unit tests in `mercury/page.rs`.
- **Drop when:** never needed upstream; keep with the scaffold.

### `EmbedderMsg` permission requests carry the pipeline — `lib.rs`

- **What:** `PromptPermission` and `RequestPermission` take a `PipelineId` after the `WebViewId`, the pipeline that asked.
- **Why:** the page lane must tell which document asked for a screen wake lock or any other permission.
- **Tested by:** `cargo check` of `servo`, and the wake-lock tests in the page lane.
- **Drop when:** never needed upstream; keep until Mercury stops patching Servo's message enums.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-embedder-traits.patch` and this directory
once Mercury no longer needs to change the crate.
