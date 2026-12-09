// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Mercury Browser's capture library: everything about a screenshot, a full-page picture, a QR
//! code or a recognised text that can be decided without a window, the engine or AppKit (W2-9).
//!
//! - [`frame`]: [`RgbaFrame`], the checked RGBA8 picture all the rest works on.
//!
//! The desktop halves live in `apps/mercury-desktop/src/capture/`; this crate forbids `unsafe`
//! and depends on nothing platform-specific.

#![forbid(unsafe_code)]

pub mod frame;

pub use frame::{FrameError, MAX_DIMENSION, RgbaFrame};
