// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Stitching viewport pictures into a full page, and planning the scrolls that take them.

use mercury_capture::{
    FrameError, MAX_OUTPUT_HEIGHT, MAX_OUTPUT_PIXELS, PixelRect, PlanError, RgbaFrame, StitchError,
    Viewport, plan_scrolls, stitch, stitch_with_fixed,
};

/// A frame `width` by `height` where every pixel of row `y` is the byte `rows[y]`.
fn rows(width: u32, rows: &[u8]) -> RgbaFrame {
    let mut pixels = Vec::new();
    for value in rows {
        for _ in 0..width {
            pixels.extend_from_slice(&[*value, *value, *value, 255]);
        }
    }
    RgbaFrame::new(width, rows.len() as u32, pixels).expect("a frame of the size given")
}

/// The first channel of every pixel of row `y`.
fn row_values(frame: &RgbaFrame, y: u32) -> Vec<u8> {
    frame
        .row(y)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[0])
        .collect()
}

fn viewport(top: u32, frame: RgbaFrame) -> Viewport {
    Viewport { top, frame }
}

#[test]
fn a_page_shorter_than_the_viewport_is_one_frame() {
    let frame = rows(2, &[1, 2]);
    let page = stitch(&[viewport(0, frame.clone())], 2).expect("one frame covers the page");

    assert_eq!(page.width(), 2);
    assert_eq!(page.height(), 2);
    assert_eq!(page, frame);
}

#[test]
fn a_short_page_is_one_capture_cropped_to_the_page_before_stitching() {
    let page_height = 20;
    let viewport_height = 30;
    assert_eq!(
        plan_scrolls(page_height, viewport_height, 2, 10),
        Ok(vec![0]),
        "a page shorter than the viewport needs one capture"
    );

    let values: Vec<u8> = (0..viewport_height).map(|row| row as u8).collect();
    let capture = rows(2, &values);
    assert_eq!(
        stitch(&[viewport(0, capture.clone())], page_height),
        Err(StitchError::FramePastEnd {
            top: 0,
            height: viewport_height,
            page_height
        }),
        "the whole viewport was captured, so it reaches below the page"
    );

    let cropped = capture
        .crop(PixelRect::new(0, 0, 2, page_height))
        .expect("the page is inside the capture");
    let page = stitch(&[viewport(0, cropped)], page_height).expect("the cropped capture fits");

    assert_eq!(page.height(), page_height);
    assert_eq!(row_values(&page, 19), vec![19, 19]);
}

#[test]
fn two_overlapping_frames_stitch_without_a_seam_and_the_earlier_one_wins() {
    let top = rows(2, &[1, 2]);
    let bottom = rows(2, &[9, 3]);
    let page =
        stitch(&[viewport(0, top), viewport(1, bottom)], 3).expect("they overlap by one row");

    assert_eq!(page.height(), 3);
    assert_eq!(row_values(&page, 0), vec![1, 1]);
    assert_eq!(
        row_values(&page, 1),
        vec![2, 2],
        "the earlier frame's row wins over the later frame's first row"
    );
    assert_eq!(row_values(&page, 2), vec![3, 3]);
}

#[test]
fn the_last_frame_is_bottom_aligned_and_covers_the_end() {
    let first = rows(1, &[1, 2, 3]);
    let last = rows(1, &[8, 9]);
    let page = stitch(&[viewport(0, first), viewport(3, last)], 5).expect("no gap");

    assert_eq!(
        (0..5).map(|y| row_values(&page, y)[0]).collect::<Vec<_>>(),
        vec![1, 2, 3, 8, 9]
    );
}

#[test]
fn a_gap_is_refused_with_its_row() {
    let error = stitch(
        &[viewport(0, rows(1, &[1, 2])), viewport(3, rows(1, &[3]))],
        4,
    )
    .expect_err("rows 2 and 3 are missing");

    assert_eq!(error, StitchError::Gap { row: 2 });
}

#[test]
fn a_page_that_stops_before_its_end_is_a_gap() {
    let error = stitch(&[viewport(0, rows(1, &[1, 2]))], 3).expect_err("row 2 is missing");

    assert_eq!(error, StitchError::Gap { row: 2 });
}

#[test]
fn frames_of_different_widths_are_refused() {
    let error = stitch(&[viewport(0, rows(2, &[1])), viewport(1, rows(3, &[2]))], 2)
        .expect_err("widths differ");

    assert_eq!(
        error,
        StitchError::WidthMismatch {
            expected: 2,
            found: 3
        }
    );
}

