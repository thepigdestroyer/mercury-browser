// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The one picture type of this crate.

use std::fmt;

/// The largest width or height accepted, in pixels. No screen or page is bigger, and the bound
/// keeps the size arithmetic far from overflow.
pub const MAX_DIMENSION: u32 = 16_384;

/// A tightly packed picture: 4 bytes per pixel (red, green, blue, alpha), rows from the top to
/// the bottom, no padding between rows. The only way to make one is [`RgbaFrame::new`] (or
/// [`RgbaFrame::filled`]), which checks the size, so every `RgbaFrame` has `width * height * 4`
/// bytes and no zero side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaFrame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

/// Why a buffer is not a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// The width or the height is zero.
    Empty,
    /// The width or the height is above [`MAX_DIMENSION`].
    TooLarge { width: u32, height: u32 },
    /// The buffer is not `width * height * 4` bytes long.
    LengthMismatch { expected: usize, actual: usize },
}

impl fmt::Display for FrameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("the picture has no pixels"),
            Self::TooLarge { width, height } => write!(
                formatter,
                "a picture of {width}x{height} pixels is larger than {MAX_DIMENSION} on a side"
            ),
            Self::LengthMismatch { expected, actual } => write!(
                formatter,
                "the pixel buffer holds {actual} bytes, but the size needs {expected}"
            ),
        }
    }
}

impl std::error::Error for FrameError {}

/// Bytes per pixel: red, green, blue, alpha.
pub(crate) const BYTES_PER_PIXEL: usize = 4;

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

/// Why a rectangle is not a piece of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropError {
    /// The rectangle has no pixels.
    Empty,
    /// The rectangle reaches outside the picture.
    Outside {
        rect: PixelRect,
        width: u32,
        height: u32,
    },
}

impl fmt::Display for CropError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("the rectangle has no pixels"),
            Self::Outside {
                rect,
                width,
                height,
            } => write!(
                formatter,
                "the rectangle at {},{} sized {}x{} reaches outside the {width}x{height} picture",
                rect.x, rect.y, rect.width, rect.height
            ),
        }
    }
}

impl std::error::Error for CropError {}

