// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Full-page pictures: stitching viewport pictures together, and planning the scrolls.
//!
//! A full-page screenshot is taken in pieces: the page is scrolled one viewport at a time with a
//! small overlap, each viewport is read back as a picture, and the pieces are joined here. All
//! sizes are physical pixels; the caller applies the display scale factor.
//!
//! The overlap exists so a small scroll error cannot leave a seam. When frames overlap, the
//! **earlier** frame wins: a sticky header appears at the top of every later viewport picture, and
//! if the later picture won it would be painted into the middle of the page. A page whose frames
//! have a hole is an error, not a white band.

use std::fmt;

use crate::frame::{BYTES_PER_PIXEL, MAX_DIMENSION, RgbaFrame};

/// The tallest full-page picture accepted, in rows. The output is an [`RgbaFrame`], so its side
/// limit is the real one: a page longer than this is refused rather than allocated.
pub const MAX_OUTPUT_HEIGHT: u32 = MAX_DIMENSION;

/// The most pixels a full-page picture may have (64 Mi pixels, 256 MiB of RGBA). An endless feed
/// can be very tall; this keeps a bad plan from exhausting memory.
pub const MAX_OUTPUT_PIXELS: u64 = 64 * 1024 * 1024;

/// One viewport picture, and the page row its first row belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewport {
    /// The page row (0 is the top of the page) of the picture's first row.
    pub top: u32,
    pub frame: RgbaFrame,
}

/// Why the pieces do not make one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StitchError {
    /// There were no viewport pictures.
    NoFrames,
    /// The page height is zero.
    EmptyPage,
    /// A picture is not as wide as the first one.
    WidthMismatch { expected: u32, found: u32 },
    /// A picture reaches below the page bottom: the page height is wrong, or a page shorter
    /// than the viewport was stitched without cropping its capture.
    FramePastEnd {
        top: u32,
        height: u32,
        page_height: u32,
    },
    /// A picture starts above the one before it.
    OutOfOrder { top: u32, after: u32 },
    /// Page rows are missing, starting at `row`.
    Gap { row: u32 },
    /// The output would be above [`MAX_OUTPUT_HEIGHT`] or [`MAX_OUTPUT_PIXELS`].
    TooLarge { width: u32, height: u32 },
}

impl fmt::Display for StitchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFrames => formatter.write_str("there are no viewport pictures to stitch"),
            Self::EmptyPage => formatter.write_str("the page has no rows"),
            Self::WidthMismatch { expected, found } => write!(
                formatter,
                "a viewport picture is {found} pixels wide, but the first is {expected}"
            ),
            Self::FramePastEnd {
                top,
                height,
                page_height,
            } => write!(
                formatter,
                "a picture at row {top}, {height} rows tall, reaches below the {page_height}-row page"
            ),
            Self::OutOfOrder { top, after } => {
                write!(
                    formatter,
                    "a picture starts at row {top}, above the one at {after}"
                )
            }
            Self::Gap { row } => write!(formatter, "no picture covers row {row}"),
            Self::TooLarge { width, height } => write!(
                formatter,
                "a {width}x{height} picture is above the full-page limits ({MAX_OUTPUT_HEIGHT} rows, {MAX_OUTPUT_PIXELS} pixels)"
            ),
        }
    }
}

impl std::error::Error for StitchError {}

/// Joins viewport pictures (in page order) into one picture of the whole `page_height`-row page.
///
/// Frames must be in order, of one width, inside the page, and together cover every row; in an
/// overlap the earlier frame's pixels are kept (see the module documentation). A capture taken
/// for a page shorter than the viewport is `viewport_height` rows tall: crop it to the page
/// bottom ([`RgbaFrame::crop`]) before stitching.
pub fn stitch(frames: &[Viewport], page_height: u32) -> Result<RgbaFrame, StitchError> {
    stitch_with_fixed(frames, page_height, 0)
}