#[test]
fn a_frame_past_the_page_end_is_refused() {
    let error = stitch(
        &[viewport(0, rows(1, &[1, 2])), viewport(1, rows(1, &[3, 4]))],
        2,
    )
    .expect_err("the second frame reaches row 3 of a 2-row page");

    assert_eq!(
        error,
        StitchError::FramePastEnd {
            top: 1,
            height: 2,
            page_height: 2
        }
    );
}

#[test]
fn frames_out_of_order_are_refused() {
    let error = stitch(&[viewport(2, rows(1, &[1])), viewport(0, rows(1, &[3]))], 3)
        .expect_err("the second frame starts above the first");

    assert_eq!(error, StitchError::OutOfOrder { top: 0, after: 2 });
}

#[test]
fn an_empty_list_is_refused() {
    assert_eq!(stitch(&[], 1), Err(StitchError::NoFrames));
}

#[test]
fn an_empty_page_is_refused() {
    assert_eq!(
        stitch(&[viewport(0, rows(1, &[1]))], 0),
        Err(StitchError::EmptyPage)
    );
}

#[test]
fn an_output_at_the_height_cap_is_accepted() {
    let values: Vec<u8> = (0..MAX_OUTPUT_HEIGHT).map(|row| row as u8).collect();
    let page = stitch(&[viewport(0, rows(1, &values))], MAX_OUTPUT_HEIGHT)
        .expect("a page exactly at the cap");

    assert_eq!(page.height(), MAX_OUTPUT_HEIGHT);
}

#[test]
fn an_output_above_the_height_cap_is_refused() {
    let error = stitch(&[viewport(0, rows(1, &[1]))], MAX_OUTPUT_HEIGHT + 1)
        .expect_err("taller than the cap");

    assert_eq!(
        error,
        StitchError::TooLarge {
            width: 1,
            height: MAX_OUTPUT_HEIGHT + 1
        }
    );
}

#[test]
fn an_output_above_the_pixel_cap_is_refused() {
    // 16384 wide by 4097 rows is 67 125 248 pixels, above the 64 MiB cap; the frame is one row.
    let width = 16_384;
    let height = (MAX_OUTPUT_PIXELS / u64::from(width)) as u32 + 1;
    let error = stitch(&[viewport(0, rows(width, &[1]))], height).expect_err("too many pixels");

    assert_eq!(error, StitchError::TooLarge { width, height });
}

#[test]
fn a_frame_repeated_at_the_same_offset_adds_nothing() {
    let frame = rows(2, &[1, 2]);
    let page = stitch(&[viewport(0, frame.clone()), viewport(0, frame)], 2).expect("same frame");

    assert_eq!(page.height(), 2);
    assert_eq!(row_values(&page, 1), vec![2, 2]);
}

