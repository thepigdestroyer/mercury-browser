// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Writing a captured picture out (MD21, MD11 raster), behind a trait.
//!
//! PNG and PDF are one trait because a capture is saved in one of the two from the same picture.
//! The real writer is CoreGraphics (`CGImageDestination` for PNG, a `CGContext` for PDF), which
//! lives in `apps/mercury-desktop/src/capture/export_macos.rs`; this module has the trait and a
//! recording fake for the desktop glue's tests.

use std::cell::RefCell;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::frame::RgbaFrame;

/// The two formats a capture is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// A lossless picture, one file.
    Png,
    /// One page per picture, as wide and tall as the picture is.
    Pdf,
}

/// One successful write, as the fakes and the logs remember it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRecord {
    pub format: ExportFormat,
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
}

/// Why a picture could not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportError {
    reason: String,
}

impl ExportError {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the picture could not be written: {}",
            self.reason
        )
    }
}

impl std::error::Error for ExportError {}

/// Writes a picture to a file.
pub trait CaptureExport {
    fn write_png(&self, path: &Path, image: &RgbaFrame) -> Result<(), ExportError>;
    fn write_pdf(&self, path: &Path, image: &RgbaFrame) -> Result<(), ExportError>;
}

/// An exporter for tests: records every write and can be made to fail.
#[derive(Debug, Default)]
pub struct RecordingExport {
    written: RefCell<Vec<ExportRecord>>,
    failure: RefCell<Option<ExportError>>,
}

impl RecordingExport {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every write after this returns `error`.
    pub fn failing(&self, error: ExportError) {
        *self.failure.borrow_mut() = Some(error);
    }

    /// The writes that succeeded, in order.
    pub fn written(&self) -> Vec<ExportRecord> {
        self.written.borrow().clone()
    }

    fn write(
        &self,
        format: ExportFormat,
        path: &Path,
        image: &RgbaFrame,
    ) -> Result<(), ExportError> {
        if let Some(error) = self.failure.borrow().clone() {
            return Err(error);
        }
        self.written.borrow_mut().push(ExportRecord {
            format,
            path: path.to_path_buf(),
            width: image.width(),
            height: image.height(),
        });
        Ok(())
    }
}

impl CaptureExport for RecordingExport {
    fn write_png(&self, path: &Path, image: &RgbaFrame) -> Result<(), ExportError> {
        self.write(ExportFormat::Png, path, image)
    }

    fn write_pdf(&self, path: &Path, image: &RgbaFrame) -> Result<(), ExportError> {
        self.write(ExportFormat::Pdf, path, image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> RgbaFrame {
        RgbaFrame::filled(3, 2, [1, 2, 3, 255]).expect("a picture")
    }

    #[test]
    fn the_fake_records_each_format_and_size() {
        let export = RecordingExport::new();
        export
            .write_png(Path::new("/tmp/a.png"), &picture())
            .expect("writes");
        export
            .write_pdf(Path::new("/tmp/a.pdf"), &picture())
            .expect("writes");

        assert_eq!(
            export.written(),
            vec![
                ExportRecord {
                    format: ExportFormat::Png,
                    path: PathBuf::from("/tmp/a.png"),
                    width: 3,
                    height: 2,
                },
                ExportRecord {
                    format: ExportFormat::Pdf,
                    path: PathBuf::from("/tmp/a.pdf"),
                    width: 3,
                    height: 2,
                },
            ]
        );
    }

    #[test]
    fn a_failure_is_reported_and_not_recorded() {
        let export = RecordingExport::new();
        export.failing(ExportError::new("no disk"));

        assert_eq!(
            export.write_png(Path::new("/tmp/a.png"), &picture()),
            Err(ExportError::new("no disk"))
        );
        assert!(export.written().is_empty());
    }

    #[test]
    fn the_error_describes_itself() {
        let error = ExportError::new("no disk");
        assert_eq!(error.reason(), "no disk");
        assert_eq!(
            error.to_string(),
            "the picture could not be written: no disk"
        );
    }
}
