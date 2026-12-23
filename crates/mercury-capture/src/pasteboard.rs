// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Putting a captured picture on the clipboard (MA32), behind a trait.
//!
//! There is one clipboard owner in the process: the clipboard lane's `Pasteboard`. The desktop
//! implementation of this trait is added to that type (an image path beside `write_text`), not to
//! a second clipboard type; automated runs and tests get [`MemoryPasteboard`], which never
//! touches the user's clipboard.

use std::cell::RefCell;
use std::fmt;

use crate::frame::RgbaFrame;

/// Why a picture could not be put on the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteboardError {
    /// The system clipboard is not available (a headless session).
    Unavailable,
}

impl fmt::Display for PasteboardError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("the clipboard is not available"),
        }
    }
}

impl std::error::Error for PasteboardError {}

/// Writes a picture to the clipboard.
pub trait CapturePasteboard {
    fn write_image(&self, image: &RgbaFrame) -> Result<(), PasteboardError>;
}

/// A clipboard in memory: keeps the last picture written.
#[derive(Debug, Default)]
pub struct MemoryPasteboard {
    image: RefCell<Option<RgbaFrame>>,
}

impl MemoryPasteboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// The last picture written, if any.
    pub fn image(&self) -> Option<RgbaFrame> {
        self.image.borrow().clone()
    }
}

impl CapturePasteboard for MemoryPasteboard {
    fn write_image(&self, image: &RgbaFrame) -> Result<(), PasteboardError> {
        *self.image.borrow_mut() = Some(image.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_pasteboard_keeps_the_last_picture() {
        let pasteboard = MemoryPasteboard::new();
        assert_eq!(pasteboard.image(), None);

        let first = RgbaFrame::filled(2, 1, [1, 2, 3, 255]).expect("a picture");
        let second = RgbaFrame::filled(1, 2, [4, 5, 6, 255]).expect("a picture");
        pasteboard.write_image(&first).expect("writes");
        pasteboard.write_image(&second).expect("writes");

        assert_eq!(pasteboard.image(), Some(second));
    }

    #[test]
    fn the_error_describes_itself() {
        assert_eq!(
            PasteboardError::Unavailable.to_string(),
            "the clipboard is not available"
        );
    }
}
