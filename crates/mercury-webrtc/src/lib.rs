// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Mercury's WebRTC backends (lane MED-2, R14 EA7), Servo-free and, for now, GStreamer-free.
//!
//! The DOM is written against [`peer::PeerBackend`], a trait that lives in the vendored
//! `servo-media-webrtc` crate (`peer.rs`) and names neither libwebrtc nor GStreamer. This crate
//! holds the implementations:
//!
//! | module | backend | platform |
//! |---|---|---|
//! | [`fake`] | an in-memory, deterministic peer | tests, every platform |
//! | `libwebrtc` (planned) | LiveKit `libwebrtc` | Apple Silicon only: the prebuilt is arm64 |
//! | `gstreamer` (planned) | GStreamer `webrtcbin` | Intel Mac and the other GStreamer targets |
//!
//! The owner's Mac is Intel and the libwebrtc prebuilt is Apple Silicon only (OD-RTC-X86), so the
//! real backends cannot run here; [`fake`] is what this branch delivers. See
//! `.superpowers/sdd/plans/med-2-plan.md`.

pub mod fake;

/// The backend-neutral trait and its types, from `servo-media-webrtc`'s `peer.rs`.
pub use servo_media_webrtc::peer;

/// The data channel types the peer trait uses, from `servo-media-webrtc`.
pub use servo_media_webrtc::datachannel;
