# Patched servo-script-bindings 0.9.0

This directory vendors `servo-script-bindings` 0.9.0, Servo's WebIDL files and
binding generator, under its original licences: `license = "MPL-2.0 AND
BSD-3-Clause"` — the crate's own code and the WebIDL parser are MPL-2.0 (file
headers); the bundled PLY (`third_party/ply`) is BSD-3-Clause (licence text in
`third_party/ply/ply/lex.py` and `yacc.py`). It is the crate exactly as
published on crates.io (checksum
`09ad82fec7474c9eb617084276fa3e85ea10bbe33cd50e76b7c57f11b37eb423`), built from
https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/script_bindings`. `third_party/patches/servo-script-bindings.patch` is the difference from the
published crate, and `make servo-patches-check` fails if the two disagree.

It is part of the media-capture patch described in
`third_party/servo-script/MERCURY.md`. Every change is marked `Mercury:`.

## Changes

1. **`webidls/MediaStreamTrack.webidl`:** `readonly attribute
   MediaStreamTrackState readyState`, `undefined stop()` and the
   `MediaStreamTrackState` enum (implemented in `servo-script`).
2. **`webidls/MediaDevices.webidl`:** `navigator.mediaDevices` is
   `[SecureContext]`, as the interface already was (as published, the
   attribute carried only the preference).
3. **`webidls/RTC*.webidl` (nine files):** WebRTC's interfaces are gated by
   `dom_webrtc_transceiver_enabled` instead of `dom_webrtc_enabled`, so that
   `dom_webrtc_enabled` exposes camera and microphone capture only. Mercury
   keeps `dom_webrtc_transceiver_enabled` off: Servo 0.8's WebRTC hands every
   local IP address to the page, lacks `addTrack`, TURN and the GStreamer SRTP
   and SCTP plugins (R8 §4). The preference already gated
   `RTCRtpTransceiver` and `RTCRtpSender`; no new preference was added because
   an unknown preference name panics and adding one means patching
   `servo-config`.

Drop when: Servo implements `stop()`/`readyState` and Mercury enables WebRTC
or Servo gives capture its own preference.

### net-1 (21 Nov 2026)

- **`webidls/Navigator.webidl`, `webidls/WorkerNavigator.webidl`:** the `NavigatorGPC` mixin (`readonly attribute boolean
  globalPrivacyControl`, no `Pref`), included by both interfaces (EC25).
- **`webidls/WebLock.webidl` (new):** `LockManager`, `Lock`, `LockOptions`, `LockInfo`, `LockManagerSnapshot` and the callback, all
  behind `Pref="dom_web_locks_enabled"` (ED4, servo/servo#47981; the draft has no `Pref`).
- **`webidls/IDBIndex.webidl`:** `get`, `getKey`, `getAll`, `getAllKeys` and `count` uncommented (`[NewObject, Throws]`).
  **`webidls/IDBRequest.webidl`:** `source` is `(IDBObjectStore or IDBIndex or IDBCursor)?` (ED3).
- **`codegen/Bindings.conf`:** the `IDBIndex` `cx` list gains the five methods, `LockManager` gets a `realm` list (`Request`, `Request_`, `Query`) and the two navigators' `cx` lists gain `Locks`.
- Tested by compiling `servo-script`; drop with the corresponding `servo-script` changes (12 to 15).

### K0 (19 Nov 2026)

4. **servo/servo#49649** (`10c279fae`, "Rename `DomSlice` `r()` to `as_ref_slice()`"): `root.rs` (the `DomSlice` trait and its
   impl for `[Dom<T>]`) and `codegen/codegen.py` (`process_arg`: a variadic or sequence interface argument is passed as
   `.as_ref_slice()` in the generated glue; vendored Python edited by one line, as upstream did). The call sites are listed in
   `third_party/servo-script/MERCURY.md`, change 8. Drop at the Servo bump that contains it (B1).
5. **SpiderMonkey 153.7.0:** the `js` dependency (package `mozjs`) is `=0.27.0` instead of `=0.26.13` in `Cargo.toml`
   (servo/servo#49907); see `third_party/servo-script-webcrypto/MERCURY.md`. Drop at B1.

### MED-1: Media Source Extensions (20 Nov 2026)

6. **WebIDL for Media Source Extensions**, carried from servo/servo#47269 by decomoraes (MPL-2.0; that pull request was closed unmerged on 16 Aug 2026 after its author said it was written with an LLM, so Servo never reviewed it: the IDL was compared with the W3C WebIDL), behind
   `dom_media_source_enabled` (default off): new `webidls/MediaSource.webidl` (the constructor may throw: a
   backend that cannot play MSE refuses it), `webidls/SourceBuffer.webidl` (without `textTracks`: this Servo's
   `TextTrackList` is bound to a media element), `webidls/SourceBufferList.webidl`; `webidls/URL.webidl` gains
   `createObjectURL(MediaSource)`; `webidls/HTMLMediaElement.webidl` puts `MediaSource` in the `MediaProvider`
   union (`MediaStreamOrMediaSourceOrBlob`, `srcObject = mediaSource`). `codegen/Bindings.conf`: `cx` method lists for
   `MediaSource` (`AddSourceBuffer`, `EndOfStream`, `RemoveSourceBuffer`) and `SourceBuffer` (`GetBuffered`), and
   `weakReferenceable` for `MediaSource` (the backend's event callback holds a weak reference). The Rust side is
   `third_party/servo-script/dom/mse/`; see `third_party/servo-script/MERCURY.md`. Drop when a Servo release has
   its own MSE (servo/servo#44403).

### print-1 (26 Nov 2026)

7. **`Window.print()`**: `webidls/Window.webidl` un-comments the `print()` operation (`//void print();` becomes
   `undefined print(); // Mercury: print-1 (was commented out).`), so the bindings generate the `WindowMethods::Print`
   member that `third_party/servo-script/dom/window/print.rs` implements (it sends the browser a request and does not
   print). Drop when Servo implements `print()` itself, and then keep only what Mercury needs.

