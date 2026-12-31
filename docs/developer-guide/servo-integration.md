---
title: Servo Integration
description: Understand how Mercury configures Servo rendering, WebViews, media, content blocking, and process isolation.
---

# Servo integration

`talaria-servo` is the boundary between Mercury's engine-neutral browser model and Servo's embedding API.

## Runtime construction

`ServoRuntime::new` installs the Rustls crypto provider, prepares explicit Servo options and preferences, connects the desktop event-loop waker, creates the Servo instance, and installs the browser-level delegate.

The runtime owns shared engine services. Individual tabs receive their own Servo WebView, frame-ready signal, load metrics, and delegate.

## WebView lifecycle

A new model tab causes the desktop layer to create a Servo WebView at `about:blank`. Navigation begins only when the controller dispatches a `Navigate` command. Closing a tab drops its adapter and closes the corresponding Servo WebView.

Only the active WebView is visible and unthrottled. Hidden tabs remain alive but receive Servo's throttled state.

## Shutdown

Every quit ends the run through one post-run sequence, `post_run::finish` (`apps/mercury-desktop/src/post_run.rs`), which runs at most once per process: the exit code; the final saves of other parts of the browser, which share one deadline (`FINAL_SAVES_BUDGET`, 3 s) and run under a 4 s watchdog; the engine's ordered shutdown under its own 5 s watchdog (the 0.5 s settle period included); then, under a 2 s watchdog, the window, the media-buffer directory and the temporary profile; and the log. A watchdog that fires removes the temporary profile and ends the process, with a 5 s backstop for its own clean-up, so the worst case is about 16 s, well under the 45 s loginwindow allows an application at log-out. Each final save has a one-line slot in `Steps` (session, history, settings, menus). `main` runs the sequence after the event loop returns. On macOS the system's terminate request runs through `macos_terminate.rs`, which adds `applicationShouldTerminate:` to winit's application delegate (through `macos_app_delegate.rs`, which other delegate methods use too): when the current Apple event is a quit whose `keyAEQuitReason` says the session is ending (log-out, restart, shut-down), and the callback is not nested inside one of Mercury's Slint callbacks (`callback_scope.rs`), the engine is not busy and the run loop is in its default mode, the sequence runs inside that callback and the answer is `NSTerminateNow` (even if the sequence panics; a run whose exit status is not 0 ends the process itself with that status). Every other terminate (a Quit menu item, the Dock's Quit) is answered `NSTerminateCancel` and quits the event loop, so `main` runs the sequence. A log-out that arrives while a menu is open, a modal panel is up, a Slint callback is running or the engine is busy is answered `NSTerminateCancel` as well (macOS then reports that Mercury cancelled the log-out) and Mercury quits through its own path. "Later" cannot be used: AppKit then waits in a modal run loop for a reply and the event loop never ends. Because the sequence may run inside AppKit's callback, no step may run Slint's or winit's event loop, wait for `invoke_from_event_loop`, or borrow Slint state.

Within the sequence, `shut_down_engine` (in `apps/mercury-desktop/src/engine.rs`) takes the engine's state, hides the window, releases the window's web-view texture, closes the WebViews, lets Servo run for a settle period, drops the runtime, then the rendering context, then the WGPU device. The quit shortcut and `--screenshot` call `slint::quit_event_loop()`. Closing the window does the same: the close-requested handler (`quit.rs`) quits and keeps the window shown, because Slint suspends a window it has hidden while the loop exits, which would tear rendering down before the engine has shut down. `main` uses `show()` and `slint::run_event_loop()` rather than `run()`, which hides the window as soon as the loop ends (on Wayland, hiding destroys the window). `SIGTERM`, `SIGINT` and `SIGHUP` start the same quit (`signals.rs`): the handler records the signal and writes to a pipe, a thread asks the event loop to quit, and after the shutdown `main` re-raises the signal with its default action, so the parent sees the process end by that signal (a shell reports 128 + its number). A second signal during the shutdown ends the process at once. Content processes ignore `SIGINT`, `SIGHUP` and `SIGTERM`, which a terminal (or a group-wide kill) sends to the whole process group: killed by them, they would die while the browser shuts Servo down in order, which then waits for them until the watchdog fires; they end when the browser closes their IPC, or within a second of the browser's death.

The order also holds when the engine is dropped without `shut_down_engine` (an early return during start-up, or unwinding): `EngineState`'s `Drop` releases the same parts in the same order through `release_in_order`, without the settle period or the watchdog. In `talaria-servo`, each holder of a handle to Servo also holds a share of the after-engine clean-up (which strips session cookies from the saved jar) in a `HandleThenCleanup`, which drops the handle first; so the clean-up runs after the last handle to Servo has gone, also when a WebView outlives the runtime.

The rendering notifier's `RenderingTeardown` must not call into the window. Slint runs it from `WinitWindowAdapter::suspend`, which holds the adapter's window cell mutably borrowed; a property change asks for a redraw, which borrows that cell again and panics unless a redraw is already pending (`i-slint-backend-winit-1.17.1/winitwindowadapter.rs:628-632, 1282-1288`). The texture imported from the old device is released by the next `RenderingSetup` or by the shutdown.

The settle period works around a race in Servo 0.8. A page's WebGL contexts are destroyed only when its content process, closing the page, sends `RemoveContext`. If the constellation exits first, the WebGL thread's message loop (`servo-webgl-0.8.0/webgl_thread.rs:319-327`) ends because its `recv()` fails, not because of `WebGLMsg::Exit`, and the thread drops contexts that are still alive, which surfman turns into a panic. Servo's shutdown does send `Exit` afterwards, but the send fails because the thread's receiver is already gone ("Could not exit WebGLThread"). By which route the receive fails (ipc-channel's router forwarding an error, or dropping the route) was not confirmed. Mercury spins Servo for `WEBGL_SETTLE_PERIOD` (500 ms) between closing the WebViews and dropping the runtime, inside one panic guard with the drop. A watchdog ends the process after 5 seconds if Servo has not shut down: it flushes the log, removes a temporary profile and calls `_exit`. The real fix is for the WebGL thread to destroy leftover contexts when its channel closes, which needs a Servo patch.

## Frame delivery

Servo calls `notify_new_frame_ready` on the WebView delegate. Mercury records the first-frame milestone and marks the tab's frame-ready signal. Servo's runtime waker schedules the native redraw, and the desktop then calls `paint()` once for that frame without issuing a duplicate wake.

Servo owns a dedicated offscreen Surfman context. Mercury turns each completed frame into a texture on the WGPU device Slint already owns (through Metal on macOS, through Vulkan external memory on Linux), and Slint composes that texture as a normal image. Servo never draws into Slint's window framebuffer and cannot leak OpenGL state into the interface's renderer. This separation matters during window moves and resizes, when both renderers are active in quick succession.

The Linux bridge requires Slint's Vulkan WGPU backend. Its transfer stays on the GPU and waits for the OpenGL copy to finish before Slint samples the texture, so no partly updated frame is shown.

### Frame bridges

The bridges live in `apps/mercury-desktop/src/rendering/`. All of them give Slint an `Rgba8Unorm` WGPU texture or a pixel buffer through the same two calls, `BrowserRenderingContext::new(size, device, queue)` and `current_frame_as_image(device)`.

| File | Platform | Role |
|---|---|---|
| `surfman.rs` | Linux, macOS | The Surfman OpenGL context, its swap chain, and Servo's `RenderingContext` trait. |
| `vulkan.rs` | Linux | Vulkan external memory, filled by an OpenGL blit. |
| `metal.rs` | macOS | IOSurface → Metal → one WGPU pass, with an OpenGL read-back fallback. |
| `software.rs` | other platforms | Servo's `SoftwareRenderingContext` with a CPU read-back. |

On macOS, Surfman renders Servo's frames with hardware OpenGL into an IOSurface. After Servo paints, Mercury waits for OpenGL to finish (`glFinish`), unbinds the surface, wraps its IOSurface as a `BGRA8Unorm` Metal texture on Slint's own Metal device, and runs one small render pass that flips the image vertically and writes the `Rgba8Unorm` texture Slint draws. No pixel crosses the CPU. The pipeline for that pass is created once per rendering context.

If Slint's WGPU device is not a Metal device, or an import fails, Mercury logs the reason once at `warn` level and from then on reads each frame back with `glReadPixels` from the same OpenGL context. Web views are not recreated. Setting `MERCURY_FORCE_FRAME_READBACK=1` selects the read-back path from the start. The active path and the OpenGL version and renderer are logged once at `info` level when the context is created. With `RUST_LOG=mercury_browser=debug`, the time spent importing each frame is summarised (count, median, 95th percentile) every few hundred frames and when the context is dropped.

If resizing Servo's surface fails, the bridge logs it once and keeps the previous size, which still matches the surface Servo draws into; Slint stretches that frame to the new viewport. The resize is not retried by itself: the desktop resizes the web view only when the viewport size or the active tab changes, so the next attempt happens with the next window resize or tab switch.

The Linux and macOS bridges follow the structure of Slint's Servo example (`examples/servo/src/webview/rendering_context/` in https://github.com/slint-ui/slint, tag `v1.17.1`, MIT). `metal.rs` is adapted from that example's `metal.rs`; see `THIRD-PARTY-NOTICES.md` and `LICENSES/MIT-slint-examples.txt`.

This callback is the important distinction between a page that loaded and one that became visible. URL or title events alone do not prove that rendering succeeded.

## Input translation

The adapter translates Talaria input into Servo types:

- Logical coordinates become Servo page coordinates.
- Mouse buttons and wheel deltas become Servo input events.
- Keyboard events preserve logical key, physical code, location, modifiers, repeats, and composition state.
- Winit IME pre-edit and commit events become Servo composition sequences (see [Text input and IME](#text-input-and-ime)).

Keep platform-specific event decoding in the desktop crate and engine-specific mapping in `talaria-servo`.

## Text input and IME

Chinese, Japanese and Korean input, dead keys, the emoji picker, dictation and the accent menu (EB11) cross four layers:

- **The state machine** is `apps/mercury-desktop/src/ime.rs`, portable and testable without a window. It turns winit's `Ime::{Enabled, Preedit, Commit, Disabled}` (and the extra events of the macOS layer below) into `ImeInput::{SetMarkedText, Commit, InsertText, Dismissed}` and sends each to the tab that started the composition. winit's macOS backend sends an empty `Preedit` right before every `Commit` and also alone when the user cancels; the machine holds it until the end of the event-loop turn: a `Commit` after it is a commit, nothing after it is a cancel (`Commit("")`). Focus lost, a sheet, `Disabled` or a tab switch end the composition with `Dismissed`.
- **`ime::composition_active() -> bool`** (and `ime::composition_tab() -> Option<TabId>`) is the signal for code that must not capture keys while an input method composes, such as the key switcher's `option_keys.rs` (SPEC section 5.1). The flag follows every transition: true from the first marked text until the composition ends, false after every ending. Tests that touch the global machine hold `ime::test_guard()`.
- **Password fields.** While the page has the keyboard and the active tab's focused field is a password field (`TextInputState::is_password`, sent by the engine without any text), `apps/mercury-desktop/src/secure_input.rs` turns the input method off for the window (`set_ime_allowed(false)`) and holds macOS secure event input (`EnableSecureEventInput`, balanced with `DisableSecureEventInput`), as Safari and Chromium do. Both are restored when the field loses the focus, another field gets it, the tab changes, the page crashes (the state is cleared) or the page loses the keyboard (secure input is session-wide, so it is held only while the page has the keyboard). The policy (`secure_input::Policy`) is pure and tested without a window.
- **Two documents, one state.** Every state carries its document's pipeline id (`TextInputState::document`), and "nothing editable is focused" is `TextMsg::InputCleared(document)` / `BrowserEvent::TextInputCleared { document }`: a page and an iframe each send their own messages, which can arrive in either order when the focus moves between them, and the browser clears its state only if it is the named document's.
- **The macOS text input layer** is `apps/mercury-desktop/src/macos_text_input.rs`. winit 0.30 drops the emoji picker's and dictation's text (it commits only when marked text exists), ignores the replacement range of the accent menu, and answers `selectedRange` with "not found". The layer patches the methods of winit's `WinitView` class (`keyDown:`, `insertText:replacementRange:`, `setMarkedText:selectedRange:replacementRange:`, `selectedRange`, `attributedSubstringForProposedRange:actualRange:`) once at start-up; each patched method calls the original except where winit would drop the text anyway. If the class or a selector is missing, or an encoding differs, nothing is patched and one warning is logged. **`MERCURY_NATIVE_TEXT_INPUT=0`** (also `false`, `off`, `no`) turns the layer off: typing then goes through winit alone, which is the first thing to try when a keyboard misbehaves. Its tests run against a fake class without any window.
- **The engine** receives `ImeEvent::{SetMarkedText, Commit, InsertText}` (UTF-16 ranges, clauses, a replacement range tied to a `sequence`), keeps the marked range in text controls and in `contenteditable`, fires the composition events in Chromium's order, and sends `TextMsg::InputState` (the focused editable's text window, selection, marked range and caret rectangle; **no text for a password field**) over the text lane of the Mercury message scaffold. `talaria-servo/src/text_messages.rs` turns it into `BrowserEvent::TextInputState`; `controls/mod.rs` places the candidate window at the caret rectangle and `ime::snapshot()` answers the macOS layer's text questions. A replacement range is honoured only when it names the last `sequence` sent and the text is unchanged.

## Typed highlights in layout

Layout paints one range per text run for the selection and, beside it, a set of typed highlights (EB7): `servo_layout_api::HighlightKind` is `Composition`, `CompositionSelected`, `FindMatch`, `ActiveFindMatch`, `TextFragment`, `Spelling`, `Grammar` or `Custom(u32)`. Script owns them: each `Document` has a `HighlightSet` of live `Range`s (`Document::highlights()` with `set(kind, ranges)`, `clear(kind)`, `clear_all()` in `servo-script/dom/highlights.rs`); once per reflow, right after the selection update, the set is resolved per text node and pushed to the text run, and layout repaints without a relayout. Backgrounds (find, active find, text fragment) paint under the glyphs and under the selection; composition (1 CSS px underline, 2 px for the selected clause), spelling and grammar paint over them. The UA colours are named constants in `servo-layout/highlights.rs`. Composition is the first producer; find in page, text fragments and spell check are the next, and each needs only a `set` call. The selection and the caret keep their own single-range path.

## Content blocking

The filter lists are data files (`crates/talaria-servo/resources/adblock/`, installed beside the executable as `filter-lists/` with `manifest.json`), never compiled into the binary. `crates/mercury-filter-lists` builds a serialized `adblock` engine from them on a background thread (or reads it compiled from the profile's `filter-lists/` cache), updates the lists from their publishers at most once a day (retrying after 1, 2, 4, 8 and 16 hours while a check cannot reach a publisher; see `schedule.rs`), and hands each engine to `ServoRuntime::filter_engine_slot()`; the content blocker takes it at its next decision and blocks nothing until the first one arrives. For each subresource request, the WebView delegate maps Servo's content destination to an ad-block resource type and checks the request before it loads.

Matched subresources are cancelled. Main-frame navigations are always allowed, until Mercury has a page that can explain why a document was blocked. The **Block ads and trackers** setting flips a shared switch (`set_content_blocking`) that the delegate reads for every request, so a change applies to the next request without a restart.

## Media

On macOS and Linux, `talaria-servo` turns on Servo's `media-gstreamer` feature, which uses `servo-media-gstreamer` 0.8.0 unchanged. On macOS the GStreamer libraries come from the official framework packages: `scripts/macos/gstreamer.sh` unpacks them for the build, and `scripts/macos/collect-gstreamer.sh` copies what the executable needs into `target/<profile>/lib` or the app bundle's `Contents/MacOS/lib`. On Linux, GStreamer is a system dependency. Other platforms keep Servo's no-op media backend.

At the top of `main`, `media_isolation.rs` points GStreamer's registry and plugin paths at the application's own files, and `media_buffers.rs` gives GStreamer a private, locked directory for its download buffers that is removed at quit. [Development setup](setup.md#macos-media-set-up-gstreamer) has the details. WebRTC and `getUserMedia` are off.

## Engine preferences

Servo's preferences (`third_party/servo-config/prefs.rs`) reproduce Servo 0.8 by default. The values Mercury ships are chosen in one place, `crates/talaria-servo/src/engine_prefs.rs`, and applied for every launch by `mercury_preferences` in `runtime.rs`: nothing in it depends on the experimental-features switch, so `--disable-experimental-web-features` keeps them. `EXPERIMENTAL_PREFS` in `runtime.rs` (copied from servoshell) is the separate list that switch controls; `EXCLUDED_EXPERIMENTAL_PREFS` holds the entries of that list that Mercury never enables (clipboard, WebGPU, container queries).

- **One batch of new preferences.** The preferences the first two waves of engine work need (media source, encrypted media, picture-in-picture, WebCodecs, display capture, autoplay policy, the WebRTC address policy, Global Privacy Control, the SameSite default, Web Locks, ...) were added to Servo's struct in one block, headed `// Mercury (K0)`, so that no lane edits that hot file again. A new preference has no reader in Servo until the lane that owns it adds one in its own file. Every name must exist: `Preferences::set_value` panics on an unknown name, and the tests in `engine_prefs.rs` check each one.
- **Product values set now:** `privacy_gpc_enabled` on, `media_autoplay_policy` `"block-audible"`, `:nth-child(of)` on, composition events, adopted style sheets and `window.visualViewport` on (web compatibility: sites and frameworks feature-detect them). Everything else is **pinned off** in `PINNED_OFF` by a test: the media feature switches, `dom_cookiestore_enabled` (it would read and write the cookie jar past the third-party rule and Global Privacy Control), service workers and Web Animations (stubs in 0.8), the accessibility tree and container queries (`@supports` would report what the engine drops).
- **A lane turns a feature on in `engine_prefs.rs` only:** set the preference in `apply` and delete its line from `PINNED_OFF` (the test that pins the list then stops asserting it). No Servo crate changes.
- **Stylo preferences by name.** Servo forwards only seven Stylo preferences, each by hand. `Preferences::stylo_prefs` is a comma-separated `name=true|false` list that `servo::prefs::set` applies to Stylo through `stylo_static_prefs::set_bool` (`servo-config/mercury_stylo.rs`, `stylo_static_prefs/mercury_bridge.rs`). Mercury's list is `STYLO_PREFS` in `engine_prefs.rs`: add a line there to turn a Stylo feature on. A name Stylo does not know is ignored by the engine, so a test asserts there is none (`servo::prefs::apply_stylo_prefs` returns the unknown names). A name that is removed later keeps its last value in a running process; the list sets, it does not reset. Only `layout.css.nth-child-of.enabled` is on; a lane turns on each other Stylo preference when it implements the layout the feature needs.

Check a change with `tests/pages/compat-features.html`, which prints a `PASS` or `FAIL` line for each of these web-compatibility switches.

## Messages from the engine to a lane

Every lane that needs something from the engine (accessibility, media, the network, page features, text input) would otherwise add a variant to Servo's shared message enums and edit `servo.rs`, which rebuilds Servo and conflicts with every other lane. The patched Servo crates carry one variant per channel instead, and one file per lane behind it:

| Channel | Variant | Lane files |
| --- | --- | --- |
| engine to embedder | `EmbedderMsg::Mercury(Option<WebViewId>, MercuryEmbedderMsg)` | `third_party/servo-embedder-traits/mercury/{core,a11y,media,net,page,text}.rs` |
| constellation to embedder | `ConstellationToEmbedderMsg::Mercury(..)` (same payload) | the same files |
| script to constellation | `ScriptToConstellationMessage::Mercury(MercuryScriptToConstellation)` | `third_party/servo-constellation-traits/mercury/{core,a11y,media,page,text}.rs` (`<Lane>ScriptMsg`) |
| embedder to constellation | `EmbedderToConstellationMessage::Mercury(MercuryEmbedderToConstellation)` | the same files (`<Lane>EmbedderMsg`) |

In the embedder, `WebViewDelegate::notify_mercury_message` (for a message whose web view still exists) and `ServoDelegate::notify_mercury_message` (otherwise) are defaulted no-ops; `runtime.rs` forwards both to `mercury_messages::handle`, which has one arm per lane. In the constellation, `servo-constellation/mercury/mod.rs` routes each message to one function per lane file. `Servo::send_mercury_message` sends an embedder-to-constellation message.

**To add a message, a lane edits only its own files:** the variants in its lane file in `servo-embedder-traits` or `servo-constellation-traits` (the enums start empty, `Serialize` and `Deserialize` because `EmbedderMsg` and `ScriptToConstellationMessage` cross processes); its handler in `servo-constellation/mercury/<lane>.rs` (an `impl Constellation` function that can use the constellation's private state) and, for the embedder, its arm in `crates/talaria-servo/src/mercury_messages.rs` (replace the call in the lane's arm; the arms are separated by comment lines so two lanes never touch adjacent lines). The `Debug` output of every type in these directories is the variant path only: **a page's data must never reach a log through a derive**, so a lane keeps that rule for its own types. `size_of::<EmbedderMsg>()` is 248 bytes with the scaffold, as in 0.8.0, and a test allows one pointer of growth.

`CoreMsg::Probe(u64)` and its constellation twins exist only so that the types can be built in tests; the engine never sends them.

## Process isolation

Servo runs each page in a separate content process (`multiprocess: true`). The executable recognises Servo's content-process arguments in `main`, before it starts the interface, graphics, media or any other thread, and hands over to Servo's content-process entry point (`talaria-servo/src/content_process.rs`). A content process starts one thread of its own first: a watchdog that ends it within a second of the browser process's death. Content processes ignore `SIGINT`, `SIGHUP` and `SIGTERM` sent to the whole process group, so they stay alive while the browser shuts Servo down in order.

The operating-system sandbox is a separate option, which Mercury sets for each run:

```rust
multiprocess: true,
sandbox: crate::content_sandbox::sandbox_enabled(sandbox),
```

On macOS it is on by default, so every content process runs under a Seatbelt profile; `--no-sandbox` turns it off for one run. See [Content sandbox](sandbox.md). Linux has no content sandbox yet, so a content process there runs with the user's full permissions. Any change to the sandbox must be tested for navigation, visible pixels, audio and video, input and a clean quit together, since each of them crosses the process boundary.

The vendored `gaol` crate (Servo's sandboxing library) carries a patch to its Linux sandbox profile, which matters only once the sandbox is on there; see [Vendored patches](vendored-patches.md).