#[test]
fn a_frame_fully_inside_earlier_coverage_does_not_move_coverage_back() {
    let page = stitch(
        &[
            viewport(0, rows(1, &[1, 2, 3])),
            viewport(1, rows(1, &[9])),
            viewport(3, rows(1, &[4])),
        ],
        4,
    )
    .expect("the last frame starts where the first ended");

    assert_eq!(
        (0..4).map(|y| row_values(&page, y)[0]).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
}

#[test]
fn a_fixed_header_is_masked_across_its_whole_height() {
    // Page 6, viewport 4, overlap 2: offsets 0 and 2. The header is 2 rows, so the second
    // picture's first two rows (page rows 2 and 3) are the sticky header again.
    let frames = [
        viewport(0, rows(1, &[10, 11, 12, 13])),
        viewport(2, rows(1, &[99, 99, 14, 15])),
    ];
    let page = stitch_with_fixed(&frames, 6, 2).expect("the header rows were already covered");

    assert_eq!(
        (0..6).map(|y| row_values(&page, y)[0]).collect::<Vec<_>>(),
        vec![10, 11, 12, 13, 14, 15]
    );
}

#[test]
fn a_fixed_header_taller_than_the_overlap_is_not_painted_over_the_page() {
    // Page 5, viewport 4, overlap 1: offsets 0 and 1. The second picture's rows 0..4 hide page
    // rows 1..5, and page row 4 is below the first picture's coverage.
    let frames = [
        viewport(0, rows(1, &[10, 11, 12, 13])),
        viewport(1, rows(1, &[99, 99, 99, 99])),
    ];
    assert_eq!(
        stitch_with_fixed(&frames, 5, 4),
        Err(StitchError::Gap { row: 4 }),
        "rows hidden by the header were never captured"
    );
    assert!(
        stitch(&frames, 5).is_ok(),
        "without knowing about the header it is taken as page content"
    );
}

#[test]
fn a_fixed_header_with_no_overlap_is_masked_not_painted() {
    // Page 4, viewport 2, overlap 0: offsets 0 and 2. The second picture's first row is the
    // header again, and with no overlap it hides page row 2, which nothing else captured.
    let frames = [viewport(0, rows(1, &[1, 2])), viewport(2, rows(1, &[9, 4]))];
    assert!(stitch(&frames, 4).is_ok(), "the header is taken as content");
    assert_eq!(
        stitch_with_fixed(&frames, 4, 1),
        Err(StitchError::Gap { row: 2 }),
        "the header is not page content, even with no overlap"
    );
}

#[test]
fn a_frame_error_is_reported_by_the_frame_not_the_stitcher() {
    assert_eq!(RgbaFrame::new(0, 0, Vec::new()), Err(FrameError::Empty));
}

// ---------------------------------------------------------------------------------------------
// The scroll plan
// ---------------------------------------------------------------------------------------------

#[test]
fn a_page_shorter_than_the_viewport_needs_one_capture() {
    assert_eq!(plan_scrolls(20, 30, 2, 10), Ok(vec![0]));
    assert_eq!(plan_scrolls(30, 30, 2, 10), Ok(vec![0]));
}

#[test]
fn the_plan_steps_by_the_viewport_minus_the_overlap() {
    // Page 100, viewport 30, overlap 2: step 28, offsets 0, 28, 56, then 70 (bottom aligned).
    assert_eq!(plan_scrolls(100, 30, 2, 10), Ok(vec![0, 28, 56, 70]));
}

#[test]
fn the_plan_ends_on_the_bottom_aligned_frame() {
    // Page 1600, viewport 800, overlap 40: 0, 760, then the bottom-aligned 800 - not 1520.
    assert_eq!(plan_scrolls(1600, 800, 40, 10), Ok(vec![0, 760, 800]));
    // Page 2500: 0, 760, 1520, then 1700 (bottom aligned, not 2280).
    assert_eq!(
        plan_scrolls(2500, 800, 40, 10),
        Ok(vec![0, 760, 1520, 1700])
    );
}

#[test]
fn no_overlap_steps_exactly_one_viewport() {
    assert_eq!(plan_scrolls(90, 30, 0, 10), Ok(vec![0, 30, 60]));
}

#[test]
fn an_overlap_of_the_whole_viewport_makes_no_progress() {
    assert_eq!(plan_scrolls(100, 30, 30, 10), Err(PlanError::NoProgress));
    assert_eq!(plan_scrolls(100, 30, 31, 10), Err(PlanError::NoProgress));
}

#[test]
fn a_plan_over_the_frame_limit_is_refused() {
    // Page 100, viewport 30, overlap 2 needs 4 frames.
    assert_eq!(
        plan_scrolls(100, 30, 2, 3),
        Err(PlanError::TooManyFrames {
            needed: 4,
            limit: 3
        })
    );
    assert_eq!(plan_scrolls(100, 30, 2, 4), Ok(vec![0, 28, 56, 70]));
    assert_eq!(
        plan_scrolls(100, 30, 2, 0),
        Err(PlanError::TooManyFrames {
            needed: 4,
            limit: 0
        })
    );
}

#[test]
fn an_empty_page_or_viewport_is_refused() {
    assert_eq!(plan_scrolls(0, 30, 2, 10), Err(PlanError::Empty));
    assert_eq!(plan_scrolls(100, 0, 2, 10), Err(PlanError::Empty));
}

#[test]
fn every_plan_covers_the_page() {
    for page in 1..=200u32 {
        for viewport in 1..=40u32 {
            for overlap in 0..viewport {
                let plan = plan_scrolls(page, viewport, overlap, 1000).unwrap_or_else(|e| {
                    panic!("page {page} viewport {viewport} overlap {overlap}: {e}")
                });
                assert_eq!(plan[0], 0, "page {page} viewport {viewport}");
                assert!(
                    *plan.last().unwrap() + viewport >= page,
                    "the last frame reaches the page bottom: page {page} viewport {viewport} overlap {overlap} plan {plan:?}"
                );
                for pair in plan.windows(2) {
                    assert!(pair[1] > pair[0], "offsets increase: {plan:?}");
                    assert!(
                        pair[1] <= pair[0] + viewport,
                        "no gap between frames: {plan:?}"
                    );
                }
            }
        }
    }
}