7. **`getVideoPlaybackQuality()`** (MED-1b, Mercury's own): new `webidls/VideoPlaybackQuality.webidl`, a
   partial interface in `webidls/HTMLVideoElement.webidl`, `codegen/Bindings.conf` (`cx` for
   `GetVideoPlaybackQuality` in the `HTMLVideoElement` entry), all behind `dom_media_source_enabled`.
   Drop when a Servo release has it.

## Changes made by lane ext-engine-a (9-10 Dec 2026)

7. **The content-script world (EE21).** New `webidls/ContentScriptGlobalScope.webidl`
   (`[Global=ContentScript, Exposed=ContentScript]`), implemented in `servo-script`'s
   `dom/contentscriptglobalscope.rs`; `webidls/EventTarget.webidl` gets `ContentScript` in its
   `Exposed` list (`AbortSignal` is `Exposed=*`, and WebIDL requires the parent wherever the child
   is); `codegen/Bindings.conf` gives the interface `HasOrigin`. New `mercury/` directory:
   `mercury/world.rs` holds the thread-local request that makes `create_global_object`
   (`interface.rs`, one hook line) create the content-script global in a compartment of its own
   instead of the page's (spec D-E6: a Rust hook, not `useSystemCompartment`, which would also
   replace the runtime's trusted principals). `lib.rs` declares `pub mod mercury;`.
   Drop when Servo has content-script worlds.

### a11y-2: `ariaNotify()` WebIDL (EE8, 9 Dec 2026)

7. **new `webidls/ARIANotify.webidl`:** the W3C ARIA draft's `ARIANotifyMixin`
   (`undefined ariaNotify(DOMString announcement, optional AriaNotifyOptions options = {})`),
   `AriaNotifyOptions { AriaNotifyPriority priority = "normal" }`, the enum
   `AriaNotifyPriority { "normal", "high" }`, and `Element includes ARIANotifyMixin; Document includes
   ARIANotifyMixin;`. No `Bindings.conf` entry: the method takes no `JSContext` and no realm. The
   generated `AriaNotify` trait methods are implemented in `servo-script`'s `element.rs` and
   `document.rs` (see `third_party/servo-script/MERCURY.md`). Drop when a Servo release carries the
   same IDL.

### txt-2 (9 Dec 2026)

7. **`Clipboard.read()` and `Clipboard.write()`** (ED16): `webidls/Clipboard.webidl` uncomments `read()` and `write()`
   (the `dom_async_clipboard_enabled` pref stays). The Rust side is `third_party/servo-script/dom/clipboard/`
   (`clipboard.rs`, `clipboarditem.rs`); see `third_party/servo-script/MERCURY.md`, change 26. Drop when a Servo
   release implements the item-based async clipboard methods.

8. **`HTMLInputElement.showPicker()`** (ED15): `webidls/HTMLInputElement.webidl` adds
   `[Throws] undefined showPicker();` and `codegen/Bindings.conf` puts `'ShowPicker'` in the `HTMLInputElement`
   `cx` list. It is the hand-ported backport of servo/servo#50032 (see `THIRD-PARTY-NOTICES.md`); the Rust side
   is `third_party/servo-script/dom/html/form_controls/htmlinputelement.rs`, described in
   `third_party/servo-script/MERCURY.md`, change 28. Drop when a Servo release has showPicker().

### Page lane: wake lock release (H22)

7. **`webidls/WakeLock.webidl`:** `WakeLockSentinel` enables `Promise<undefined> release()` and `attribute EventHandler
   onrelease`, which the scaffold kept commented out. `codegen/Bindings.conf` gives `WakeLockSentinel` a `realm` entry
   for `Release`, so the method gets a `CurrentRealm` as `WakeLock.Request` does. The Rust side is `third_party/servo-script/dom/wakelock/wakelocksentinel.rs`;
   see `third_party/servo-script/MERCURY.md`. Drop when the upstream WebIDL enables them.