impl RgbaFrame {
    /// Wraps `pixels` (RGBA8, top row first) as a picture of `width` by `height` pixels.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, FrameError> {
        if width == 0 || height == 0 {
            return Err(FrameError::Empty);
        }
        if width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(FrameError::TooLarge { width, height });
        }
        // At most 16384 * 16384 * 4 = 2^30, which fits a `usize` on every supported target.
        let expected = width as usize * height as usize * BYTES_PER_PIXEL;
        if pixels.len() != expected {
            return Err(FrameError::LengthMismatch {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// A picture of `width` by `height` pixels, every one the colour `rgba`.
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Result<Self, FrameError> {
        // Refuse an impossible size before making the buffer (a 16384 square is 1 GiB).
        check_size(width, height)?;
        let pixels = rgba.repeat(width as usize * height as usize);
        Self::new(width, height, pixels)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixels: RGBA8, top row first, `width * height * 4` bytes.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Row `y` (0 is the top row), `width * 4` bytes. Panics if `y` is not a row of the picture.
    pub fn row(&self, y: u32) -> &[u8] {
        assert!(
            y < self.height,
            "row {y} of a picture {} rows tall",
            self.height
        );
        let start = y as usize * self.width as usize * BYTES_PER_PIXEL;
        &self.pixels[start..start + self.width as usize * BYTES_PER_PIXEL]
    }

    /// Gives the pixel buffer back, for example to hand it to an image library.
    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    /// The part of the picture inside `rect` (an area or an element of a screenshot).
    pub fn crop(&self, rect: PixelRect) -> Result<Self, CropError> {
        if rect.width == 0 || rect.height == 0 {
            return Err(CropError::Empty);
        }
        if !rect.is_inside(self) {
            return Err(CropError::Outside {
                rect,
                width: self.width,
                height: self.height,
            });
        }
        let mut pixels =
            Vec::with_capacity(rect.width as usize * rect.height as usize * BYTES_PER_PIXEL);
        for y in rect.y..rect.bottom() {
            let start = (y as usize * self.width as usize + rect.x as usize) * BYTES_PER_PIXEL;
            let end = start + rect.width as usize * BYTES_PER_PIXEL;
            pixels.extend_from_slice(&self.pixels[start..end]);
        }
        Self::new(rect.width, rect.height, pixels).map_err(|_| CropError::Outside {
            rect,
            width: self.width,
            height: self.height,
        })
    }

    /// The size of the pixel buffer in bytes.
    pub fn byte_len(&self) -> usize {
        self.pixels.len()
    }
}

/// Checks a size without making a buffer: the same rules as [`RgbaFrame::new`]'s.
pub(crate) fn check_size(width: u32, height: u32) -> Result<(), FrameError> {
    if width == 0 || height == 0 {
        return Err(FrameError::Empty);
    }
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(FrameError::TooLarge { width, height });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_of_the_right_length_is_a_picture() {
        let frame = RgbaFrame::new(3, 2, vec![7; 24]).expect("3x2 needs 24 bytes");

        assert_eq!((frame.width(), frame.height()), (3, 2));
        assert_eq!(frame.byte_len(), 24);
        assert_eq!(frame.pixels(), &[7; 24][..]);
        assert_eq!(frame.into_pixels(), vec![7; 24]);
    }

    #[test]
    fn a_picture_with_no_pixels_is_refused() {
        assert_eq!(RgbaFrame::new(0, 5, Vec::new()), Err(FrameError::Empty));
        assert_eq!(RgbaFrame::new(5, 0, Vec::new()), Err(FrameError::Empty));
        assert_eq!(RgbaFrame::filled(0, 1, [0; 4]), Err(FrameError::Empty));
    }

    #[test]
    fn a_picture_above_the_largest_side_is_refused_before_its_buffer_is_measured() {
        assert_eq!(
            RgbaFrame::new(MAX_DIMENSION + 1, 1, Vec::new()),
            Err(FrameError::TooLarge {
                width: MAX_DIMENSION + 1,
                height: 1
            })
        );
        assert_eq!(
            RgbaFrame::new(1, u32::MAX, Vec::new()),
            Err(FrameError::TooLarge {
                width: 1,
                height: u32::MAX
            })
        );
    }

    #[test]
    fn a_buffer_of_the_wrong_length_is_refused() {
        assert_eq!(
            RgbaFrame::new(2, 2, vec![0; 15]),
            Err(FrameError::LengthMismatch {
                expected: 16,
                actual: 15
            })
        );
        assert_eq!(
            RgbaFrame::new(2, 2, vec![0; 17]),
            Err(FrameError::LengthMismatch {
                expected: 16,
                actual: 17
            })
        );
    }

    #[test]
    fn a_row_is_the_pixels_of_one_line() {
        let frame = RgbaFrame::new(
            2,
            2,
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        )
        .expect("2x2");

        assert_eq!(frame.row(0), &[1, 2, 3, 4, 5, 6, 7, 8][..]);
        assert_eq!(frame.row(1), &[9, 10, 11, 12, 13, 14, 15, 16][..]);
    }

    #[test]
    fn a_filled_picture_repeats_the_colour() {
        let frame = RgbaFrame::filled(2, 1, [9, 8, 7, 6]).expect("2x1");

        assert_eq!(frame.pixels(), &[9, 8, 7, 6, 9, 8, 7, 6][..]);
    }

    #[test]
    fn errors_describe_themselves() {
        assert_eq!(FrameError::Empty.to_string(), "the picture has no pixels");
        assert!(
            FrameError::LengthMismatch {
                expected: 16,
                actual: 15
            }
            .to_string()
            .contains("15 bytes")
        );
    }

    #[test]
    fn a_rectangle_is_inside_a_picture() {
        let frame = RgbaFrame::filled(10, 5, [0; 4]).expect("a picture");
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
        assert!(!rect.is_inside(&RgbaFrame::filled(10, 10, [0; 4]).expect("a picture")));
    }

    /// 3 by 2, the pixel at column x row y is `[x, y, 0, 255]`.
    fn marked() -> RgbaFrame {
        let mut pixels = Vec::new();
        for y in 0..2u8 {
            for x in 0..3u8 {
                pixels.extend_from_slice(&[x, y, 0, 255]);
            }
        }
        RgbaFrame::new(3, 2, pixels).expect("a picture")
    }

    #[test]
    fn cropping_keeps_the_rectangle() {
        let frame = marked();
        let cropped = frame.crop(PixelRect::new(1, 0, 2, 2)).expect("inside");

        assert_eq!((cropped.width(), cropped.height()), (2, 2));
        assert_eq!(cropped.row(0), &[1, 0, 0, 255, 2, 0, 0, 255][..]);
        assert_eq!(cropped.row(1), &[1, 1, 0, 255, 2, 1, 0, 255][..]);
        assert_eq!(
            frame.crop(PixelRect::new(0, 0, 3, 2)).expect("all of it"),
            frame
        );
        assert_eq!(
            frame.crop(PixelRect::new(2, 1, 1, 1)).expect("one pixel"),
            RgbaFrame::new(1, 1, vec![2, 1, 0, 255]).expect("a picture")
        );
    }

    #[test]
    fn an_empty_or_outside_rectangle_is_not_cropped() {
        let frame = marked();
        assert_eq!(
            frame.crop(PixelRect::new(0, 0, 0, 1)),
            Err(CropError::Empty)
        );
        assert_eq!(
            frame.crop(PixelRect::new(0, 0, 1, 0)),
            Err(CropError::Empty)
        );
        let outside = PixelRect::new(2, 0, 2, 1);
        assert_eq!(
            frame.crop(outside),
            Err(CropError::Outside {
                rect: outside,
                width: 3,
                height: 2
            })
        );
        assert_eq!(
            CropError::Outside {
                rect: outside,
                width: 3,
                height: 2
            }
            .to_string(),
            "the rectangle at 2,0 sized 2x1 reaches outside the 3x2 picture"
        );
    }
}
