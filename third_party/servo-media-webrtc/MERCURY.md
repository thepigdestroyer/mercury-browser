# Patched servo-media-webrtc 0.8.0

This directory vendors `servo-media-webrtc` 0.8.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`8ea6364262fade2feba53d33baced386299ad3aca0745af4cbb3a47e3613981f`), built from https://github.com/servo/servo at commit
`4e136d8ef31b7c4748fbfac606ca463f3efd7537`, path `components/media/webrtc`,
plus Mercury's changes in `third_party/patches/servo-media-webrtc.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-media-webrtc` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

1. **`peer.rs` (new file) and `lib.rs` (one `pub mod peer;` line)** (lane MED-2, 2026-12-09).
   `peer.rs` is the backend-neutral peer connection interface: `PeerBackend`, `PeerObserver` and
   their plain-data types (configuration with ICE servers and transport policy, transceivers and
   send encodings, senders, data channels, stats). Upstream's `WebRtcControllerBackend` is the
   2013 stream model (one STUN server, `add_stream`, no transceivers, encodings or stats), which
   cannot express unified plan; the DOM is written against the new trait and gets a
   `Box<dyn PeerBackend>` from `servo_media::Backend::create_peer` (that servo-media change is a
   separate patch). Implementations live in `crates/mercury-webrtc` (libwebrtc on Apple Silicon,
   GStreamer `webrtcbin` elsewhere, a fake in tests), so no backend type appears here. Tested by
   `crates/mercury-webrtc`'s tests against the fake. It can be dropped when upstream's WebRTC
   component has a backend-neutral peer interface of its own; the old trait stays untouched until
   then.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-media-webrtc.patch` and this directory
once Mercury no longer needs to change the crate.
