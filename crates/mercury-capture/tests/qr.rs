// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The QR code of the page address: encoding, the matrix, and rendering to grey.
//!
//! The round trip goes through `rqrr`, an independent decoder, so a bug shared by the encoder
//! and a reader written here could not hide.

use mercury_capture::{QrCorrection, QrError, QrMatrix};

/// Reads a QR code back from the grey picture `to_gray` rendered.
fn decode(gray: &[u8], side: usize) -> String {
    let mut prepared =
        rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| gray[y * side + x]);
    let grids = prepared.detect_grids();
    assert_eq!(grids.len(), 1, "exactly one QR code in the picture");
    let (_, text) = grids[0].decode().expect("the code decodes");
    text
}

#[test]
fn a_short_address_round_trips() {
    let matrix = QrMatrix::encode("https://mercury.example/").expect("a short address");
    let side = matrix.side_with(4, 1) as usize;
    let gray = matrix.to_gray(1, 4).expect("renders");

    assert_eq!(decode(&gray, side), "https://mercury.example/");
}

#[test]
fn text_in_other_scripts_round_trips() {
    let text = "héllo wörld — 日本語 ✓";
    let matrix = QrMatrix::encode(text).expect("UTF-8 fits");
    let side = matrix.side_with(4, 1) as usize;
    let gray = matrix.to_gray(1, 4).expect("renders");

    assert_eq!(decode(&gray, side), text);
}

#[test]
fn a_long_address_round_trips_at_every_correction_level() {
    let text = format!("https://mercury.example/{}", "a/".repeat(120));
    for correction in [
        QrCorrection::Low,
        QrCorrection::Medium,
        QrCorrection::Quartile,
        QrCorrection::High,
    ] {
        let matrix = QrMatrix::encode_with(&text, correction).expect("about 250 bytes fits");
        let side = matrix.side_with(4, 2) as usize;
        let gray = matrix.to_gray(2, 4).expect("renders");
        assert_eq!(decode(&gray, side), text, "{correction:?}");
    }
}

/// True if a 7-module finder pattern (dark border, light ring, dark 3-module centre) sits with
/// its top-left module at `left`, `top`.
fn is_finder(matrix: &QrMatrix, left: u32, top: u32) -> bool {
    for offset in 0..7 {
        if !matrix.is_dark(left + offset, top) || !matrix.is_dark(left, top + offset) {
            return false;
        }
    }
    !matrix.is_dark(left + 1, top + 1)
        && !matrix.is_dark(left + 5, top + 1)
        && matrix.is_dark(left + 3, top + 3)
}

#[test]
fn the_matrix_is_square_with_finder_patterns_at_three_corners() {
    let matrix = QrMatrix::encode("https://mercury.example/").expect("fits");
    let width = matrix.width();

    assert_eq!(width % 4, 1, "a QR code is 4 * version + 17 modules wide");

    for (left, top) in [(0, 0), (width - 7, 0), (0, width - 7)] {
        assert!(is_finder(&matrix, left, top), "finder at {left},{top}");
    }
    assert!(
        !is_finder(&matrix, width - 7, width - 7),
        "the fourth corner is data area, not a finder pattern"
    );
}

#[test]
fn out_of_range_modules_are_light() {
    let matrix = QrMatrix::encode("x").expect("fits");

    assert!(!matrix.is_dark(matrix.width(), 0));
    assert!(!matrix.is_dark(0, u32::MAX));
}

#[test]
fn the_grey_picture_has_the_quiet_zone_and_the_scale() {
    let matrix = QrMatrix::encode("x").expect("fits");
    let width = matrix.width();
    let scale = 3;
    let quiet = 2;
    let side = (width + 2 * quiet) * scale;

    assert_eq!(matrix.side_with(quiet, scale), side);
    let gray = matrix.to_gray(scale, quiet).expect("renders");
    assert_eq!(gray.len(), side as usize * side as usize);

    // The quiet zone is light on every side.
    for i in 0..side {
        for j in 0..(quiet * scale) {
            assert_eq!(gray[(j * side + i) as usize], 255, "above");
            assert_eq!(gray[((side - 1 - j) * side + i) as usize], 255, "below");
            assert_eq!(gray[(i * side + j) as usize], 255, "left");
            assert_eq!(gray[(i * side + side - 1 - j) as usize], 255, "right");
        }
    }
    // The first module (the finder's dark corner) is dark, scaled.
    for y in 0..scale {
        for x in 0..scale {
            let at = ((quiet * scale + y) * side + quiet * scale + x) as usize;
            assert_eq!(gray[at], 0);
        }
    }
    assert!(matrix.is_dark(0, 0));
}

#[test]
fn an_empty_text_is_refused() {
    assert_eq!(QrMatrix::encode(""), Err(QrError::EmptyText));
}

#[test]
fn a_text_too_long_for_a_qr_code_is_refused() {
    let text = "x".repeat(10_000);
    assert_eq!(
        QrMatrix::encode_with(&text, QrCorrection::High),
        Err(QrError::TooLong)
    );
}

#[test]
fn a_zero_scale_or_an_oversized_picture_is_refused() {
    let matrix = QrMatrix::encode("x").expect("fits");

    assert_eq!(matrix.to_gray(0, 4), Err(QrError::ZeroScale));
    assert!(matches!(
        matrix.to_gray(100_000, 4),
        Err(QrError::TooLarge { .. })
    ));
}

#[test]
fn the_default_correction_is_medium() {
    assert_eq!(QrCorrection::default(), QrCorrection::Medium);
}