/// [`stitch`] for a page with fixed chrome: `fixed_top` rows at the top of every viewport picture
/// after the first are a sticky header (or another fixed element), not page content, and are left
/// out. The page rows they hide must already be covered by an earlier picture - the scroll plan's
/// overlap should be at least `fixed_top` - or those rows were never captured and the result is a
/// [`StitchError::Gap`]. `fixed_top` 0 is exactly [`stitch`].
pub fn stitch_with_fixed(
    frames: &[Viewport],
    page_height: u32,
    fixed_top: u32,
) -> Result<RgbaFrame, StitchError> {
    if page_height == 0 {
        return Err(StitchError::EmptyPage);
    }
    let Some(first) = frames.first() else {
        return Err(StitchError::NoFrames);
    };

    let width = first.frame.width();
    for view in frames {
        if view.frame.width() != width {
            return Err(StitchError::WidthMismatch {
                expected: width,
                found: view.frame.width(),
            });
        }
    }
    if page_height > MAX_OUTPUT_HEIGHT
        || u64::from(width) * u64::from(page_height) > MAX_OUTPUT_PIXELS
    {
        return Err(StitchError::TooLarge {
            width,
            height: page_height,
        });
    }

    let mut previous_top = None;
    for view in frames {
        let end = u64::from(view.top) + u64::from(view.frame.height());
        if end > u64::from(page_height) {
            return Err(StitchError::FramePastEnd {
                top: view.top,
                height: view.frame.height(),
                page_height,
            });
        }
        if let Some(after) = previous_top
            && view.top < after
        {
            return Err(StitchError::OutOfOrder {
                top: view.top,
                after,
            });
        }
        previous_top = Some(view.top);
    }

    // The size was checked against the caps above, so this is at most 256 MiB.
    let mut pixels = vec![0; width as usize * page_height as usize * BYTES_PER_PIXEL];
    let stride = width as usize * BYTES_PER_PIXEL;
    let mut covered = 0_u32;
    for (index, view) in frames.iter().enumerate() {
        if view.top > covered {
            return Err(StitchError::Gap { row: covered });
        }
        // Fixed chrome at the top of a later picture is the sticky header again, not page
        // content; the rows it hides were captured by an earlier picture or are lost.
        let fixed = if index == 0 {
            0
        } else {
            fixed_top.min(view.frame.height())
        };
        if view.top + fixed > covered {
            return Err(StitchError::Gap { row: covered });
        }
        // Rows of this picture above `covered` were drawn by an earlier one; keep those.
        let first_new_row = covered - view.top;
        for row in first_new_row..view.frame.height() {
            let source = view.frame.row(row);
            let start = (view.top + row) as usize * stride;
            pixels[start..start + stride].copy_from_slice(source);
        }
        covered = covered.max(view.top + view.frame.height());
    }
    if covered < page_height {
        return Err(StitchError::Gap { row: covered });
    }

    RgbaFrame::new(width, page_height, pixels).map_err(|_| StitchError::TooLarge {
        width,
        height: page_height,
    })
}

/// Why no scroll plan can be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    /// The page or the viewport has no rows.
    Empty,
    /// The overlap is the whole viewport (or more), so scrolling would not advance.
    NoProgress,
    /// The page needs more viewport pictures than the caller allows.
    TooManyFrames { needed: usize, limit: usize },
}

impl fmt::Display for PlanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("the page or the viewport has no rows"),
            Self::NoProgress => formatter.write_str("the overlap is not smaller than the viewport"),
            Self::TooManyFrames { needed, limit } => write!(
                formatter,
                "the page needs {needed} viewport pictures, but at most {limit} are allowed"
            ),
        }
    }
}

impl std::error::Error for PlanError {}

/// The page rows to scroll to, in order, to capture a `page_height`-row page in
/// `viewport_height`-row pieces.
///
/// Consecutive captures overlap by `overlap` rows (0 is allowed), and the last one is aligned
/// with the page bottom, so the pieces cover the page exactly. A page no taller than the viewport
/// is one capture at row 0; that capture is still `viewport_height` rows tall, so the caller
/// crops it to the page bottom ([`RgbaFrame::crop`]) before stitching.
pub fn plan_scrolls(
    page_height: u32,
    viewport_height: u32,
    overlap: u32,
    max_frames: usize,
) -> Result<Vec<u32>, PlanError> {
    if page_height == 0 || viewport_height == 0 {
        return Err(PlanError::Empty);
    }
    if overlap >= viewport_height {
        return Err(PlanError::NoProgress);
    }

    let last_top = page_height.saturating_sub(viewport_height);
    let step = viewport_height - overlap;
    // 0, step, 2 step, …, then the bottom-aligned last top: one more frame than steps to it.
    let needed = if last_top == 0 {
        1
    } else {
        1 + usize::try_from((u64::from(last_top)).div_ceil(u64::from(step))).unwrap_or(usize::MAX)
    };
    if needed > max_frames {
        return Err(PlanError::TooManyFrames {
            needed,
            limit: max_frames,
        });
    }

    let mut offsets = Vec::with_capacity(needed);
    offsets.push(0);
    while *offsets.last().expect("pushed 0") + viewport_height < page_height {
        let last = *offsets.last().expect("never empty");
        offsets.push(last.saturating_add(step).min(last_top));
    }
    Ok(offsets)
}
