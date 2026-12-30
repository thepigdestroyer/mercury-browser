# Patched servo-script 0.9.0 (and the media-capture patch)

This directory vendors `servo-script` 0.9.0, Servo's DOM and script engine glue,
under its original MPL-2.0 license. It is the crate exactly as published on
crates.io (checksum
`3fc8f877264cb7ff9371003223bbca36fee826d06a0c5937c930af57f3c95208`), built from
https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/script`.

The crate was published without a licence file. Its `Cargo.toml` declares
`license = "MPL-2.0"` and every source file carries the MPL-2.0 header; the
MPL-2.0 text in the repository's `LICENSES/MPL-2.0.txt` applies to this
directory.

`dom/document/document_embedder_controls.rs` boxes the context menu to match Mercury's
`EmbedderControlRequest`. Remove this allocation if upstream adopts a compact menu request.

It is the home of Mercury's engine patches. The first one, camera and
microphone capture, spans four vendored crates: this one,
`servo-script-bindings`, `servo-media-streams` and `servo-media-gstreamer`.
`third_party/patches/<crate>.patch` is each crate's difference from the
published crate (`mercury-servo-patches diff <crate>` prints it from the
directory as it is now), and `make servo-patches-check` fails if the two
disagree. Together they hold every change, and only the changes listed here and
in the other three directories' `MERCURY.md`. Every changed file is marked with
a `Mercury:` comment (`grep -rn "Mercury:" third_party/servo-script`). How to
re-vendor on a Servo upgrade: `docs/developer-guide/vendored-patches.md`. The design and the engine
facts behind it: `.superpowers/research/R8-media-capture.md`.

## Changes: camera and microphone (`getUserMedia`)

In Servo 0.8.0 `getUserMedia` opens the camera and microphone without asking
anyone, `enumerateDevices` returns device names without permission, a
cross-origin frame can ask in its embedder's name, and nothing ever releases a
device (there is no `MediaStreamTrack.stop()`). Mercury turns capture on only
with these changes.

### 1. Ask before opening a device — `dom/media/mediadevices.rs`

- **What:** `GetUserMedia` rejects `{audio: false, video: false}` with a
  `TypeError`, a document that is not fully active with `InvalidStateError`,
  and an insecure context with `NotAllowedError`. It then asks for
  "microphone" and "camera" through `request_permission_to_use_async` — both
  requests at once, so the embedder can show them together — and opens no
  device (not even the device-monitor probe) before every requested kind is
  granted. The first refusal rejects with `NotAllowedError`; a missing device
  after the grant rejects with `NotFoundError` and stops a source already
  opened for the other kind. The tracks are "capture tracks", registered with
  the document's `MediaDevices`. An answer that arrives after the document
  stopped being fully active, or after its capture was stopped (unload or
  teardown; `MediaDevices::capture_generation`), opens nothing, records
  nothing in the permission results `stop_all_capture` cleared (a document
  restored from the history would otherwise capture without asking and
  without the browser's marks), and rejects with `AbortError`
  (`settle_answer`, with a unit test in the same file).
- **Upstream:** `mediadevices.rs:49-72`.
- **Drop when:** Servo asks for permission in `getUserMedia`.

### 2. Expose device ids and labels only with permission — `dom/media/mediadevices.rs`

- **What:** `EnumerateDevices` gives ids and labels only for kinds whose
  permission is granted (camera: `videoinput`; microphone: `audioinput`,
  `audiooutput`). With neither granted nothing is probed and one entry with
  empty fields stands for each input kind.
- **Upstream:** `mediadevices.rs:75-111`; `servo-media-gstreamer`
  `device_monitor.rs:36-46` uses the device name as its id.
- **Drop when:** Servo implements "device information can be exposed".

### 3. Bare constraint numbers are ideal values — `dom/media/mediadevices.rs`

- **What:** `{width: 1280}` and `{frameRate: 30}` are ignored instead of being
  turned into exact caps that exclude every device without that mode; `exact`,
  `min` and `max` still apply.
- **Upstream:** `mediadevices.rs:128-160`.

### 4. `MediaStreamTrack.stop()` and `readyState` — `dom/media/mediastreamtrack.rs`

- **What:** `readyState` ("live"/"ended") and `stop()`. Stopping a capture
  track releases its source once no live clone uses it; clones of capture
  tracks are registered too. (WebIDL in `servo-script-bindings`.)
- **Upstream:** `mediastreamtrack.rs:57-75`.

### 5. Release devices when the document goes away — `dom/document/document.rs`, `dom/window/window.rs`, `dom/navigator/navigator.rs`

- **What:** the unloading document cleanup steps (navigation, reload, frames)
  and `Window::clear_js_runtime_common` (pipeline exit: tab closed or
  discarded) call `Window::stop_media_capture`, which ends every capture track,
  stops their sources and forgets the document's camera and microphone
  answers, so a page restored from the history asks again. New accessors
  `Window::maybe_media_devices` and `Navigator::maybe_media_devices`.
- **Upstream:** `document.rs:871-901`, `window.rs:570-578`, `navigator.rs:187`.

### 6. Camera and microphone are `'self'` in frames — `dom/document/document.rs`

- **What:** `Document::allowed_to_use_feature` returns false for `Camera` and
  `Microphone` unless the document is the top-level one or same origin with it
  (the default allowlist of those policy-controlled features). Permission
  queries, requests and `getUserMedia` in a cross-origin frame are denied
  without a prompt. `allow=` on an iframe is not honoured. Servo labels every
  permission request with the top-level origin, so this also keeps a
  cross-origin frame from asking in its embedder's name.
- **Workers:** `descriptor_permission_state` (`dom/permission/permissions.rs`)
  returns `Denied` for `Camera` and `Microphone` in any global that is not a
  `Window`. A worker may belong to a frame of another origin, and the rule
  above looks only at documents; without this, a cross-origin frame's worker
  could prompt (`navigator.permissions.request`) in the top-level page's name.
  Same-origin dedicated and shared workers are refused too: their `query()`
  says `denied` where the spec would say `prompt` or `granted`. That is
  deliberate and harmless (workers cannot call `getUserMedia`); a worker
  cannot tell which frame it serves, so do not narrow the gate to
  cross-origin workers.
- **Upstream:** `document.rs:3608-3625`; `permissions.rs:288-337`.
- **Drop when:** Servo implements Permissions Policy and reports the asking frame. Change 12 is the general Permissions Policy (PERM-1); it replaces the document-level rule above and keeps the worker rule.

### 7. (in servo-media-gstreamer) Showing a capture stream no longer crashes the tab

See `third_party/servo-media-gstreamer/MERCURY.md`, change 3.

## Changes: post-0.8 Servo changes and K0 fixes (lane K0, 19 Nov 2026)

Post-0.8 changes from servo/servo, taken so that `document.execCommand`, contenteditable editing, the caret and WebGL2
behave like current Servo, plus one notification fix and SpiderMonkey 153.7.0. Each hunk starts with a
`Mercury: backport of servo/servo#N (merge commit)` comment. Upstream's tests (`tests/wpt`) are not vendored;
`tests/pages/compat-editing.html` and `tests/pages/webgl2-textures.html` exercise the changes. All are dropped at the
Servo bump that contains them (B1; a bump that contains the pull request turns the hunk into a no-op conflict to
resolve in favour of upstream).

### 8. Editing backports (ED9)

Editing is on in Mercury (`dom_exec_command_enabled`).

- **servo/servo#49541** (`e35a02ebd`, "Use saturating addition in contenteditable code to avoid overflow"),
  `dom/range/range.rs` (the live-range update after `CharacterData::replaceData`, about line 1631): `offset + count` is
  `offset.saturating_add(count)`. A huge `count` (`text.replaceData(9, 4294967295, ..)` with a live range) panicked the script
  thread by u32 overflow in debug builds. Test: the "range with huge offsets" line of `compat-editing.html`.
- **servo/servo#47459** (`189034510`, "Implement `outdent` editing command"): `dom/execcommand/commands/outdent.rs` (new,
  upstream MPL header), `commands/{mod,delete,indent}.rs`, `basecommand.rs`, `execcommands.rs`, `contenteditable/node.rs`.
  Adds `outdent`, moves `normalize_sublists` from `indent.rs` to `Node::normalize_sublists` and uses it in the delete
  command (steps 7.1 and 7.2 were TODOs). Test: "outdent a nested list" and "outdent a list item out of its list". **Known gap,
  the same in servo/servo main** (compared on 20 Nov 2026): the node list in `execute_outdent_command` keeps a node only if it has
  no editable descendant, and `traverse_preorder` includes the node itself, so an editable text node or paragraph is never kept;
  only `ol`, `ul` and `li` are. `outdent` therefore returns true and changes nothing for `<blockquote>text</blockquote>` or
  `<blockquote><p>text</p></blockquote>` (upstream's `tests/wpt/meta/editing/run/outdent.html.ini` lists those cases as FAIL).
  The page reports it as an INFO line ("known gap"). Also not mapped upstream: `italic` to the input type `formatItalic`
  (`mapped_value_of_command` in `execcommands.rs` has no `Italic` arm), so `beforeinput.inputType` is empty for it.
- **servo/servo#49649** (`10c279fae`, "Rename `DomSlice` `r()` to `as_ref_slice()`"): the 6 call sites in this crate
  (`dom/document/document_event_handler.rs`, `dom/gamepad/gamepad.rs`, `dom/node/node.rs`, `dom/execcommand/{commands/outdent.rs,
  contenteditable/node.rs, contenteditable/selection.rs}`); the trait is in `servo-script-bindings` (`root.rs`). A rename,
  taken because the next backports call the new name. Mercury's own code does not use `DomSlice`.
- **servo/servo#48253** (`cd332167d`, "Render caret inside of contenteditable elements"): `dom/selection.rs` (a `paints_caret`
  flag and `should_paint_caret`: a text-input shadow host, or a collapsed selection whose editing host is the focused element
  while `dom_exec_command_enabled` is on; `paints_caret_for_layout`), `dom/node/layout_dom.rs` (`text_node_paints_caret`),
  `dom/characterdata/characterdata.rs` and `dom/html/form_controls/input_type/text_input_widget.rs` (`set_text_run_selection`
  takes the new flag), `dom/html/htmlelement.rs` (adding or removing `contenteditable` marks the selection dirty). Needs the
  `servo-layout` and `servo-layout-api` hunks. Only the active page's focused host draws the caret (upstream rule: no caret in
  a window without system focus, so a `--screenshot` run shows none: look in a normal window). Test: the caret box at
  the top of `compat-editing.html`, whose `document.hasFocus()` line says which kind of window ran it.
