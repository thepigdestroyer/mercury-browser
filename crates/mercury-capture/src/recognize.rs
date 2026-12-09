// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Text in a picture (MD40, "Copy text from an image"), behind a trait.
//!
//! The real recogniser is Apple's Vision framework, which needs AppKit's main thread and
//! Objective-C calls; that half lives in `apps/mercury-desktop/src/capture/vision_macos.rs`.
//! This module has the vocabulary and a fake, so the desktop glue and the menu entry can be
//! tested without a framework.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;

use crate::frame::RgbaFrame;

/// A rectangle in picture pixels: `x` and `y` are the left and top edges, from the picture's
/// top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The column just past the right edge.
    pub const fn right(self) -> u32 {
        self.x.saturating_add(self.width)
    }

    /// The row just past the bottom edge.
    pub const fn bottom(self) -> u32 {
        self.y.saturating_add(self.height)
    }

    /// True if the whole rectangle is inside a picture of `frame`'s size.
    pub fn is_inside(self, frame: &RgbaFrame) -> bool {
        self.width > 0
            && self.height > 0
            && self.right() <= frame.width()
            && self.bottom() <= frame.height()
    }
}

/// One piece of recognised text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextBlock {
    /// The text, as the recogniser read it.
    pub text: String,
    /// The recogniser's confidence, 0.0 to 1.0.
    pub confidence: f32,
    /// Where it is in the picture, if the recogniser says.
    pub bounds: Option<PixelRect>,
}

/// Why text could not be read from a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecognizeError {
    /// The recogniser does not exist on this system (Vision on anything but macOS).
    Unavailable,
    /// The platform recogniser failed; the message is for the log, never the user.
    Failed(String),
}

impl fmt::Display for RecognizeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("text recognition is not available here"),
            Self::Failed(reason) => write!(formatter, "text recognition failed: {reason}"),
        }
    }
}

impl std::error::Error for RecognizeError {}

/// Reads text from a picture.
pub trait TextRecognizer {
    fn recognize(&self, image: &RgbaFrame) -> Result<Vec<TextBlock>, RecognizeError>;
}

/// A recogniser for tests: hands out the results it was given, in order, and records the size
/// of every picture it saw.
#[derive(Debug, Default)]
pub struct FakeRecognizer {
    results: RefCell<VecDeque<Result<Vec<TextBlock>, RecognizeError>>>,
    seen: RefCell<Vec<(u32, u32)>>,
}

impl FakeRecognizer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues one successful result.
    pub fn returning(&self, blocks: Vec<TextBlock>) {
        self.results.borrow_mut().push_back(Ok(blocks));
    }

    /// Queues one failure.
    pub fn failing(&self, error: RecognizeError) {
        self.results.borrow_mut().push_back(Err(error));
    }

    /// The size of each picture recognised so far, in call order.
    pub fn seen(&self) -> Vec<(u32, u32)> {
        self.seen.borrow().clone()
    }
}

impl TextRecognizer for FakeRecognizer {
    fn recognize(&self, image: &RgbaFrame) -> Result<Vec<TextBlock>, RecognizeError> {
        self.seen.borrow_mut().push((image.width(), image.height()));
        self.results
            .borrow_mut()
            .pop_front()
            .unwrap_or(Ok(Vec::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> RgbaFrame {
        RgbaFrame::filled(width, height, [0, 0, 0, 255]).expect("a picture")
    }

    #[test]
    fn a_rectangle_is_inside_a_picture() {
        let frame = picture(10, 5);
        assert!(PixelRect::new(0, 0, 10, 5).is_inside(&frame));
        assert!(PixelRect::new(9, 4, 1, 1).is_inside(&frame));
        assert!(!PixelRect::new(0, 0, 11, 5).is_inside(&frame), "too wide");
        assert!(!PixelRect::new(0, 0, 10, 6).is_inside(&frame), "too tall");
        assert!(
            !PixelRect::new(5, 0, 6, 1).is_inside(&frame),
            "right edge out"
        );
        assert!(!PixelRect::new(0, 0, 0, 1).is_inside(&frame), "empty");
    }

    #[test]
    fn a_rectangle_does_not_overflow_at_the_edge_of_the_world() {
        let rect = PixelRect::new(u32::MAX, u32::MAX, 10, 10);
        assert_eq!(rect.right(), u32::MAX);
        assert_eq!(rect.bottom(), u32::MAX);
        assert!(!rect.is_inside(&picture(10, 10)));
    }

    #[test]
    fn the_fake_hands_out_its_results_in_order_and_records_the_pictures() {
        let fake = FakeRecognizer::new();
        let block = TextBlock {
            text: "Hello".to_owned(),
            confidence: 0.9,
            bounds: Some(PixelRect::new(1, 1, 3, 2)),
        };
        fake.returning(vec![block.clone()]);
        fake.failing(RecognizeError::Unavailable);

        assert_eq!(fake.recognize(&picture(4, 4)), Ok(vec![block]));
        assert_eq!(
            fake.recognize(&picture(2, 3)),
            Err(RecognizeError::Unavailable)
        );
        assert_eq!(fake.recognize(&picture(1, 1)), Ok(Vec::new()), "then empty");
        assert_eq!(fake.seen(), vec![(4, 4), (2, 3), (1, 1)]);
    }

    #[test]
    fn errors_describe_themselves() {
        assert_eq!(
            RecognizeError::Unavailable.to_string(),
            "text recognition is not available here"
        );
        assert!(
            RecognizeError::Failed("no model".to_owned())
                .to_string()
                .contains("no model")
        );
    }
}
