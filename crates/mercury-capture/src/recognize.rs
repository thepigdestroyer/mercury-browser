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

use crate::frame::{PixelRect, RgbaFrame};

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

/// The text of `blocks` in reading order: blocks with bounds from the top down and, on one row,
/// left to right; blocks without bounds after those, in the order given. OCR bounds of one
/// visual line differ by a pixel or two, so blocks whose tops are within half the median height
/// count as one row. Each text is trimmed, empty ones are skipped, and the pieces are joined by
/// one newline each - what "Copy text from image" puts on the clipboard.
pub fn reading_order(blocks: &[TextBlock]) -> String {
    let bounds = |block: &TextBlock| block.bounds.expect("filtered to those with bounds");

    let mut placed: Vec<&TextBlock> = blocks
        .iter()
        .filter(|block| block.bounds.is_some())
        .collect();
    placed.sort_by_key(|block| bounds(block).y);
    let mut heights: Vec<u32> = placed.iter().map(|block| bounds(block).height).collect();
    heights.sort_unstable();
    let tolerance = heights.get(heights.len() / 2).copied().unwrap_or(0) / 2;
    let mut lines: Vec<Vec<&TextBlock>> = Vec::new();
    for block in placed {
        let y = bounds(block).y;
        match lines.last_mut() {
            Some(line) if y <= bounds(line[0]).y.saturating_add(tolerance) => line.push(block),
            _ => lines.push(vec![block]),
        }
    }
    for line in &mut lines {
        line.sort_by_key(|block| bounds(block).x);
    }
    let unplaced = blocks.iter().filter(|block| block.bounds.is_none());
    lines
        .into_iter()
        .flatten()
        .chain(unplaced)
        .map(|block| block.text.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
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

/// A recogniser for tests: hands out the results it was given, in order, records the size of
/// every picture it saw, and refuses a result whose block bounds are outside the picture.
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
        let blocks = self
            .results
            .borrow_mut()
            .pop_front()
            .unwrap_or(Ok(Vec::new()))?;
        for block in &blocks {
            if let Some(bounds) = block.bounds
                && !bounds.is_inside(image)
            {
                return Err(RecognizeError::Failed(format!(
                    "the block {:?} is at {bounds:?}, outside the {}x{} picture",
                    block.text,
                    image.width(),
                    image.height()
                )));
            }
        }
        Ok(blocks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> RgbaFrame {
        RgbaFrame::filled(width, height, [0, 0, 0, 255]).expect("a picture")
    }

    fn block(text: &str, x: u32, y: u32) -> TextBlock {
        TextBlock {
            text: text.to_owned(),
            confidence: 0.9,
            bounds: Some(PixelRect::new(x, y, 10, 5)),
        }
    }

    #[test]
    fn text_is_put_in_reading_order() {
        let blocks = [
            block("third", 0, 20),
            block("second", 40, 10),
            block("first", 10, 10),
        ];

        assert_eq!(reading_order(&blocks), "first\nsecond\nthird");
    }

    #[test]
    fn blocks_on_one_line_are_ordered_left_to_right_despite_a_pixel_of_y() {
        let blocks = [block("right", 100, 10), block("left", 0, 11)];

        assert_eq!(reading_order(&blocks), "left\nright");
    }

    #[test]
    fn blocks_without_bounds_come_last_in_the_order_given() {
        let loose = |text: &str| TextBlock {
            text: text.to_owned(),
            confidence: 0.5,
            bounds: None,
        };
        let blocks = [loose("z"), block("a", 0, 0), loose("y")];

        assert_eq!(reading_order(&blocks), "a\nz\ny");
    }

    #[test]
    fn empty_texts_are_skipped_and_each_text_is_trimmed() {
        let blocks = [
            block("  Hello  ", 0, 0),
            block("   ", 0, 10),
            block("", 0, 20),
            block("world", 0, 30),
        ];

        assert_eq!(reading_order(&blocks), "Hello\nworld");
        assert_eq!(reading_order(&[]), "");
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
    fn the_fake_refuses_bounds_outside_the_picture() {
        let fake = FakeRecognizer::new();
        fake.returning(vec![TextBlock {
            text: "out".to_owned(),
            confidence: 0.9,
            bounds: Some(PixelRect::new(3, 0, 2, 1)),
        }]);

        let error = fake
            .recognize(&picture(4, 4))
            .expect_err("2 pixels at x 3 reach past a 4-pixel width");
        assert!(
            matches!(&error, RecognizeError::Failed(reason) if reason.contains("outside")),
            "{error:?}"
        );
        assert_eq!(fake.seen(), vec![(4, 4)], "the picture was still recorded");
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