- **servo/servo#49797** (`8d0f0d77f`, "Implement logic for collapsed line break"): `dom/execcommand/contenteditable/node.rs`
  (`Node::is_collapsed_line_break`), `commands/insertlinebreak.rs` (step 10: an extra `br` after a collapsed one),
  `commands/inserttext.rs` (step 14.1) and `is_collapsed_block_prop`. Test: "insertLineBreak at line end".
- **servo/servo#49818** (`d1eff56d7`, "Insert line break when paragraph container is disallowed child"):
  `commands/insertparagraph.rs` step 11.5.1 runs insertLineBreak instead of doing nothing (w3c/editing#552). Test:
  "insertParagraph in an inline editing host".
- **servo/servo#49884, #49917, #49920** (`ba4852dce`, `824dae490`, `d9656e7a2`, "Insert newline characters in pre-formatted
  styling for insertlinebreak", "Check styling of parent if start container is a text node", "Fix collapsed line break
  consideration for parent block nodes"): hand-ported, not applied with `git apply`, because their context contains
  servo/servo#49552 ("pass `JSContext` to `Element::style`", 37 files), which Mercury does not take. The code is the same in
  0.8's forms (`element.style()`, `is_collapsed_line_break(cx.no_gc())`, the `computed_values::white_space_collapse` import);
  `commands/insertlinebreak.rs` and `contenteditable/node.rs` (`move_preserving_ranges<Move, Return>`,
  `is_collapsed_line_break`). Test: "insertLineBreak in white-space: pre-wrap". Take all three or none: revert
  `c812a3f`, `e844e14` and `23c80bf` together (the commit message of the last one names a wrong merge hash; the right one is
  above). Drop with the bump that contains #49552 and these three.

### 9. WebGL2 conformance backports (ED10) — `dom/webgl/`

- **servo/servo#49632** (`e690242e4`), `webglrenderingcontext.rs`, `getParameter` (0.8.0 line about 2363): the four texture
  binding constants share one arm; a constant that the context's WebGL version does not have (for example
  `TEXTURE_BINDING_2D_ARRAY` on WebGL1) sets `INVALID_ENUM` and returns null, where 0.8 panicked on `unwrap`.
- **servo/servo#49912** (`43753d9b4`), `validations/tex_image_2d.rs`, `TexStorageValidator` (line about 783):
  `texStorage2D` and `texStorage3D` reject a compressed format whose extension is not enabled (`INVALID_ENUM`) and a depth or
  depth-stencil format for `TEXTURE_3D` (`INVALID_OPERATION`).
- **servo/servo#49436** (`c2c5117bf`), `webgltexture.rs`, `WebGLTexture::storage` (line about 626): only a `TEXTURE_3D` halves its
  depth with each level; a 2D array keeps its layer count. This is the script half of the zero-initialisation in `servo-webgl`.
- Tested by `tests/pages/webgl2-textures.html`. Not taken: #49404 and #49902 (they need `servo-canvas-traits`, not vendored).
  Consequence: `framebufferTextureLayer` on a `TEXTURE_2D_ARRAY` texture is rejected with `INVALID_OPERATION` in 0.8.

### 10. Show a notification that has no icon, image or badge (EF4) — `dom/serviceworker/notification.rs`

- **What:** in `Notification::fetch_resources_and_show_when_ready` (about line 884), after the `pending_requests` list is built:
  `if pending_requests.is_empty() { self.show(); return; }`. An unparsable icon URL also gives an empty list and shows at once,
  which matches the spec's "on failure, continue".
- **Why:** `show()` was called only from the fetch-completion path, so a notification with nothing to fetch (the common case)
  was never handed to the embedder and never fired `show`. `show()` is safe there: it sends `EmbedderMsg::ShowNotification` and
  queues the `show` event as a task, so the event still fires after the constructor returns; `pending_request_ids` is only
  inserted into together with a `pending_requests` entry, so none dangles. The idea is that of patch 0002 of Zervo
  (github.com/Goddv/Zervo, `patches/servo/0002-script-show-notification-without-resources.patch`); written from its
  description, not copied (credit in `THIRD-PARTY-NOTICES.md`).
- **Tested by:** `tests/pages/notification-no-icon.html` (PASS, FAIL or SKIP; SKIP when the permission cannot be granted).
- **Drop when:** the Servo bump that contains the same fix (check `Notification` in `servo-script` at B1; not fixed in 0.8.0).

### 11. SpiderMonkey 153.7.0 (`mozjs` 0.27.0) — `Cargo.toml`

