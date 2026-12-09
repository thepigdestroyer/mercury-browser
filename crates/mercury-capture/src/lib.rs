// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Mercury Browser's capture library: everything about a screenshot, a full-page picture, a QR
//! code or a recognised text that can be decided without a window, the engine or AppKit (W2-9).
//!
//! - [`frame`]: [`RgbaFrame`], the checked RGBA8 picture all the rest works on.
//! - [`stitch`]: joins viewport pictures taken while scrolling into one full-page picture, and
//!   plans where to scroll.
//! - [`qr`]: the QR code of the page address as a matrix.
//! - [`recognize`]: text in a picture behind the [`TextRecognizer`] trait (Vision in the app).
//! - [`export`]: PNG and PDF output behind the [`CaptureExport`] trait (CoreGraphics in the app).
//! - [`pasteboard`]: writing a picture to the clipboard behind [`CapturePasteboard`].
//!
//! The desktop halves live in `apps/mercury-desktop/src/capture/`; this crate forbids `unsafe`
//! and depends on nothing platform-specific.

#![forbid(unsafe_code)]

pub mod export;
pub mod frame;
pub mod pasteboard;
pub mod qr;
pub mod recognize;
pub mod stitch;

pub use export::{CaptureExport, ExportError, ExportFormat, ExportRecord, RecordingExport};
pub use frame::{CropError, FrameError, MAX_DIMENSION, PixelRect, RgbaFrame};
pub use pasteboard::{CapturePasteboard, MemoryPasteboard, PasteboardError};
pub use qr::{QrCorrection, QrError, QrMatrix};
pub use recognize::{FakeRecognizer, RecognizeError, TextBlock, TextRecognizer, reading_order};
pub use stitch::{
    MAX_OUTPUT_HEIGHT, MAX_OUTPUT_PIXELS, PlanError, StitchError, Viewport, plan_scrolls, stitch,
    stitch_with_fixed,
};