The `js` dependency (package `mozjs`) is `=0.27.0` instead of `=0.26.13`, with a `# Mercury:` comment (servo/servo#49907, for
SpiderMonkey's security fixes); the same line is changed in `servo-script-bindings` and `servo-script-webcrypto`. See
`third_party/servo-script-webcrypto/MERCURY.md`. Drop at the bump that contains it (B1).

## Changes: page accessibility (lane a11y-1, 21 Nov 2026)

### 12. What an assistive technology can do to a page (EE5) — new `dom/document/accessibility_actions.rs`, `dom/window/window.rs`

- **What:** upstream performs one accessibility action, an untrusted `click`, in `Window::handle_accessibility_actions`.
  The new file performs the 16 actions that `mercury_a11y::actions::SUPPORTED_ACTIONS` advertises (Focus, Blur, Click,
  SetValue, ReplaceSelectedText, ScrollIntoView, ScrollToPoint, ScrollUp/Down/Left/Right, Increment, Decrement, Expand,
  Collapse, ShowContextMenu) with an exhaustive `match` on `accesskit::Action`. `Click` also sets the window's last
  activation time (decision OD-5/D6: assistive-technology actions that click count as user activation; the action
  channel is embedder-only, so a page cannot grant itself activation). `window.rs` has one hook: the body of
  `handle_accessibility_actions` is one call, and the `use accesskit::Action` it needed is gone. No page content is
  logged.
- **Why:** VoiceOver's "activate", "set value", "scroll to" and so on have to do something on a page.
- **Upstream:** `dom/window/window.rs` `handle_accessibility_actions` (about line 4021 in 0.8.0).
- **Tested by:** unit tests of the pure helpers in the file; `crates/talaria-servo/tests/a11y_actions.rs`
  (`headless_servo_*`, ignored, run by `make test-a11y-pages` where Servo can render).
- **Drop when:** upstream Servo performs the actions itself.

### 13. When a node's accessibility properties are stale (EE3, EE4) — new `dom/document/accessibility_attributes.rs`, `dom/element/element.rs`, `dom/html/form_controls/{htmlinputelement,htmltextareaelement,htmlselectelement}.rs`, `dom/html/embedded_content/htmliframeelement.rs`

- **What:** upstream damages the accessibility tree for a `role` change and a text change only. The new file decides which
  attribute changes (`aria-*`, `alt`, `title`, `for`, `id`, `value`, `hidden`, `disabled`, ...), which native state flags
  and which value changes (typed text, a range's number, a select's selection) damage the node. Hook lines: one call in
  `Element::attribute_mutated`, one in `Element::set_state`, one `damage_for_value_change` call in each
  place a form control's value changes (`handle_text_content_changed`, `value_changed`, `update_shadow_tree`), and one
  `add_pending_accessibility_damage` where an `<iframe>` gets a new pipeline (its node grafts that document's tree).
  `dom/document/mod.rs` declares the two modules. All cost nothing while no assistive technology is attached
  (`add_pending_accessibility_damage` records only for an active document).
- **Why:** names, states and values are computed from the DOM; a stale answer is a wrong reading.
- **Tested by:** `headless_servo_state_changes_reach_the_tree` and the frames tests in `crates/talaria-servo/tests/`.
- **Drop when:** upstream servo#46241 and its follow-ups damage the tree for the same changes.

## Changes: page accessibility (lane a11y-2, 9 Dec 2026)

### `ariaNotify()` and the announcement queue (EE8) — new `dom/document/accessibility_notify.rs`; `dom/document/{mod,accessibility_data}.rs`, `dom/element/element.rs`, `dom/document/document.rs`, `dom/window/window.rs`

- **What:** `Element::ariaNotify(text, {priority})` and `Document::ariaNotify(text, {priority})` (the
  `ARIANotifyMixin` of `ARIANotify.webidl`, see `servo-script-bindings/MERCURY.md`) call
  `accessibility_notify::queue`, which does nothing unless accessibility is active and otherwise
  appends to a bounded queue in `AccessibilityData` (64 entries, 1,000 characters each, oldest
  dropped, text truncated; never logged) and adds `RestyleReason::DOMChanged`, so an otherwise
  idle page gets the rendering update that drains the queue. `window.rs`: the
  `ReflowRequestAccessibility` literal gains one field, the queue drained
  (`accessibility_data_mut().drain_announcements()`), so layout turns each announcement into a
  transient live node.
- **Why:** there is no embedder API for announcements; a page must be able to speak through the
  same tree update as everything else, and must not learn whether an assistive technology is
  attached (the method returns `undefined` either way).
- **Upstream:** the W3C ARIA draft's `ARIANotifyMixin` (Baseline 2026); none of it is in Servo 0.8.
- **Tested by:** unit tests of the queue in `accessibility_notify.rs` (compile-only in the
  workspace: `servo-script` is not a member; the engine tests in
  `crates/talaria-servo/tests/a11y_live.rs` cover the rest, run by `make test-a11y-pages`).
- **Drop when:** upstream Servo implements `ariaNotify()`.

### `headers` damages a cell (EE9) — `dom/document/accessibility_attributes.rs`

- **What:** `headers` joins the attribute names that damage a node's accessibility properties (the
  list already had `scope`, `span`, `colspan` and `rowspan`), so a change of a cell's header ids
  recomputes it.
- **Why:** the table glue reads the header association from the DOM.
- **Tested by:** `crates/talaria-servo/tests/a11y_tables.rs` (headless_servo_*).
- **Drop when:** upstream damages cells for table attributes itself.
## Changes: text, lane txt-1 (21 Nov 2026)

Typed highlights (EB7), IME composition (EB11) and two post-0.8 selection fixes. Nothing here is a backport of a pull request
unless it says so.

### 14. Selection on replaced elements (servo/servo#49613) — `dom/node/layout_dom.rs`, `dom/selection.rs`, `dom/selection_range.rs`

Merge commit `af5f54ba7` (sabbCodes, 14 Nov 2026). `replaced_is_selected` also requires a non-collapsed range;
`FlatTreeSelection::is_collapsed` and `SelectionRange::is_collapsed` are new; the element branch of `set_node_selection` follows.
Needs the `servo-layout` hunk. Drop at the Servo bump that contains #49613 (B1).

### 15. UA widgets are not selected (servo/servo#49885) — `dom/selection.rs`

Hand-port (merge commit `afc9224b1`, Martin Robinson, 13 Nov 2026): `VisibleSelectionTraversal` skips the subtree of an element whose
shadow root is a UA widget (`Element` joins the `use crate::dom::{..}` line). Needs the `user-agent.css` hunk of `servo-layout`.
Drop at the bump that contains #49885 (B1).

### 16. Typed highlights (EB7) — new `dom/highlights.rs`; `dom/mod.rs`, `dom/document/document.rs`, `dom/window/window.rs`, `dom/node/node.rs`, `dom/node/layout_dom.rs`, `dom/characterdata/characterdata.rs`, `layout_dom/servo_layout_node.rs`

- **What:** a `HighlightSet` of live `Range`s per `Document` (field, initialiser and accessor `Document::highlights()` in
  `document.rs`: `#[dom_struct]` forbids public fields, so a sibling module cannot read the field). Once per reflow, right after the
  selection update (`window.rs`: one hook line, `Document::update_highlights`), it resolves the text nodes each range covers and
  pushes each node's highlights to its text run (`CharacterData::set_text_run_highlights`; a new display list, no relayout). It
  keeps the per-node result for layout to read when it builds a run (`LayoutDom<Node>::highlights_for_text_node`); the text of a text
  control gets its composition from the control (`composition_for_layout`). `NodeFlags::OVERLAPS_HIGHLIGHT` (bit 4) lets layout ask
  only the nodes that have one. API: `set(kind, ranges)`, `clear(kind)`, `clear_all()`; the find, text-fragment and spell-check
  lanes are its next producers.
- **Why:** composition underlines inside `contenteditable` (EB11) and, later, find in page, text fragments and spell check.
- **Upstream:** none. **Tested by:** the pure parts in `servo-layout-api` and `servo-layout`; the script side by the compile and
  by `servo/tests/input_methods.rs` (composition in an editing host registers its range here). **Drop when:** never as a whole.
- **Cost:** `update` recomputes per reflow while the set is not empty; producers so far are small ranges. Not measured.

### 17. IME composition and the text input state (EB11) — new `dom/document/text_input_state.rs`, `dom/execcommand/composition.rs`; `dom/document/{document_event_handler,editing,document,mod}.rs`, `dom/execcommand/execcommands.rs`, `dom/html/form_controls/{text_input,text_control,htmlinputelement,htmltextareaelement}.rs`, `dom/html/form_controls/input_type/text_input_widget.rs`

- **What:** `ImeEvent::{Commit, SetMarkedText, InsertText}` (see `servo-embedder-traits/MERCURY.md`) and the events in the order
  Chromium fires them (`compositionstart`, `compositionupdate`, a non-cancelable `beforeinput`, `input` with `insertCompositionText`
  and `isComposing`, then `compositionend` exactly once; `Commit("")` cancels). `ImeState` (`text_input_state.rs`) keeps the
  composition, resolves replacement ranges (honoured only for the last `sequence` sent, an unchanged text window, on character
  boundaries; never in a password field, never outside the editable) and sends `TextMsg::InputState` when the focused editable's
  text, selection, composition or caret rectangle changes (`None` when focus leaves an editable). **Text controls:** `TextInput`
  keeps a `composition` range; updates replace it instead of selecting the inserted text; `EndComposition(text)` now applies the
  final text (it used to drop it); the marked range reaches layout through `composition_for_layout` and
  `TextInputWidget::set_text_run_highlights` (`Composition`, `CompositionSelected`). **Editing hosts:** the refusal of
  `StartComposition`/`EndComposition` at `editing.rs:397-400` is gone; `inserttext` runs through `exec_command_with_input_events`
  with the `insertCompositionText`/`insertReplacementText` event parameters (`composition.rs`), and the marked text is a live DOM
  `Range` registered as `Composition` in the highlight set. **Hooks:** `document_event_handler.rs` (field `ime`, the new
  `handle_ime_event` arms, `handle_ime_commit` of #49400, a flush after keyboard, IME, mouse and touch events), and
  `Document::update_the_rendering` (`document.rs`: one line after the reflow, `flush_text_input_state_after_reflow`).
- **Decisions:** a cancel fires `beforeinput` and `input` (data `""`) before `compositionend`, so React and friends see the value
  change; `Dismissed` ends an open composition with `compositionend` and keeps the text; `InsertText`/`Commit` during a
  composition finish it with that text. The caret rectangle is an estimate (layout has no query for a range's box; it is exact for
  monospace text), measured once for a newly focused editable and while composing, and after a reflow; it is relative to the frame
  like `ShowEmbedderControl`'s rectangle. The text of an editing host's state is the plain text of the block that holds the
  selection. **Cost:** a flush first compares a *stamp* (a text control keeps a content counter bumped at the two places that write
  its text, plus its edit point, selection origin and composition; an editing host's block has the DOM version number of
  `inclusive_descendants_version`, plus the selection and marked ranges) with the last one, and returns before it copies any
  text when nothing changed and the caret rectangle needs no new measurement; so a reflow caused elsewhere on the page (an
  animation) costs one comparison, whatever the size of the text. A state costs one copy of the control's text per change.
  `SetMarkedText` and `InsertText` force a style reflow once each (`is_still_rendered`: an event listener may have hidden the
  element); that is one per keystroke of an input method, not per frame. **Document id:** every state carries the document's
  pipeline id and "nothing focused" is the separate `TextMsg::InputCleared(id)`, so the browser can ignore the late "cleared" of a
  page after the state of an iframe's field arrived. A composition left behind by a focus change between two input method events
  ends with its own `compositionend` before the next event is handled.
- **Why:** Chinese, Japanese and Korean input, dead keys, the emoji picker, dictation and the accent menu (R14 EB11, P0).
- **Upstream:** the Commit part is servo/servo#49400 (merge commit `13fbe153e`, drop at the bump that has it); the rest is Mercury's.
  **Tested by:** `servo/tests/mercury_ime.rs` (25 tests; `make engine-tests`, see `servo/MERCURY.md`) and the `#[cfg(test)]` modules of
  `composition.rs` and `text_input_state.rs` (`make engine-tests` runs `cargo test -p servo-script --lib`); nothing was seen in a
  window. **Unverified against Chromium or WPT:** the order of the composition events (on a commit there is no `compositionupdate`
  that carries the final text, and a commit of the text that is already marked still fires a second `beforeinput`/`input`) and
  the order of `compositionend` and `blur` (here `compositionend` can follow `blur`, from the blur handler's flush): run WPT
  `uievents/composition` and `editing/` composition tests and align, or soften the wording. **Drop when:** never as a whole; if a bump brings composition for editing hosts, `composition.rs` and the host half of
  `ImeState` go.

## Changes: text, lane txt-1b (9 Dec 2026)

The follow-ups of lane txt-1 (`lane-txt-1-report.md` "Open items" 7).

### 23. A script change of `start`, `reversed` or `value` renumbers the list (TXT-1b) — `dom/html/grouping_content/{htmlolistelement,htmllielement}.rs`, `dom/node/virtualmethods.rs`

- **What:** `attribute_mutated` on `<ol>` (for `start` and `reversed`) and on `<li>` (for `value`) dirties the node with
  `NodeDamage::ContentOrHeritage`. The counter pass of `servo-layout` reads these attributes from the DOM
  (`counter_walk.rs`), not through a style property, so before this a `setAttribute` (or the IDL setter) left no restyle
  damage at all and the markers kept their old numbers. `vtable_for` needs an arm for `HTMLOListElement` (it had none:
  only elements with a `VirtualMethods` impl of their own have one), so its override is reached at all.
- **Why:** `list.start = 5` has to renumber the list, as it does in every browser.
- **Tested by:** `servo/tests/mercury_lists.rs` (engine, `make engine-tests`): the x of the text after the number of an
  item whose `::before` shows `counter(list-item)` moves right after `start` is set to 100, after a reversed list gains a
  `start`, and after `<li value>`.
- **Drop when:** never (HTML attribute behaviour, not a backport).

### 24. The caret rectangle follows the writing mode and the direction (TXT-1b) — `dom/document/text_input_state.rs`

- **What:** `measure_caret_rect` reads the writing mode and the direction of the editable (once, after the box query)
  and passes them to `TextWindow::estimate_caret_rect_in_direction` (`servo-embedder-traits`, see its `MERCURY.md`): a
  right-to-left line measures the caret from its right edge, and in a vertical writing mode the caret moves down its
  column and is a horizontal segment.
- **Why:** the candidate window of an input method must sit at the caret in RTL and vertical text too.
- **Tested by:** the unit tests of `estimate_caret_rect_in_direction` (`make vendored-tests`,
  `servo-embedder-traits`). Not seen in a window.
- **Drop when:** never needed upstream.

## Changes: Media Source Extensions (lane med-1, MSE by Plan B, 20 Nov 2026)

Behind `dom_media_source_enabled` (off by default; `MERCURY_DEV_MSE=1` turns it on for development, see
`docs/developer-guide/media-source.md`). The DOM objects are carried from servo/servo#47269
(decomoraes, MPL-2.0; the pull request was closed unmerged on 16 Aug 2026 after its author said it was written with an LLM, so Servo never reviewed the carried code, and Mercury re-checked it: see the guide: `MediaSource`, `SourceBuffer`, `SourceBufferList`, the object URL store, the
`HTMLMediaElement` attach and detach steps) and **thinned**: Mercury's own Servo-free crate
`crates/mercury-mse` owns every spec algorithm that needs no DOM object (readyState, duration,
`endOfStream`, the buffered intersection, abort, remove, `changeType`, the append window, the timestamp
offset, the mode, the track buffers, the byte-stream parsers, quota and eviction), and a GStreamer source
element in `crates/mercury-mse-gst` feeds the player. The DOM calls `MediaSourceBackend` and turns its
`MseEvent`s into events and media element notifications. The PR's `bytestream.rs`, its parser and its
`push_data` data plane are not carried; nothing is ever pushed to the player.

1. **`dom/mse/` (new directory):** `mediasource.rs`, `sourcebuffer.rs`, `sourcebufferlist.rs`, `mod.rs`, and
   `mediaelement.rs` (Mercury's own element side, declared by `htmlmediaelement.rs`, see item 5).
   Each file's header names the PR. `MediaSource` creates its backend through
   `ServoMedia::create_media_source` with a `GenericCallback` that only queues a media element task (the
   media element's own player-callback pattern, with a weak reference so the object stays collectable),
   and handles the `MseEvent`s there. `SourceBuffer` keeps the JavaScript-visible `updating` flag as the
   specification's tasks publish it (cleared by the task that handles `AppendDone`, `AppendError`,
   `RemoveDone`), the last known attribute values for a removed buffer, and empty `audioTracks` and
   `videoTracks`. Left out: `textTracks` (this Servo's `TextTrackList` needs a media element), the
   contents of the track lists, `ManagedMediaSource`, `BufferedChangeEvent`, `MediaSourceHandle`, MSE in
   workers (`canConstructInDedicatedWorker` is false).
2. **`dom/mod.rs`:** `pub(crate) mod mse;` and its glob re-export (the bindings look interfaces up as
   `crate::dom::<lowercase name>::<Name>`).
3. **`dom/globalscope/globalscope.rs`:** `media_source_url_store` and `track_media_source_url`,
   `media_source_for_url`, `forget_media_source_url` (a `MediaSource` never leaves its thread, so unlike a
   blob URL its entry cannot live in the file manager). Carried from the PR.
4. **`dom/url/url.rs`:** `URL.createObjectURL(MediaSource)` (`CreateObjectURL_`) and `revokeObjectURL` for
   it. Carried from the PR.
5. **`dom/html/embedded_content/htmlmediaelement.rs`** (hot file, every hunk marked `Mercury (MED-1)`;
   the line numbers are approximate (they date from the first MED-1 commit and moved when the `media_source_*`
   block left the file): `grep -n "Mercury (MED-1)"` finds every hook, for the next Servo bump):
   * 36, 63, 93: imports. 134-155: `SrcObject::MediaSource` and the union conversion
     (`MediaStreamOrMediaSourceOrBlob`; the IDL union gained `MediaSource`). 300-304, 475: the
     `media_source` field. 1353-1360: `load_from_src_attribute` makes `Resource::MediaSource` for a URL in
     the object URL store. 1669-1690: `resource_fetch_algorithm` attaches first (failure steps when the
     source is not closed or was attached before), then creates the player, and detaches if that fails.
     1746-1752: the new `Resource::MediaSource` and `SrcObject::MediaSource` arms fetch nothing. 1840:
     `in_error_state` is `pub(crate)`.
   * The `media_source_*` functions are **not in this file**: they are in the new `dom/mse/mediaelement.rs`
     (an `impl HTMLMediaElement` that this file declares as a child module with one `#[path =
     "../../mse/mediaelement.rs"] mod mediaelement_mse;` line, so it sees the element's private items and no
     upstream item changed its visibility), and a three-line comment marks the place where they used to be
     (after `in_error_state`). They are `media_source_for_resource`,
     `queue_media_source_stop_delaying_the_load_event`, `detach_media_source`,
     `media_source_position_changed`, `media_source_seeking`, `media_source_update_ready_state` (readiness
     from `element_ready_state` around the position: HAVE_METADATA outside the buffered ranges, HAVE_ENOUGH_DATA
     once ended, HAVE_CURRENT_DATA at the end), `media_source_metadata_received` (the "once enough of the
     media data has been fetched" steps), `media_source_init_received`, `media_source_duration_changed`
     (idempotent), `media_source_end_of_stream`, `media_source_error`. The first seven are `pub(super)`, the rest
     `pub(crate)`.
   * 2498-2503: `seek` calls `media_source_seeking` after setting the new position. 2565-2573, 2636-2670:
     `create_media_player` (`StreamType::MediaSource`, `connect_media_source` as the player's first call, no
     download buffering). 2713: `reset_media_player` detaches the MediaSource after the player is dropped.
   * 2887, 3133, 3300-3315: `playback_metadata_updated` and `playback_duration_changed` ignore the media
     engine for a MediaSource element; `playback_state_changed` never upgrades readiness from the
     pipeline's state. 3338, 3966: `seekable` and `Buffered` come from the backend. 3735: `GetSrcObject`.
     4247: the `Resource::MediaSource` variant. 4784: `PositionChanged` tells the backend and re-evaluates the
     readiness.
6. **`servo-script-bindings` (see its `MERCURY.md`):** `MediaSource.webidl`, `SourceBuffer.webidl`,
   `SourceBufferList.webidl`, `URL.webidl` (the overload), `HTMLMediaElement.webidl` (the union),
   `Bindings.conf` (`cx` lists and `weakReferenceable` for `MediaSource`).

### MED-1b (22 Nov 2026): the two blockers, `getVideoPlaybackQuality`, track lists

7. **`dom/mse/` (Mercury's own files):** `stall.rs` (the `StallController` of `crates/mercury-mse`, which owns
   the guard and the "re-check pending" flag, and a clock for it, kept on the `MediaSource` so the element
   struct gets no field), `tracks.rs`
   (the contents of `SourceBuffer.audioTracks`/`videoTracks` and of the element's lists: `AudioTrack` and
   `VideoTrack` per `TrackInfo`, `addtrack`/`removetrack`; lists are rebuilt with `clear` and `add` because the
   upstream lists have no `remove`), `videoplaybackquality.rs` (the `VideoPlaybackQuality` object). In the
   carried files: `sourcebuffer.rs` keeps a `SourceBufferOps` (the pure operation state of
   `crates/mercury-mse/src/source_buffer_ops.rs`: pending operation, `updating`, the events of each
   transition, `abort()` refused while a removal is pending) and maps its `SbEvent`s to tasks; it takes the
   `OpId` of every completion event (`operation_finished(op)`, `operation_failed(op)`); `mediasource.rs`
   passes it, calls `init_received`/`remove_tracks`, owns the `StallState`. `mediaelement.rs`:
   `media_source_update_ready_state` now ends in `media_source_check_stall` (the raw element facts go to
   `StallController::step`; the DOM keeps the pipeline pause and resume through `update_media_state` and a
   re-check thread for the delay the controller returns, at most 260 ms), `media_source_stalled`,
   `media_source_position_changed` (drops the player's position while seeking: `forward_position`),
   `media_state_decision` and `media_waiting_fires` (the two decisions of item 8, from
   `crates/mercury-mse/src/media_state.rs`), `player_video_playback_quality`.
8. **`htmlmediaelement.rs`, hunks marked `Mercury (MED-1b)` (`grep -n "MED-1b"`):** a `use` line for
   `MediaStateAction`; in `update_media_state` (about lines 500-535) the play and pause branches test
   `media_state_decision(is_playing)` (`media_state_action` of `mercury-mse`) instead of the published
   conditions: with a MediaSource attached the pipeline is not resumed while `media_source_stalled()`, and an
   element that is playing and may play on is no longer paused (published: `else if is_playing && pause()`
   paused it whenever it was called while playing). **This first hunk is gated on a MediaSource being
   attached:** without one `media_state_action(.., media_source_attached = false)` is the published decision
   byte for byte (a table test compares all 16 inputs), so a plain `<video>`/`<audio>` is unchanged. **F6
   (`sdd/deferred-hands-on.md` section F, item F6: pause, resume, seek, loop, ended and a stalled network source
   on a plain file, in a window) is the gate for removing the gate** (pass `true` instead of
   `media_source.get().is_some()` in `media_state_decision`). In `change_ready_state` (about line 1120) the
   `waiting` condition is `media_waiting_fires(old, new, was_potentially_playing)` (`waiting_fires` of
   `mercury-mse`); published, it tested `!self.error.get().is_none()`, so `waiting` fired only for an element
   with an error. **The second hunk is gated too:** `waiting_fires` takes `media_source_attached`, and without
   a MediaSource it keeps the published polarity (`error.is_some()`), so a plain `<video>`/`<audio>` is
   unchanged until F6 has passed (the same gate as the first hunk; `media_source.get().is_some()` is the
   argument). `waiting_fires` has table tests over every input for both polarities. **Drop both at B1 if Servo
   has fixed them itself** (check then); if only the second is fixed nothing doubles, because the guard fires
   no events. They stay Mercury patches: nothing is sent to Servo.
9. **`htmlvideoelement.rs`:** `GetVideoPlaybackQuality` (one method) and its `use` line, `Mercury (MED-1b)`.
10. **`servo-script-bindings`:** `VideoPlaybackQuality.webidl`, the `getVideoPlaybackQuality()` partial in
    `HTMLVideoElement.webidl`, `Bindings.conf` (`cx` for `GetVideoPlaybackQuality`), all behind
    `dom_media_source_enabled`. **Drop when** Servo 0.9 has `getVideoPlaybackQuality`, track list content on
    `SourceBuffer` or Igalia's MSE (servo/servo#44403).

**Not run in a window** (the screen was locked): the DOM compiles and its pure logic is tested in
`crates/mercury-mse`; the pages `tests/pages/mse-*.html` are written and unrun. Dropped when a Servo release
has its own MSE (servo/servo#44403) and Mercury moves to it.

## Changes: network, storage and web-compat (lane net-1, 21 Nov 2026)

### 18. `document.cookie` goes through the network policy (EC5, EC6) — `dom/document/document.rs`

`Document::GetCookie` and `SetCookie` (0.8.0 lines about 6805 and 6827) send the two new messages
`GetCookieStringForDocument` / `SetCookiesForDocument` (see `servo-net-traits/MERCURY.md`) with `determine_the_network_partition_key()` and
the window's web view id, instead of `GetCookieStringForUrl` / `SetCookiesForUrl`. One import line (47) and the sends. Tested by
`servo-net/tests/cookie_policy.rs` (the resource thread's side). Drop when Servo filters `document.cookie` by site itself.

### 19. `navigator.globalPrivacyControl` (EC25) — `dom/navigator/navigator.rs`, `dom/workers/workernavigator.rs`

A `NavigatorGPC` mixin (`Navigator.webidl`, no `Pref`: the attribute is always there and reads `false` when the signal is off, as the
specification says; <https://privacycg.github.io/gpc-spec/>) included by `Navigator` and `WorkerNavigator`; both implement it as
`pref!(privacy_gpc_enabled)`. Mercury sets the preference and the network policy's header switch from one place
(`talaria-servo/src/net_policy.rs`), so the header and the attribute agree. Tested by `talaria-servo`'s `net_policy` tests (the
agreement) and, in a window, `tests/pages/compat-locks.html` and `net-cookies.html` (they print the attribute; not run here).
Drop when Servo ships the attribute.

### 20. The Web Locks API (ED4) — new `dom/weblock/` (`mod.rs`, `lock.rs`, `lockmanager.rs`), `dom/mod.rs`, `dom/abort/abortsignal.rs`, `tasks/task_manager.rs`, `tasks/task_source.rs`, `dom/navigator/navigator.rs`, `dom/workers/workernavigator.rs`

Carried from servo/servo#47981 (xbwwj, draft, MPL-2.0; the files keep the upstream header and name the source), reworked because the
draft does not work as written: a lock was never released and the promise of `request()` never settled, `ifAvailable` was inverted,
`steal` told nobody, the argument checks never all ran, `as_window()` panicked in a worker and an abort after the grant still rejected
the promise. `LockManager`, `Lock` and `navigator.locks` carry `Pref="dom_web_locks_enabled"`; **Mercury pins that preference off**
(`talaria-servo/src/engine_prefs.rs`) until `tests/pages/compat-locks.html` has run in a window, so nothing is exposed yet. A lock is
released when its window, worker or process goes away (see `servo-storage/MERCURY.md`). The hook lines in upstream files:
`dom/mod.rs` 360, `dom/abort/abortsignal.rs` 21-223 (`AbortAlgorithm::AbortLockRequest`; one hunk of the draft did not apply and was
redone by hand), `tasks/task_manager.rs` 169 and `tasks/task_source.rs` 58, 91 (a task source for locks), the two navigators. Tested
by 8 unit tests in `dom/weblock/mod.rs` (they need this crate to compile; run with `cargo test --release -p servo-script --lib
weblock`) and the storage tests. Drop at the Servo bump that contains PR #47981.

### 21. IndexedDB: index queries, multiEntry, no panics (ED3) — `dom/indexeddb/{idbcursor,idbdatabase,idbfactory,idbindex,idbobjectstore,idbopendbrequest,idbrequest,idbtransaction,key}.rs`

WhatsApp Web hangs at "Loading your chats" partly on IndexedDB (servo/servo#47893). Sources, all MPL-2.0: LunarWerxs `pr/indexeddb`
commit `860d2eff1` (no panic in `clear_upgrade_transaction`, applied as it is; the fork's branches are written with an AI assistant,
so this is unreviewed upstream-adjacent code); LunarWerxs `4b07849e2`, `098e8a02c` and `c609fcd06` hand-ported onto 0.8's `idbindex.rs`,
`idbcursor.rs` and `idbrequest.rs` (they are stacked on that branch's own cursor code and do not apply; `223fd9c09` and `8ba38afaa`
are already in 0.8); servo/servo#45559 (skyz1, open) hand-ported into `key.rs` for multiEntry key extraction. What it does:
`IDBIndex.get`, `getKey`, `getAll`, `getAllKeys` and `count` (the IDL lines are uncommented), `get`/`getKey` require a key
(`DataError`), index cursors keep their position and ask through their index (in 0.8 an index cursor walked the store's keys),
multiEntry indexes, `IDBRequest.source` as the `(IDBObjectStore or IDBIndex or IDBCursor)?` union, and every backend failure on
the paths that were `unwrap()`/`expect()` becomes a DOM exception (`QuotaExceededError`, `AbortError`, `ConstraintError`, else
`OperationError`; the backend's details are logged, not handed to the page) instead of a panic of the content process.
**Limits (ED3; net-1 review, finding 3; STO-1b).** 0.8's SQLite backend creates the index tables and cannot evaluate key paths (values
are opaque structured-clone blobs), so all key extraction stays in script. Mercury sends the keys of every record in every index with
the put, and the backend keeps them (`servo-storage/MERCURY.md`): non-unique indexes in `index_data`, unique ones in
`unique_index_data`, so a duplicate unique key is refused on `put`/`add`/`cursor.update` (`ConstraintError`). An index query
(`get`, `getAll`, `count`, ...) and the first step of an index cursor now ask the backend for the records of that index in the range
(`AsyncReadOnlyOperation::IterateIndex`; `count` is `CountIndex`): they used to ask for the whole object store and read, extract and
sort every value in script, which was linear in the size of the store. An index cursor keeps the records of its first step (the
snapshot, dropped when a request writes to the store), so a full walk is one backend query. `createIndex` also fills the rows of the
new index for records that already existed (`AsyncSchemaOperation::BackfillIndex`; the script sends the keys and a hash of the stored
bytes, so a write between the scan and the backfill is not overwritten with stale keys; a duplicate in a unique index aborts the
upgrade). A database written before this change is migrated when it is upgraded: for each index of each existing store the upgrade
asks whether it has rows, and an empty index is scanned and backfilled (an index that has rows is left alone). A query on an index
whose backfill is queued waits for it, so the backend processes the backfill first and a query in the upgrade handler sees the
migrated rows. A backfill whose store was deleted in the same upgrade does nothing instead of aborting it. What remains: the cost
of extracting keys in script is still paid on writes. `IDBTransaction.commit()` already exists in 0.8 and is unchanged apart from
its failure paths. Tested by the unit tests in `key.rs` (`index_keys_of`, error mapping), `idbindex.rs` (the backfill entries), the
engine tests in `servo-storage` (`index_rows.rs`), and the page `tests/pages/compat-indexeddb.html`, which replays the WhatsApp
sequence (not run in a window).
Drop when upstream completes IndexedDB indexes (servo#47893's gaps).

### 22. The network partition key of nested navigations, workers and worklets (EC5, EC6) — `navigation.rs`, `event_loop/script_thread.rs`, `dom/globalscope/globalscope.rs`, `dom/window/window.rs`, `dom/workers/{workerglobalscope,dedicatedworkerglobalscope,sharedworkerglobalscope}.rs`, `dom/worklet/worklet.rs`

- **What:** every `RequestClient` now carries the top-level site (the network partition key) of the page it belongs to. A document's
  already did; a **worker's** is the creator's (`WorkerGlobalScopeInit.network_partition_key`, filled in
  `prepare_workerscope_init`, stored in `WorkerGlobalScope`, read by `GlobalScope::request_client`), a **worklet's** module fetch takes
  the document's, and the navigation request of a **nested frame** takes its parent document's
  (`ScriptThread::network_partition_key_of_load`; `None` for a top-level load and for a parent that is not in this script thread).
  `InProgressLoad::request_builder` takes the key and sets `RequestClient::browser_initiated_navigation` (false for a load that came from a
  script, true for the browser's own: a typed address, a reload, a traversal, WebDriver).
- **Why:** the network policy used to guess the top-level site of such a request from a record of what the web view had started
  to load, which a page could poison (net-1 review, finding 1), and could not tell a typed address from a script navigation that
  starts from an opaque origin (finding 2).
- **Tested by:** compiling this crate; the network side in `servo-net/tests` (`net_policy.rs`, `cookie_policy.rs`). Nothing here has been run in a
  window: a worker's first-party request carrying its cookie, a nested frame's navigation and a sandboxed script navigation are open items.
- **Drop when:** Servo fills the partition key of nested navigations and workers itself.

## Changes: print, lane print-1 (26 Nov 2026)

### print-1: `window.print()` asks the browser — `dom/window/print.rs`, `dom/window/window.rs`, `dom/window/mod.rs`

- **What:** `Window::Print` (in `window.rs`, the `WindowMethods` impl) calls `mercury_print`, which sends
  `EmbedderMsg::Mercury(Some(webview_id), MercuryEmbedderMsg::Print(PrintMsg::Requested { initiated_by_script: true }))`.
  It is sent only when the document is fully active and its sandbox allows modals (`may_print`, a pure function with unit
  tests). Nothing waits for an answer, and the page is not read.
- **Why:** the browser prints a page (the Print menu and ⌘P in print-1); `window.print()` is the page's way to ask. It is
  not a modal dialog, so it does not block the script.
- **Tested by:** `may_print` unit tests in `dom/window/print.rs`; `talaria-servo`'s `print_requests` and `mercury_messages`
  tests.
- **Drop when:** never needed upstream; Servo's `print()` (if implemented) should replace this stub.


## Changes: network, storage and web-compat (lane net-2, 9 Dec 2026)

### 23. Third-party storage keys at the storage call sites (EC8) — new `dom/globalscope/mercury_storage_key.rs`; `dom/storage/{storage,storagemanager}.rs`, `dom/indexeddb/{idbdatabase,idbfactory,idbobjectstore,idbrequest,idbtransaction}.rs`, `dom/serviceworker/{cache,cachestorage}.rs`, `dom/globalscope/{mod,broadcastchannel}.rs`, `dom/workers/{sharedworker,sharedworkerglobalscope}.rs`

- **What:** `GlobalScope::storage_origin()` (new file) returns `storage_traits::mercury_partition::storage_origin(origin,
  site of the origin, network partition key)`: the plain origin in a first-party context, a synthetic
  `<len>.<top-level site>.<host>.partition.invalid` origin in a third-party one. The mechanical rule: every
  `X.origin().immutable().clone()` handed to a storage thread (web storage, StorageManager, IndexedDB, Cache Storage),
  and the origins of BroadcastChannel messages and the SharedWorker storage key, becomes `X.storage_origin()`;
  `SharedWorkerStorageKey::for_window` uses it too. `domain` is added in `dom/globalscope/mod.rs`. The site is computed
  with `mercury_partition::site_of_host`, so an IP literal (an IPv4 page, `reg_suffix` gives `"0.1"`) is first party to
  itself instead of being partitioned.
- **Why:** EC8: a third party's storage is partitioned by top-level site without changing any storage protocol enum
  (decision N2-D5). The key function and its tests are in `servo-storage-traits/mercury_partition.rs` and
  `servo-storage/tests`.
- **Tested by:** compiling this crate (`cargo check -p servo-script --all-targets`); the key function by
  `servo-storage/tests/{mercury_partition,webstorage}.rs`. No script test target runs these call sites.
- **Drop when:** Servo partitions storage itself (Client-Side Storage Partitioning).

## Changes made by lane ext-engine-a (user scripts, 9 Dec 2026)

### URL-filtered user scripts and styles at their injection points (EE20) — `mercury/ext/` (new), `lib.rs`, `event_loop/script_thread.rs`, `dom/window/window.rs`, `dom/document/document.rs`, `dom/userscripts.rs`, `dom/html/embedded_content/htmliframeelement.rs`

- **What:** the new `mercury/ext/user_content.rs` filters a `UserContentManager`'s registrations for each
  document with the pure model in `servo-embedder-traits` (`select_injections`) and runs the selected
  scripts at document start (in `ScriptThread::load`, after `ActivateDocument`, before the parser), end
  (at the start of the DOMContentLoaded task) and idle (right after the load event). The initial
  `about:blank` frame gets start, end and idle straight away; it also inherits its web view's
  `UserContentManagerId` (recorded per web view in the new file) instead of `None`. In `load`, the manager's
  script and style-sheet lists are filtered per document (styles keep the options they were registered
  with). `dom/userscripts.rs` keeps running only legacy scripts (no injection options) at `<head>`
  insertion, as before.
- **Why:** R14e EE20: a user script or content script must run only on the URLs, frames and worlds it was
  registered for, and at the requested time. An isolated-world script is skipped with a `warn!` until
  EE21 adds the world (spec D6), never run in the page world.
- **Tested by:** `crates/mercury-engine-tests` (the `ext_engine` target) against a headless engine; the
  pure filtering is tested in `servo-embedder-traits`' `mercury/ext/` unit tests. Nothing here has been run
  in a window.
- **Drop when:** never needed upstream; keep with the scaffold.
## Changes: clipboard, lane txt-2 (T3)

### 23. Clipboard writes and reads carry their source, origin and reply (EB13, ED16) — new `dom/mercury_clipboard.rs`; `dom/mod.rs`, `dom/document/editing.rs`, `dom/clipboard/clipboard.rs`

- **What:** the copy, cut, paste and drag-data writes send `TextMsg::ClipboardWrite` with a `ClipboardSource` (`UserAction` here) and the page's
  `ClipboardOrigin` (origin, top-level origin, top-level flag, same-origin with top, transient activation), instead of the bare
  `SetClipboardText`/`GetClipboardText`. `Clipboard.writeText` and `Clipboard.readText` send with `AsyncApi`, after a gate: a transient
  activation and a same-origin document with the top level (spec D7). A failed gate rejects `NotAllowedError` with no message to the
  embedder. A refusal from the embedder, or a dropped reply, rejects `NotAllowedError` on the clipboard task source; the old
  `callback_promise` unwrapped the reply and would have panicked.
- **Removed:** `write_blobs_and_option_to_the_clipboard`, `handle_response` and the two `RepresentationData*` handlers in `dom/clipboard/clipboard.rs`
  (no caller after the change; the same handlers in `clipboarditem.rs` stay).
- **Not changed:** the context-menu Copy Link and Copy Image Link in `dom/document/document_embedder_controls.rs` still send `SetClipboardText`;
  they move to the request in a later change.
- **Why:** the browser must see who copies or reads, and from which origin, to show an access prompt and to refuse writes it has not
  allowed (EB13). A page must not wait forever for a reply that never comes.
- **Tested by:** `dom/mercury_clipboard.rs` (`a_refusal_maps_to_not_allowed_error`); `third_party/servo/tests/mercury_clipboard.rs`.
- **Drop when:** Servo sends the clipboard source and origin itself, or Mercury's clipboard request is the only path.

### 25. Copy puts HTML and images on the clipboard; paste offers text and sanitised HTML (EB13) — new `dom/mercury_copy.rs`; `dom/mod.rs`, `dom/document/editing.rs`, `dom/document/document_embedder_controls.rs`

- **What:** a copy or cut of a document selection sends a `text/html` item beside `text/plain`: the range's contents
  serialised by Servo's own serializer, wrapped in the inline-formatting ancestors of the common ancestor (the Gecko
  `nsDocumentEncoder` context rule, `wrapper_tags`) under a `<meta charset='utf-8'>`, refused over 1 MiB (`cap_html`).
  The context menu gains "Copy Image", which sends the image's straight RGBA8 pixels as `RawImage` (16 Mpixel cap)
  through the clipboard write with `ClipboardSource::ContextMenu`. A page's paste event is offered `text/html` beside
  `text/plain`, after the Sanitizer's default configuration. A paste or cut in an editing host goes through the same
  `inserttext`/`delete` execCommand path as the keyboard (its events come from execCommand, not fired twice here).
- **Why:** a copied word should keep its bold or its link in another app, and a page's paste handler must never see
  unsanitised HTML from the system clipboard (spec D4-D6).
- **Tested by:** `dom/mercury_copy.rs` unit tests (`wrapper_tags_*`, `cap_html_refuses_over_a_mebibyte`,
  `an_oversized_image_is_not_copied`); `third_party/servo/tests/mercury_clipboard.rs`.
- **Drop when:** Servo copies rich content itself, or the desktop encodes images.

### 26. `Clipboard.read()` and `write()` with `ClipboardItem` (ED16) — `dom/clipboard/clipboard.rs`, `dom/clipboard/clipboarditem.rs`

- **What:** `read()` asks the embedder through the same gate, origin and reply as `readText`, and builds one
  `ClipboardItem` with a representation per supported type the delegate returned (`text/plain`, `text/html`,
  `image/png`; others are skipped). `write(items)` awaits each representation's data promise (a `Blob` or a
  `DOMString`), turns it into bytes, refuses a type the engine cannot write with `NotAllowedError` (as Chromium
  does), and sends one `AsyncApi` write. `ClipboardItem` gains a constructor from representations for `read()`.
- **Why:** ED16: the page needs the item-based methods beside the text ones, with the same origin gate.
- **Tested by:** `third_party/servo/tests/mercury_clipboard.rs`.
- **Drop when:** Servo implements the async clipboard API's item methods itself.

### 27. The context menu's details and the media actions (EB12) — new `dom/mercury_forms.rs`; `dom/mod.rs`, `dom/document/document_embedder_controls.rs`

- **What:** `ContextMenuElementInformation.details` is filled with the selection text (2,000-char cap, none
  for a password field), the link text (500), the page URL (the top level's only when local), the frame URL,
  the top-level flag, the media state of the nearest `<video>`/`<audio>` (shadow-including, so the UA
  controls are not a wall), the editable state and the password flag. The menu lists Play/Pause,
  Mute/Unmute, Loop and Show Controls on media, and `MediaContextAction` acts on the element.
- **Why:** EB12: Mercury's own menu entries need the page data, and the engine must run the actions that
  need page state (the shell runs the rest from the details).
- **Tested by:** `third_party/servo/tests/mercury_context_menu.rs`.
- **Drop when:** Servo's `ContextMenuElementInformation` carries this and the media actions are upstream.

### 28. Date and time pickers, `showPicker()` and the validation message (ED15) — `dom/html/form_controls/htmlinputelement.rs` (backport of servo/servo#50032), `dom/html/form_controls/input_type/{date,time,month,week,datetime_local}_input_type.rs`, `dom/html/form_controls/input_type/mod.rs`, `dom/document/document_embedder_controls.rs`, `dom/document/editing.rs`, `dom/form/validation.rs`, `dom/html/form_controls/htmlformelement.rs`, `dom/mercury_forms.rs`

- **What:** a click (or `showPicker()`) on a date/time input sends `EmbedderControlRequest::DateTimePicker` with the kind, the sanitised value and the raw min/max/step; the answer is sanitised by the input and fires `input` then `change` only when the value changed (`Drop` cancels). `showPicker()` throws `InvalidStateError` (not mutable), `SecurityError` (cross-origin frame, except file and color) and `NotAllowedError` (no transient activation), the steps of servo/servo#50032. `reportValidity()` and a form's interactive validation send `EmbedderControlRequest::ValidationMessage` (300-char cap) instead of printing to the console, and the input's blur hides it.
- **Why:** the browser can only show a picker or a validation bubble if the engine asks it to; printing a validation error to stdout is not user-visible (ED15, spec D9/D10).
- **Tested by:** `third_party/servo/tests/mercury_forms.rs`.
- **Drop when:** Servo has showPicker() (#50032) and sends the validation message to the embedder.

### 29. The password hooks: a focused field, a submitted password form, a checked fill (EC47) — `dom/mercury_forms.rs`; `dom/html/form_controls/htmlinputelement.rs`, `dom/html/form_controls/htmlformelement.rs`, `dom/document/document_embedder_controls.rs`

- **What:** a focus on a fillable input (or any input of a form with a password) sends `TextMsg::FieldFocus` with the `InputMethod` control's id, the document's own origin, its top-level site, the cross-site flag, the activation and the password flag. A non-cancelled, valid submit of a form with a non-empty visible password sends `TextMsg::PasswordSubmitted` (first password, a second different one as `new_password`, the preceding visible text/email/tel input as `username`). `InputMethod(Fill{text})` reaches `fill_credential`, which checks the element is still connected, enabled, not read-only, rendered, of a fillable type and in the document whose origin was recorded at focus, then sets the value and fires trusted `input`/`change`; the control is re-registered under the same id afterwards.
- **Why:** the password manager needs the real origin (not a script's claim), the form facts and a checked fill (EC47, R6 §6).
- **Tested by:** `third_party/servo/tests/mercury_forms.rs` (the focus, submission and fill tests).
- **Drop when:** Servo (or the password manager lane) provides these hooks.
## Changes: layout (lane lay-2, 9 Dec 2026)

### 23. The select chevron is a marked UA decoration (ED32) — `dom/html/form_controls/htmlselectelement.rs`

- **What:** the chevron container of the select's UA shadow tree gets a
  `data-servo-ua-decoration` attribute (`store_for_shadow_tree`, one line). `servo-layout`'s
  `dom_traversal.rs` builds no box for a marked element when the UA widget host's used
  `appearance` is `none`, so `select { appearance: none }` shows only the author's own arrow.
  `layout.css.appearance.enabled` is in Mercury's `STYLO_PREFS`.
- **Why:** servo/servo#46211: the native arrow and the author's SVG arrow were both shown, because
  `appearance` was not parsed at all.
- **Upstream:** none.
- **Tested by:** `tests/pages/compat-appearance.html` (the computed value; the chevron is visual).
- **Drop when:** Servo implements `appearance` for its UA widgets.
## Changes: smooth scrolling (lane scr-1, 10 Dec 2026)

### The smooth-scroll easing and state (ED20) — new `dom/window/smooth_scroll.rs`, `dom/window/mod.rs`

- **What:** `SmoothScrollTarget` (the viewport of a `Document`, or an `Element`), `SmoothScroll` (scroll id,
  target, from, to, start time) and the DOM-free core: `bezier_ease` (cubic-bezier(0.25, 0.1, 0.25, 1.0) by
  Newton iteration on x then evaluation of y, the curve of Gecko's `ScrollAnimationBezierPhysics`),
  `interpolate` (clamped to the target) and `position_at` (the eased position, `None` at or after 300 ms).
  `dom/window/mod.rs` gets `pub(crate) mod smooth_scroll;`. The module carries `#![allow(dead_code)]` until
  the tick that drives it lands (SCR-1 T4).
- **Why:** `behavior: 'smooth'` and CSS `scroll-behavior` must animate a scroll and `scrollend` must fire
  when the animation ends; the pure core is what the unit tests can run without a window.
- **Upstream:** `dom/window/window.rs` `perform_a_scroll` (its "TODO: Implement this when we have smooth
  scrolling" steps).
- **Tested by:** the unit tests in the file (`cargo test --release -p servo-script --lib smooth_scroll`):
  the easing endpoints, monotonicity and front-loading, the interpolation clamp, and the position at the
  duration.
- **Drop when:** upstream implements smooth scrolling in `perform_a_scroll`.

### The smooth-scroll driver (ED20) — `dom/window/window.rs`, `dom/document/document.rs`, `dom/document/document_event_handler.rs`

- **What:** `Window::perform_a_scroll` resolves the behaviour (`Instant` never animates, `Smooth` always,
  `Auto` asks layout for the computed `scroll-behavior` of the element or the root element), checks the
  `dom_smooth_scrolling_enabled` preference and either starts a `SmoothScroll` on the `Document` or runs the
  extracted `perform_a_scroll_instant` (the old body: one `ReflowGoal::UpdateScrollNode` reflow, one frame,
  one `scroll` event when the offset changed). `Document` keeps `smooth_scrolls: Vec<SmoothScroll>` and a
  `smooth_scroll_tick_pending` flag; `start_smooth_scroll` replaces an animation of the same scroll id,
  `cancel_smooth_scroll` drops one, `has_active_smooth_scroll(target)` is read by the scroll steps, and
  `run_smooth_scrolls` is one animation frame of all of them: it walks the list by index, drops a
  disconnected target, removes a finished animation before its last instant scroll, and re-requests a tick
  while the list is non-empty. `AnimationFrameCallback::SmoothScrollTick` is the callback.
  `run_the_scroll_steps` skips the `scrollend` of a target with an active animation (the finishing tick
  appends it), and `handle_embedder_scroll_event` cancels the animation of the box the user scrolled.
  `run_the_scroll_steps` also queues `scrollend` for the viewport now: its Step 1.1 used to `continue`
  when the event target was not an `Element`, so a viewport scroll (whose target is the Document)
  never got one. That is the specification's viewport case, missing upstream.
- **Why:** `behavior: 'smooth'` and CSS `scroll-behavior` must animate a scroll, `scrollend` fires once
  when the animation ends, and an interruption (a second scroll or a user scroll) replaces the animation
  instead of fighting it.
- **Upstream:** `dom/window/window.rs` `perform_a_scroll` (Steps 1-7 with their "TODO: Implement this when
  we have smooth scrolling"), `dom/document/document.rs` `run_the_scroll_steps`.
- **Tested by:** the engine test `mercury_scrolling` (smooth rows) and `tests/pages/compat-scrolling.html`.
- **Drop when:** upstream implements smooth scrolling in `perform_a_scroll`.

## Changes: Permissions Policy and CSP navigation checks (lane PERM-1, 9 Dec 2026)

### 12. Permissions Policy for documents (EC18) — new `dom/permissionspolicy/`, `dom/document/document.rs`, `dom/servoparser/mod.rs`, `event_loop/script_thread.rs`, `dom/html/embedded_content/htmliframeelement.rs`, `Cargo.toml`

- **What:** the new module (`mod.rs`, `allowlist.rs`, `attribute.rs`, `header.rs`) implements
  <https://w3c.github.io/webappsec-permissions-policy/>: the `Permissions-Policy` header (parsed with
  `sfv` 0.16.1, added to `Cargo.toml`), the iframe `allow` and `allowfullscreen` attributes, allowlist
  matching against origins, and inheritance (§9.1–§9.7, §9.10). `Document::allowed_to_use_feature`
  delegates to it after its browsing-context and fully-active steps, instead of returning true for
  every feature (change 6's camera/microphone origin rule is subsumed: camera and microphone have the
  `'self'` default allowlist; the worker rule in `permissions.rs` stays). The policy rides in
  `PolicyContainer.permissions_policy` (`servo-net-traits/MERCURY.md`): `servoparser` fills it from the
  response header once the document origin is known, `script_thread`'s `pre_page_load` passes the
  container policy from `LoadData`, and `htmliframeelement` resolves the child's inherited policy from
  its `allow`/`allowfullscreen` attributes at its three `LoadData` sites. A document that navigates
  itself (reload, `location`, form submission, meta refresh, or a hyperlink/`window.open` that
  targets an existing frame) carries its inherited policy and its §9.7 inputs in the new `LoadData`,
  so it cannot shed a denial and the carried policy is re-resolved for the navigated document's
  origin (a redirect does the same against the final response origin). Enforcement is at the entry points that exist
  in this Servo version: fullscreen (`Document::get_allow_fullscreen`, so the header,
  `allow="fullscreen"` and `allowfullscreen` all decide), autoplay
  (`HTMLMediaElement::eligible_for_autoplay`) and clipboard read/write
  (`Clipboard::ReadText`/`WriteText`), plus the `PermissionName` features above through
  `allowed_to_use_feature`. The other table features (`publickey-credentials-*`, `payment`, `usb`, …)
  are parsed and inherited but have no engine entry point to check in this version (there is no
  WebAuthn `publicKey` option yet), so they are carried for when one is added.
- **Why:** in 0.8 `allow=` is not honoured and every feature is enabled; a cross-origin frame could use
  geolocation, fullscreen and WebAuthn in its embedder's name. R14c EC18.
- **Upstream:** `document.rs:3614` (the function body), `servoparser/mod.rs` (`process_response`),
  `script_thread.rs` (`pre_page_load`), `htmliframeelement.rs:404, 525, 585`, `navigation.rs`
  (`navigate`), `window/location.rs`, `html/links/relations.rs` (`follow_hyperlink`),
  `window/windowproxy.rs` (`open`) and `document.rs` (the self-navigation policy),
  `fullscreen/lib.rs` (`get_allow_fullscreen`), `embedded_content/htmlmediaelement.rs`
  (`eligible_for_autoplay`), `clipboard/clipboard.rs` (`ReadText`/`WriteText`). The new files are
  Mercury's.
- **Tested by:** the unit tests in `dom/permissionspolicy/` (header, attribute, allowlist matching,
  inheritance matrix, self-navigation re-resolution), run by `make engine-tests`
  (`cargo test -p servo-script --lib`); the engine tests in
  `third_party/servo/tests/mercury_permissions_policy.rs` (a denied frame keeps fullscreen denied
  across hyperlink, `window.open` and reload; `form-action` blocks a form submission), run by
  `make engine-tests`; the test page `tests/pages/permissions-policy.html` (a real window,
  `deferred-hands-on.md`).
- **Drop when:** Servo implements Permissions Policy.
- **Mercury:** PERM-1 (EC18), lane `lane/perm-1`.

### 13. CSP navigation checks (EC19) — `dom/security/csp.rs`, new `dom/security/mercury_csp_navigation.rs`, `dom/security/mod.rs`, `dom/html/form_controls/htmlformelement.rs`, `dom/servoparser/mod.rs`

- **What:** the pre-navigation check's `Request` gets the navigation's real `destination`
  (`load_data.destination`) instead of `Destination::None`, and a documented `redirect_count` of 0
  (nothing has been redirected when the request-phase check runs). A form submission is checked with
  `NavigationCheckType::FormSubmission`, so `form-action` applies: `LoadData.is_form_submission`
  (`servo-constellation-traits/MERCURY.md`) is set by `HTMLFormElement` and read by the new
  `mercury_csp_navigation.rs`. The response-phase check in `servoparser` now uses the response's final
  URL after redirects instead of the URL the navigation started from.
- **Why:** the three TODOs at `csp.rs:146, 152, 160` meant `form-action` was never enforced at navigation
  time and a redirect could slip a navigation past the response check. R14c EC19.
- **Upstream:** `csp.rs` (`should_navigation_request_be_blocked`), `navigation.rs` (`navigate`,
  the form-submission pre-navigation check), `htmlformelement.rs` (after `LoadData::new`),
  `servoparser/mod.rs` (`should_navigation_response_to_navigation_request_be_blocked`).
- **Tested by:** `mercury_csp_navigation.rs`'s unit test; the existing CSP tests unchanged.
- **Drop when:** upstream fills the same TODOs.
- **Mercury:** PERM-1 (EC19), lane `lane/perm-1`.

## Warnings
Cargo does not cap lints for path dependencies, so compiling this crate in
Mercury shows rustc warnings that crates.io builds hide. With Mercury's feature
set (no `gamepad`, `webgpu`, testing hooks) and toolchain, the crate as
published gives 16; each is silenced at its own site, so that a new warning —
from a Mercury change or a Servo upgrade — still shows:

| Site | Warning | Silenced with |
|---|---|---|
| `dom/document/document_event_handler.rs` `use crate::dom::types::{…}` | unused import `GlobalScope` | `#[allow(unused_imports)]` on that `use` |
| `dom/html/embedded_content/htmlvideoelement.rs` `use script_bindings::error::Fallible` | unused import (used with `webgpu`) | `#[allow(unused_imports)]` |
| `dom/document/document.rs` `queue_document_completion` | unused variable `cx` | `#[allow(unused_variables)]` on the function |
| `tasks/task_manager.rs` `gamepad_task_source` | never used (only `gamepad` uses it) | `#[cfg(feature = "gamepad")]` on the definition |
| `dom/animations/animationtimeline.rs`, `documenttimeline.rs` `advance_specific`; `dom/bindings/weakref.rs` `MutableWeakRef::set`; `dom/canvas/imagedata.rs` `get_snapshot`; `dom/document/document.rs` `advance_animation_timeline_for_testing`; `dom/html/embedded_content/htmlcanvaselement.rs` `get_or_init_webgpu_context`, `is_valid`; `dom/window/window.rs` `gc`, `advance_animation_clock`; `dom/worklet/worklet.rs` `perform_a_worklet_task`; `event_loop/script_thread.rs` `handle_tick_all_animations_for_testing` | never used | `#[allow(dead_code)]` on the item |
| `dom/mod.rs` `mod types`; `dom/bindings/mod.rs` `mod Bindings` | unfulfilled `#[expect(unused)]` / `#[expect(non_camel_case_types)]` | `allow` instead of `expect` |

Cargo also reports `backtrace` as an unused dependency of the crate (it is used
only with `webgl_backtrace` and the testing hooks); `[lints.cargo]
unused_dependencies = "allow"` at the end of `Cargo.toml` silences that one
lint, which concerns only this manifest's dependency list.

The other three vendored crates compile without warnings.

## Changes: accessibility selection (lane a11y-2, 9 Dec 2026)

### Selection state to layout and `SetTextSelection` (EE6-C) — `dom/document/accessibility_attributes.rs`, `dom/document/accessibility_actions.rs`, `dom/selection.rs`, `dom/window/window.rs`, `dom/html/form_controls/{htmlinputelement,htmltextareaelement}.rs`

- **What:** `accessibility_attributes::selection_state(document)` (the document selection's anchor and focus as UTF-32
  offsets in their text nodes, and the focused text control's range with its direction), passed in the
  `ReflowRequestAccessibility` that `window.rs` builds; `damage_for_selection_change(node)` from
  `VisibleSelectionFlagUpdate::set_character_data_selection` and both controls' `maybe_update_shared_selection`;
  `Selection::composed_focus_position` beside upstream's `composed_anchor_position`; and the `Action::SetTextSelection`
  arm of `accessibility_actions.rs`, which maps the request back to DOM offsets (layout translated the run positions,
  `text_runs::action_data_in_dom_offsets`) and sets the control's selection range or the document selection, focusing
  the control first.
- **Why:** an assistive technology reads and sets the selection of a page; a text input's selection is its own.
- **Upstream:** none in 0.8 (`SetTextSelection` was unimplemented).
- **Tested by:** the engine selection tests of `crates/talaria-servo/tests/a11y_text.rs` (they need a GL context).
- **Drop when:** upstream implements `SetTextSelection` and reports selection to layout.
### 24. Interim no-op arms for the text lane's new control and menu variants (TXT-2 T1) — `dom/document/document_embedder_controls.rs`

- **What:** the two matches over `EmbedderControlRequest` and `ContextMenuAction` gain arms for the variants T1 added:
  `DateTimePicker`/`ValidationMessage` (not shown, as before) and `CopyImage`/`Media` (ignored, as before). Each arm is empty,
  with a `// Mercury:` comment and `txt-2 T6/T7 fills this`. No `todo!()` and no `unimplemented!()`.
- **Why:** without them the crate does not compile against the new `servo-embedder-traits` variants. The arms keep today's
  behaviour; T6 and T7 replace them.
- **Tested by:** `cargo check -p servo-script`; the behaviour is unchanged, so no new test.
- **Drop when:** T6 and T7 replace the arms (then this entry goes too).
## Changes made by lane page-1 (page lifecycle, scaffold)

### Hooks to the page lane — `mercury_page/`, `event_loop/script_thread.rs`, `dom/`, `navigation.rs`

- **What:** `mod mercury_page` (crate-private, one file per concern), the `ScriptThreadMessage::Mercury` arm and the document
  commit hook in `script_thread.rs` (H4, right after `window.init_window_proxy`: the browsing-context id and the parent chain
  exist there, so the identity carries the real id and the top-level origin), the unload guard in `document.rs`, the
  open-hints capture in `windowproxy.rs`,
  `relations.rs` and `document_event_handler.rs`, the refused-scheme guard and cache bypass in `navigation.rs`. Every hook is a
  call into `mercury_page`: `document_committed` announces each committed document's identity
  (`PageMsg::DocumentIdentity`: pipeline and browsing-context id, origin, top-level origin, top-level flag) and, for a
  top-level document with headers, its main-document response (status, final URL, content type and the allow-listed
  headers only). The top-level origin is the top-level document's when this script thread has it, else the last entry of
  the internal ancestor origin objects list (a cross-thread ancestor), the way `document.rs` determines the network
  partition key. The unload check runs the existing `beforeunload` path and answers `PageScriptMsg::UnloadChecked`.
- **Why:** the page lane's script half: identity, main-document response, unload question, stop, reload, open hints.
- **Tested by:** `cargo check`; the lane's tests.
- **Drop when:** the scaffold is dropped and Servo has equivalents.

### Open hints, wake lock release — `mercury_page/{open,wakelock}.rs`, `dom/wakelock/{wakelock,wakelocksentinel}.rs`, `dom/document/document.rs`

- **What:** `mercury_page/open.rs` records the hints of the next opening (link modifier, middle click, `window.open`
  features) and takes them once. `dom/wakelock/wakelocksentinel.rs` adds `release()` and `onrelease`: the first release
  sends `ReleaseWakeLock` to the constellation and fires `release`; later calls only resolve. `dom/wakelock/wakelock.rs`
  remembers the unreleased sentinels of the document, and `mercury_page/wakelock.rs` releases them all from two
  `document.rs` hooks: when the document becomes hidden and when it unloads (lead decision 2026-11-26). The webidl change
  is in `third_party/servo-script-bindings/MERCURY.md`.
- **Why:** the page lane's open hints (EB35, EB37), and the wake-lock release on hide and unload (EB33): a page keeps the
  display awake only while it is visible and holds the lock.
- **Tested by:** `cargo test --release -p servo-script --lib mercury_page`, and the `wake_lock_release` engine test.
- **Drop when:** the scaffold is dropped and Servo has equivalents.

## Changes: frame gates (lane ENG-FG, 9 Dec 2026)

The Permissions Policy default allowlist `'self'` for geolocation and the clipboard: only the top-level
document and documents same origin with it may use them. The decision is in `mercury_page/frame.rs`
(new, Mercury-only, with unit tests); the upstream files carry hook lines only.

### 23. Geolocation is `'self'` in frames (EF16) — `dom/document/document.rs`

- **What:** `Document::allowed_to_use_feature` returns false for `PermissionName::Geolocation` in a
  document that is not same origin with its top-level document (and in any document when the top-level
  one is not in this process). `getCurrentPosition`, `watchPosition` and `navigator.permissions` for
  geolocation are refused without asking, and the permission prompt is only ever shown for a frame
  same origin with the top-level site, so its "<site> wants to know your location" is honest.
  `allow=` on an iframe is not honoured.
- **Upstream:** `document.rs` `allowed_to_use_feature` (about line 3614 in 0.8.0); one block after the
  camera and microphone one.
- **Drop when:** Servo implements Permissions Policy.

### 24. The clipboard is `'self'` in frames — `dom/clipboard/clipboard.rs`

- **What:** `Clipboard::ReadText` and `Clipboard::WriteText` reject with `NotAllowedError` in a
  document that is not same origin with its top-level document (same rule and same file), before the
  embedder is asked. This is the engine half of the frame gate that
  `crates/talaria-core/src/clipboard.rs` (`CLIPBOARD_READ_FRAME_GATE`) names; the user's own Cut, Copy
  and Paste (`dom/document/editing.rs`) are not affected, and neither is `execCommand`.
- **Upstream:** `clipboard.rs` `ReadText` and `WriteText` (about lines 137 and 173 in 0.8.0); one block
  in each.
- **Drop when:** Servo implements the clipboard permission checks and Permissions Policy.
## Changes made by lane net-2 (10 Dec 2026)

### The ancestor chain for SameSite (EC6b) — new `dom/document/mercury_ancestors.rs`, `dom/document/mod.rs`, `dom/globalscope/globalscope.rs`, `dom/window/window.rs`, `navigation.rs`, `event_loop/script_thread.rs`

- **What:** new file `dom/document/mercury_ancestors.rs` (`mod mercury_ancestors;` in `dom/document/mod.rs`) with
  `impl Document { pub(crate) fn cross_site_ancestor(&self) -> bool }`: true when any entry of the document's
  internal ancestor origin objects list is on another site than the document itself, false for a top-level document.
  `Window::request_client` and the non-window branch of `GlobalScope::request_client` fill
  `RequestClient::cross_site_ancestor` (the field is `servo-net-traits`'), and `InProgressLoad::request_builder`
  takes it as a parameter from `ScriptThread::cross_site_ancestor_of_load`, which compares the parent document's site
  with the URL being loaded (and ORs the parent's own flag).
- **Why:** SameSite cookies must not go to a document whose ancestor chain crosses a site (EC6b).
- **Tested by:** compile only (`cargo check -p servo-script`); the rule is tested in `servo-net/tests/cookie_policy.rs`.
- **Re-port at B1:** the `request_builder` call sites in `event_loop/script_thread.rs` and the `RequestClient` literals.
- **Drop when:** Servo implements the ancestor-chain SameSite rule.

## Changes: page styles on inline SVG (lane visual-fixes, 30 Dec 2026)

### Computed styles are copied onto the serialized SVG — `dom/svg/svgsvgelement.rs`, `dom/window/window.rs`

- **What:** an inline `<svg>` is rasterized from a serialized clone. `apply_computed_styles` writes the computed `fill`,
  `stroke`, `color`, font and related values onto that clone as presentation attributes. `serialize_and_cache_subtree`
  returns whether the result changed, and only then is the element laid out again.
- **Why:** the clone is a separate document that never sees the page's stylesheets, so icons coloured from CSS came out
  black, as on GitHub and DuckDuckGo in dark mode. Attributes are used because `style-src` does not apply to them.
- **Tested by:** `test_inline_svg_*` in `third_party/servo/tests/mercury_paint.rs` (`make engine-tests`).
- **Drop when:** Servo lays out inline SVG itself.

### A date or time picker's answer reaches the page — `dom/mercury_forms.rs`

- **What:** `sanitise_picker_value` cleans the answer without storing it in the input first.
- **Why:** the stored answer always equalled the input's value, so `input` and `change` never fired, and an invalid answer
  emptied the field.
- **Tested by:** `a_picker_answer_sets_the_value_and_fires_input_then_change` and
  `a_picker_answer_out_of_range_is_sanitised` in `third_party/servo/tests/mercury_forms.rs` (`make engine-tests`).
- **Drop when:** the date and time pickers are dropped.

### A click on a list opens it — `dom/html/form_controls/htmlselectelement.rs`

- **What:** a `<select>` hides its open list when it loses the focus (`blur`), not on every other focus event.
- **Why:** the list opens on `mousedown`, and the same press then focuses the element. The condition was the wrong way
  round, so that focus closed the list at once and the first click on any list showed nothing.
- **Tested by:** `a_click_on_a_list_opens_it_until_the_focus_leaves` in `third_party/servo/tests/mercury_forms.rs`
  (`make engine-tests`).
- **Drop when:** Servo compares with `blur`, as its text inputs do.

### `window.open` of an existing frame keeps its Permissions Policy — `dom/window/windowproxy.rs`

- **What:** the branch of `window.open` that navigates an existing browsing context (`_self`, or a named frame) now
  passes on the inherited policy, as a hyperlink does. Only the branch for new windows did.
- **Why:** a frame that was denied fullscreen, camera, microphone or geolocation could get it back by opening a page in itself.
- **Tested by:** `permissions_policy_denied_frame_keeps_policy_across_navigations` in
  `third_party/servo/tests/mercury_permissions_policy.rs` (`make engine-tests`).
- **Drop when:** the rest of the Permissions Policy change is dropped.

## Removing this directory

Remove the `[patch.crates-io]` entry and this directory once a Servo release
contains equivalents of every change listed here and in the other vendored
crates' `MERCURY.md`, or once Mercury no longer needs them.
