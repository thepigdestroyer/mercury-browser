// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Desktop capture actions wired onto [`mercury_capture`].
//!
//! Provides PNG encoding and saving ([`mercury_capture::export`]), clipboard image copy
//! ([`mercury_capture::pasteboard`]), QR encoding and scanning ([`mercury_capture::qr`]),
//! OCR text recognition behind [`mercury_capture::TextRecognizer`], and full-page viewport
//! stitching ([`mercury_capture::stitch`]).

use std::borrow::Cow;
use std::cell::RefCell;
use std::path::Path;

use image::ImageEncoder as _;
use mercury_capture::{
    CaptureExport, CapturePasteboard, ExportError, PasteboardError, PixelRect, QrCorrection,
    QrMatrix, RecognizeError, RgbaFrame, TextRecognizer, Viewport, plan_scrolls, reading_order,
    stitch, stitch_with_fixed,
};

/// One captured viewport strip for full-page stitching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CapturedStrip {
    /// Page row (physical pixels, 0 = top of page) where this strip begins.
    pub(crate) top: u32,
    /// Width of the strip in physical pixels.
    pub(crate) width: u32,
    /// Height of the strip in physical pixels.
    pub(crate) height: u32,
    /// Tightly packed RGBA8 pixel bytes (`width * height * 4`).
    pub(crate) rgba: Vec<u8>,
}

thread_local! {
    static TEXT_RECOGNIZER: RefCell<Option<Box<dyn TextRecognizer>>> = const { RefCell::new(None) };
}

/// Installs (or clears, with `None`) the platform [`TextRecognizer`] used by [`recognize_text`].
pub(crate) fn set_text_recognizer(recognizer: Option<Box<dyn TextRecognizer>>) {
    TEXT_RECOGNIZER.with(|slot| *slot.borrow_mut() = recognizer);
}

/// Desktop implementation of [`CaptureExport`] backed by the `image` PNG encoder.
struct DesktopExport;

impl CaptureExport for DesktopExport {
    fn write_png(&self, path: &Path, image: &RgbaFrame) -> Result<(), ExportError> {
        let png = encode_frame_png(image).map_err(ExportError::new)?;
        std::fs::write(path, &png)
            .map_err(|error| ExportError::new(format!("{}: {error}", path.display())))
    }

    fn write_pdf(&self, _path: &Path, _image: &RgbaFrame) -> Result<(), ExportError> {
        Err(ExportError::new(
            "PDF capture export is handled by the print pipeline",
        ))
    }
}

/// Desktop implementation of [`CapturePasteboard`] backed by `arboard`.
struct SystemCapturePasteboard;

impl CapturePasteboard for SystemCapturePasteboard {
    fn write_image(&self, image: &RgbaFrame) -> Result<(), PasteboardError> {
        let mut clipboard = arboard::Clipboard::new().map_err(|_| PasteboardError::Unavailable)?;
        clipboard
            .set()
            .image(arboard::ImageData {
                width: image.width() as usize,
                height: image.height() as usize,
                bytes: Cow::Borrowed(image.pixels()),
            })
            .map_err(|_| PasteboardError::Unavailable)
    }
}

fn validate_frame(rgba: &[u8], width: u32, height: u32) -> Result<RgbaFrame, String> {
    RgbaFrame::new(width, height, rgba.to_vec()).map_err(|error| error.to_string())
}

fn encode_frame_png(frame: &RgbaFrame) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            frame.pixels(),
            frame.width(),
            frame.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| format!("failed to encode PNG: {error}"))?;
    Ok(out)
}

/// Validates RGBA8 pixels via [`RgbaFrame`] and encodes them into a lossless PNG byte buffer.
pub(crate) fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let frame = validate_frame(rgba, width, height)?;
    encode_frame_png(&frame)
}

/// Encodes RGBA8 pixels as a PNG and writes them to `path`.
pub(crate) fn save_png_to_path(
    rgba: &[u8],
    width: u32,
    height: u32,
    path: &Path,
) -> Result<(), String> {
    save_png_with(rgba, width, height, path, &DesktopExport)
}

/// Validates RGBA8 pixels and writes them through an explicit [`CaptureExport`].
pub(crate) fn save_png_with(
    rgba: &[u8],
    width: u32,
    height: u32,
    path: &Path,
    exporter: &dyn CaptureExport,
) -> Result<(), String> {
    let frame = validate_frame(rgba, width, height)?;
    exporter
        .write_png(path, &frame)
        .map_err(|error| error.to_string())
}

/// Copies RGBA8 pixels to the system clipboard.
pub(crate) fn copy_image_to_clipboard(rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
    copy_image_with(rgba, width, height, &SystemCapturePasteboard)
}

/// Validates RGBA8 pixels and copies them through an explicit [`CapturePasteboard`].
pub(crate) fn copy_image_with(
    rgba: &[u8],
    width: u32,
    height: u32,
    pasteboard: &dyn CapturePasteboard,
) -> Result<(), String> {
    let frame = validate_frame(rgba, width, height)?;
    pasteboard
        .write_image(&frame)
        .map_err(|error| error.to_string())
}

/// Crops an RGBA8 image to `rect`, returning `(rgba, width, height)`.
#[allow(dead_code)]
pub(crate) fn crop_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    rect: PixelRect,
) -> Result<(Vec<u8>, u32, u32), String> {
    let frame = validate_frame(rgba, width, height)?;
    let cropped = frame.crop(rect).map_err(|error| error.to_string())?;
    let cropped_w = cropped.width();
    let cropped_h = cropped.height();
    Ok((cropped.into_pixels(), cropped_w, cropped_h))
}

/// Encodes `text` as a QR code rendered to RGBA8 pixels with `scale` pixels per module and a
/// `quiet_zone`-module light border, returning `(rgba, width, height)`.
pub(crate) fn encode_qr_rgba(
    text: &str,
    scale: u32,
    quiet_zone: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    encode_qr_rgba_with(text, QrCorrection::default(), scale, quiet_zone)
}

/// Like [`encode_qr_rgba`] with an explicit [`QrCorrection`] level.
pub(crate) fn encode_qr_rgba_with(
    text: &str,
    correction: QrCorrection,
    scale: u32,
    quiet_zone: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    let matrix = QrMatrix::encode_with(text, correction).map_err(|error| error.to_string())?;
    let gray = matrix
        .to_gray(scale, quiet_zone)
        .map_err(|error| error.to_string())?;
    let side = matrix.side_with(quiet_zone, scale);
    let mut rgba = Vec::with_capacity(gray.len() * 4);
    for value in gray {
        rgba.extend_from_slice(&[value, value, value, 255]);
    }
    Ok((rgba, side, side))
}

/// Encodes `text` as a QR code PNG byte buffer.
pub(crate) fn encode_qr_png(text: &str, scale: u32, quiet_zone: u32) -> Result<Vec<u8>, String> {
    let (rgba, width, height) = encode_qr_rgba(text, scale, quiet_zone)?;
    encode_png(&rgba, width, height)
}

/// Scans an RGBA8 image for axis-aligned QR codes (Model 2, versions 1..=10) and returns the
/// decoded UTF-8 payloads. Returns an empty vector if dimensions are invalid or no QR code is
/// found.
pub(crate) fn scan_qr_codes(rgba: &[u8], width: u32, height: u32) -> Vec<String> {
    let Ok(frame) = validate_frame(rgba, width, height) else {
        return Vec::new();
    };
    match qr_decode::decode_axis_aligned(&frame) {
        Some(payload) => vec![payload],
        None => Vec::new(),
    }
}

/// Recognises text from an RGBA8 image using the installed platform [`TextRecognizer`], returning
/// blocks ordered in natural reading order via [`mercury_capture::reading_order`].
pub(crate) fn recognize_text(rgba: &[u8], width: u32, height: u32) -> Result<String, String> {
    let frame = validate_frame(rgba, width, height)?;
    TEXT_RECOGNIZER.with(|slot| {
        let borrow = slot.borrow();
        let Some(recognizer) = borrow.as_deref() else {
            return Err(RecognizeError::Unavailable.to_string());
        };
        let blocks = recognizer
            .recognize(&frame)
            .map_err(|error| error.to_string())?;
        Ok(reading_order(&blocks))
    })
}

/// Recognises text from an RGBA8 image using an explicit [`TextRecognizer`].
pub(crate) fn recognize_text_with(
    rgba: &[u8],
    width: u32,
    height: u32,
    recognizer: &dyn TextRecognizer,
) -> Result<String, String> {
    let frame = validate_frame(rgba, width, height)?;
    let blocks = recognizer
        .recognize(&frame)
        .map_err(|error| error.to_string())?;
    Ok(reading_order(&blocks))
}

/// Stitches ordered viewport strips into one full-page RGBA8 image using
/// [`mercury_capture::stitch`], returning `(rgba, width, height)`.
pub(crate) fn stitch_frames(frames: &[CapturedStrip]) -> Result<(Vec<u8>, u32, u32), String> {
    let mut viewports = Vec::with_capacity(frames.len());
    let mut page_height = 0_u32;
    for strip in frames {
        let frame = validate_frame(&strip.rgba, strip.width, strip.height)?;
        let bottom = strip
            .top
            .checked_add(strip.height)
            .ok_or_else(|| "captured strip height overflows u32".to_owned())?;
        page_height = page_height.max(bottom);
        viewports.push(Viewport {
            top: strip.top,
            frame,
        });
    }
    let stitched = stitch(&viewports, page_height).map_err(|error| error.to_string())?;
    let width = stitched.width();
    let height = stitched.height();
    Ok((stitched.into_pixels(), width, height))
}

/// Stitches ordered viewport strips while excluding `fixed_top` rows of sticky chrome from every
/// strip after the first.
#[allow(dead_code)]
pub(crate) fn stitch_frames_with_fixed(
    frames: &[CapturedStrip],
    page_height: u32,
    fixed_top: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    let mut viewports = Vec::with_capacity(frames.len());
    for strip in frames {
        let frame = validate_frame(&strip.rgba, strip.width, strip.height)?;
        viewports.push(Viewport {
            top: strip.top,
            frame,
        });
    }
    let stitched =
        stitch_with_fixed(&viewports, page_height, fixed_top).map_err(|error| error.to_string())?;
    let width = stitched.width();
    let height = stitched.height();
    Ok((stitched.into_pixels(), width, height))
}

/// Plans scroll offsets for capturing a full-page screenshot.
pub(crate) fn plan_full_page_scrolls(
    page_height: u32,
    viewport_height: u32,
    overlap: u32,
    max_frames: usize,
) -> Result<Vec<u32>, String> {
    plan_scrolls(page_height, viewport_height, overlap, max_frames)
        .map_err(|error| error.to_string())
}

/// Pure-Rust decoder for clean axis-aligned QR Code Model 2 symbols (versions 1..=10,
/// Numeric / Alphanumeric / Byte / ECI modes, all 4 EC levels, all 8 masks).
mod qr_decode {
    use mercury_capture::RgbaFrame;

    const ALPHANUMERIC: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

    /// (group1_blocks, group1_data_codewords, group2_blocks, group2_data_codewords)
    /// Indexed by `[version - 1][ec_index]` where `ec_index`: 0=L, 1=M, 2=Q, 3=H.
    const BLOCKS: [[(usize, usize, usize, usize); 4]; 10] = [
        [(1, 19, 0, 0), (1, 16, 0, 0), (1, 13, 0, 0), (1, 9, 0, 0)], // v1
        [(1, 34, 0, 0), (1, 28, 0, 0), (1, 22, 0, 0), (1, 16, 0, 0)], // v2
        [(1, 55, 0, 0), (1, 44, 0, 0), (2, 17, 0, 0), (2, 13, 0, 0)], // v3
        [(1, 80, 0, 0), (2, 32, 0, 0), (2, 24, 0, 0), (4, 9, 0, 0)], // v4
        [
            (1, 108, 0, 0),
            (2, 43, 0, 0),
            (2, 15, 2, 16),
            (2, 11, 2, 12),
        ], // v5
        [(2, 68, 0, 0), (4, 27, 0, 0), (4, 19, 0, 0), (4, 15, 0, 0)], // v6
        [(2, 78, 0, 0), (4, 31, 0, 0), (2, 14, 4, 15), (4, 13, 1, 14)], // v7
        [
            (2, 97, 0, 0),
            (2, 38, 2, 39),
            (4, 18, 2, 19),
            (4, 14, 2, 15),
        ], // v8
        [
            (2, 116, 0, 0),
            (3, 36, 2, 37),
            (4, 16, 4, 17),
            (4, 12, 4, 13),
        ], // v9
        [
            (2, 68, 2, 69),
            (4, 43, 1, 44),
            (6, 19, 2, 20),
            (6, 15, 2, 16),
        ], // v10
    ];

    pub(super) fn decode_axis_aligned(frame: &RgbaFrame) -> Option<String> {
        let width = frame.width() as usize;
        let height = frame.height() as usize;
        let pixels = frame.pixels();

        let is_dark_px = |x: usize, y: usize| -> bool {
            let i = (y * width + x) * 4;
            let luma = (u32::from(pixels[i]) * 77
                + u32::from(pixels[i + 1]) * 150
                + u32::from(pixels[i + 2]) * 29)
                >> 8;
            luma < 128
        };

        let mut min_x = width;
        let mut min_y = height;
        let mut max_x = 0_usize;
        let mut max_y = 0_usize;
        let mut any_dark = false;
        for y in 0..height {
            for x in 0..width {
                if is_dark_px(x, y) {
                    any_dark = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if !any_dark {
            return None;
        }
        let box_w = max_x - min_x + 1;
        let box_h = max_y - min_y + 1;
        if box_w != box_h || box_w < 21 {
            return None;
        }

        // Top-left finder's top edge is 7 consecutive dark modules.
        let mut finder_px = 0_usize;
        while min_x + finder_px <= max_x && is_dark_px(min_x + finder_px, min_y) {
            finder_px += 1;
        }
        if finder_px < 7 || !finder_px.is_multiple_of(7) {
            return None;
        }
        let scale = finder_px / 7;
        if !box_w.is_multiple_of(scale) {
            return None;
        }
        let n = box_w / scale;
        if !(21..=57).contains(&n) || !(n - 17).is_multiple_of(4) {
            return None;
        }
        let version = (n - 17) / 4;

        let mut grid = vec![false; n * n];
        for my in 0..n {
            let py = min_y + my * scale + scale / 2;
            for mx in 0..n {
                let px = min_x + mx * scale + scale / 2;
                grid[my * n + mx] = is_dark_px(px, py);
            }
        }

        // Verify all three finder patterns, timing patterns, and the dark module.
        for (fx, fy) in [(0, 0), (n - 7, 0), (0, n - 7)] {
            if !has_finder(&grid, n, fx, fy) {
                return None;
            }
        }
        if !grid[(n - 8) * n + 8] {
            return None;
        }
        for i in 8..(n - 8) {
            let expect = i % 2 == 0;
            if grid[6 * n + i] != expect || grid[i * n + 6] != expect {
                return None;
            }
        }

        let (ec_index, mask_id) = read_format_info(&grid, n)?;
        let raw_codewords = read_codewords(&grid, n, version, mask_id);
        let data_codewords = deinterleave_data(&raw_codewords, version, ec_index)?;
        decode_segments(&data_codewords, version)
    }

    fn has_finder(grid: &[bool], n: usize, left: usize, top: usize) -> bool {
        for dy in 0..7 {
            for dx in 0..7 {
                let expect = dx == 0
                    || dx == 6
                    || dy == 0
                    || dy == 6
                    || ((2..=4).contains(&dx) && (2..=4).contains(&dy));
                if grid[(top + dy) * n + (left + dx)] != expect {
                    return false;
                }
            }
        }
        true
    }

    fn format_bch(five_bits: u16) -> u16 {
        let mut value = five_bits << 10;
        for shift in (0..5).rev() {
            if value & (1 << (shift + 10)) != 0 {
                value ^= 0x537 << shift;
            }
        }
        ((five_bits << 10) | value) ^ 0x5412
    }

    fn decode_format_bits(raw: u16) -> Option<(usize, u8)> {
        let mut best: Option<(u32, u16)> = None;
        for candidate in 0..32_u16 {
            let distance = (raw ^ format_bch(candidate)).count_ones();
            if distance <= 3 && best.is_none_or(|(best_dist, _)| distance < best_dist) {
                best = Some((distance, candidate));
            }
        }
        let (_, five_bits) = best?;
        let ec_index = match (five_bits >> 3) & 0b11 {
            0b01 => 0, // L
            0b00 => 1, // M
            0b11 => 2, // Q
            0b10 => 3, // H
            _ => return None,
        };
        let mask_id = (five_bits & 0b111) as u8;
        Some((ec_index, mask_id))
    }

    fn read_format_info(grid: &[bool], n: usize) -> Option<(usize, u8)> {
        const PRIMARY: [(usize, usize); 15] = [
            (0, 8),
            (1, 8),
            (2, 8),
            (3, 8),
            (4, 8),
            (5, 8),
            (7, 8),
            (8, 8),
            (8, 7),
            (8, 5),
            (8, 4),
            (8, 3),
            (8, 2),
            (8, 1),
            (8, 0),
        ];
        let mut primary_raw = 0_u16;
        for (x, y) in PRIMARY {
            primary_raw = (primary_raw << 1) | u16::from(grid[y * n + x]);
        }
        if let Some(decoded) = decode_format_bits(primary_raw) {
            return Some(decoded);
        }
        let mut secondary_raw = 0_u16;
        for i in 0..7 {
            let y = n - 1 - i;
            secondary_raw = (secondary_raw << 1) | u16::from(grid[y * n + 8]);
        }
        for i in 0..8 {
            let x = n - 8 + i;
            secondary_raw = (secondary_raw << 1) | u16::from(grid[8 * n + x]);
        }
        decode_format_bits(secondary_raw)
    }

    fn alignment_centers(version: usize) -> &'static [usize] {
        match version {
            1 => &[],
            2 => &[6, 18],
            3 => &[6, 22],
            4 => &[6, 26],
            5 => &[6, 30],
            6 => &[6, 34],
            7 => &[6, 22, 38],
            8 => &[6, 24, 42],
            9 => &[6, 26, 46],
            10 => &[6, 28, 50],
            _ => &[],
        }
    }

    fn is_function_module(x: usize, y: usize, n: usize, version: usize) -> bool {
        if (x <= 8 && y <= 8) || (x >= n - 8 && y <= 8) || (x <= 8 && y >= n - 8) {
            return true;
        }
        if x == 6 || y == 6 {
            return true;
        }
        if version >= 7
            && ((x < 6 && y >= n - 11 && y < n - 8) || (y < 6 && x >= n - 11 && x < n - 8))
        {
            return true;
        }
        let centers = alignment_centers(version);
        if let Some(&last) = centers.last() {
            for &cx in centers {
                for &cy in centers {
                    if (cx == 6 && cy == 6) || (cx == 6 && cy == last) || (cx == last && cy == 6) {
                        continue;
                    }
                    if x.abs_diff(cx) <= 2 && y.abs_diff(cy) <= 2 {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn mask_bit(mask_id: u8, row: usize, col: usize) -> bool {
        match mask_id {
            0 => (row + col).is_multiple_of(2),
            1 => row.is_multiple_of(2),
            2 => col.is_multiple_of(3),
            3 => (row + col).is_multiple_of(3),
            4 => ((row / 2) + (col / 3)).is_multiple_of(2),
            5 => (row * col) % 2 + (row * col) % 3 == 0,
            6 => ((row * col) % 2 + (row * col) % 3).is_multiple_of(2),
            7 => (((row + col) % 2) + ((row * col) % 3)).is_multiple_of(2),
            _ => false,
        }
    }

    fn read_codewords(grid: &[bool], n: usize, version: usize, mask_id: u8) -> Vec<u8> {
        let mut out = Vec::new();
        let mut current = 0_u8;
        let mut bits = 0_u8;
        let mut col = n as isize - 1;
        let mut upward = true;
        while col > 0 {
            if col == 6 {
                col -= 1;
            }
            for step in 0..n {
                let row = if upward { n - 1 - step } else { step };
                for dx in 0..2 {
                    let x = (col - dx) as usize;
                    if is_function_module(x, row, n, version) {
                        continue;
                    }
                    let bit = grid[row * n + x] ^ mask_bit(mask_id, row, x);
                    current = (current << 1) | u8::from(bit);
                    bits += 1;
                    if bits == 8 {
                        out.push(current);
                        current = 0;
                        bits = 0;
                    }
                }
            }
            upward = !upward;
            col -= 2;
        }
        out
    }

    fn deinterleave_data(raw: &[u8], version: usize, ec_index: usize) -> Option<Vec<u8>> {
        let (c1, k1, c2, k2) = *BLOCKS.get(version.checked_sub(1)?)?.get(ec_index)?;
        let total_blocks = c1 + c2;
        let total_data = c1 * k1 + c2 * k2;
        if raw.len() < total_data {
            return None;
        }
        let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(total_blocks);
        for _ in 0..c1 {
            blocks.push(Vec::with_capacity(k1));
        }
        for _ in 0..c2 {
            blocks.push(Vec::with_capacity(k2));
        }
        let mut cursor = 0_usize;
        for _ in 0..k1 {
            for block in &mut blocks {
                block.push(*raw.get(cursor)?);
                cursor += 1;
            }
        }
        if c2 > 0 {
            for block in &mut blocks[c1..] {
                block.push(*raw.get(cursor)?);
                cursor += 1;
            }
        }
        let mut data = Vec::with_capacity(total_data);
        for block in blocks {
            data.extend_from_slice(&block);
        }
        Some(data)
    }

    struct BitReader<'a> {
        bytes: &'a [u8],
        bit_pos: usize,
    }

    impl<'a> BitReader<'a> {
        fn new(bytes: &'a [u8]) -> Self {
            Self { bytes, bit_pos: 0 }
        }

        fn remaining(&self) -> usize {
            (self.bytes.len() * 8).saturating_sub(self.bit_pos)
        }

        fn read(&mut self, count: usize) -> Option<u32> {
            if count > self.remaining() || count > 32 {
                return None;
            }
            let mut value = 0_u32;
            for _ in 0..count {
                let byte = self.bytes[self.bit_pos / 8];
                let shift = 7 - (self.bit_pos % 8);
                value = (value << 1) | u32::from((byte >> shift) & 1);
                self.bit_pos += 1;
            }
            Some(value)
        }
    }

    fn decode_segments(data: &[u8], version: usize) -> Option<String> {
        let mut reader = BitReader::new(data);
        let mut bytes = Vec::new();
        while reader.remaining() >= 4 {
            let mode = reader.read(4)?;
            match mode {
                0b0000 => break, // Terminator
                0b0001 => {
                    // Numeric
                    let count_bits = if version <= 9 { 10 } else { 12 };
                    let mut remaining = reader.read(count_bits)? as usize;
                    while remaining >= 3 {
                        let group = reader.read(10)?;
                        if group >= 1000 {
                            return None;
                        }
                        bytes.push(b'0' + (group / 100) as u8);
                        bytes.push(b'0' + ((group / 10) % 10) as u8);
                        bytes.push(b'0' + (group % 10) as u8);
                        remaining -= 3;
                    }
                    if remaining == 2 {
                        let group = reader.read(7)?;
                        if group >= 100 {
                            return None;
                        }
                        bytes.push(b'0' + (group / 10) as u8);
                        bytes.push(b'0' + (group % 10) as u8);
                    } else if remaining == 1 {
                        let group = reader.read(4)?;
                        if group >= 10 {
                            return None;
                        }
                        bytes.push(b'0' + group as u8);
                    }
                }
                0b0010 => {
                    // Alphanumeric
                    let count_bits = if version <= 9 { 9 } else { 11 };
                    let mut remaining = reader.read(count_bits)? as usize;
                    while remaining >= 2 {
                        let pair = reader.read(11)? as usize;
                        let hi = *ALPHANUMERIC.get(pair / 45)?;
                        let lo = *ALPHANUMERIC.get(pair % 45)?;
                        bytes.push(hi);
                        bytes.push(lo);
                        remaining -= 2;
                    }
                    if remaining == 1 {
                        let single = reader.read(6)? as usize;
                        bytes.push(*ALPHANUMERIC.get(single)?);
                    }
                }
                0b0100 => {
                    // Byte
                    let count_bits = if version <= 9 { 8 } else { 16 };
                    let count = reader.read(count_bits)? as usize;
                    for _ in 0..count {
                        bytes.push(reader.read(8)? as u8);
                    }
                }
                0b0111 => {
                    // ECI assignment header
                    let first = reader.read(8)?;
                    if first & 0x80 != 0 {
                        if first & 0x40 == 0 {
                            reader.read(8)?;
                        } else {
                            reader.read(16)?;
                        }
                    }
                }
                _ => return None,
            }
        }
        if bytes.is_empty() {
            return None;
        }
        String::from_utf8(bytes).ok()
    }
}

#[cfg(test)]
mod tests {
    use mercury_capture::{FakeRecognizer, MemoryPasteboard, RecordingExport, TextBlock};

    use super::*;

    fn solid_rgba(width: u32, height: u32, colour: [u8; 4]) -> Vec<u8> {
        colour.repeat(width as usize * height as usize)
    }

    #[test]
    fn encodes_and_saves_png_and_round_trips_pixels() {
        let pixels = vec![
            255, 0, 0, 255, // red
            0, 255, 0, 255, // green
            0, 0, 255, 255, // blue
            255, 255, 255, 255, // white
        ];
        let png = encode_png(&pixels, 2, 2).expect("encodes 2x2 PNG");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(&png))
            .expect("decodes PNG header");
        let decoded = image::DynamicImage::from_decoder(decoder)
            .expect("decodes PNG")
            .into_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (2, 2));
        assert_eq!(decoded.into_raw(), pixels);

        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("shot.png");
        save_png_to_path(&pixels, 2, 2, &path).expect("writes PNG");
        assert_eq!(std::fs::read(&path).expect("reads saved PNG"), png);

        let recording = RecordingExport::new();
        save_png_with(&pixels, 2, 2, &path, &recording).expect("records export");
        assert_eq!(recording.written().len(), 1);
        assert_eq!(recording.written()[0].width, 2);
        assert_eq!(recording.written()[0].height, 2);
    }

    #[test]
    fn rejects_invalid_dimensions_and_buffer_lengths() {
        assert!(encode_png(&[], 0, 1).is_err());
        assert!(encode_png(&[], 1, 0).is_err());
        assert!(encode_png(&[0; 12], 2, 2).is_err());
        assert!(encode_png(&[], mercury_capture::MAX_DIMENSION + 1, 1).is_err());

        let dir = tempfile::tempdir().expect("temp dir");
        assert!(save_png_to_path(&[0; 3], 1, 1, &dir.path().join("bad.png")).is_err());
        assert!(copy_image_to_clipboard(&[0; 3], 1, 1).is_err());
        assert!(recognize_text(&[0; 3], 1, 1).is_err());
        assert!(scan_qr_codes(&[0; 3], 1, 1).is_empty());
    }

    #[test]
    fn copies_image_through_capture_pasteboard() {
        let pasteboard = MemoryPasteboard::new();
        let pixels = solid_rgba(3, 2, [10, 20, 30, 255]);
        copy_image_with(&pixels, 3, 2, &pasteboard).expect("writes to memory pasteboard");
        let stored = pasteboard.image().expect("image stored");
        assert_eq!((stored.width(), stored.height()), (3, 2));
        assert_eq!(stored.pixels(), pixels.as_slice());
    }

    #[test]
    fn qr_encode_and_scan_round_trip() {
        for sample in [
            "https://mercury.browser/reading",
            "HELLO WORLD 123",
            "9876543210",
            "https://example.org/docs/path?a=1&b=two#top",
        ] {
            let (rgba, width, height) = encode_qr_rgba(sample, 3, 4).expect("encodes QR");
            let found = scan_qr_codes(&rgba, width, height);
            assert_eq!(found, vec![sample.to_owned()], "sample: {sample}");
        }

        let png = encode_qr_png("https://mercury.browser/", 2, 4).expect("encodes QR PNG");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        // Plain image contains no QR code.
        let blank = solid_rgba(40, 40, [255, 255, 255, 255]);
        assert!(scan_qr_codes(&blank, 40, 40).is_empty());
    }

    #[test]
    fn stitches_overlapping_viewport_strips_keeping_earlier_pixels() {
        let first = CapturedStrip {
            top: 0,
            width: 2,
            height: 3,
            rgba: solid_rgba(2, 3, [10, 20, 30, 255]),
        };
        let second = CapturedStrip {
            top: 2,
            width: 2,
            height: 3,
            rgba: solid_rgba(2, 3, [200, 210, 220, 255]),
        };

        let (pixels, width, height) = stitch_frames(&[first, second]).expect("stitches");
        assert_eq!((width, height), (2, 5));
        // Row 2 overlapped: earlier strip wins.
        assert_eq!(&pixels[2 * 8..3 * 8], &[10, 20, 30, 255, 10, 20, 30, 255]);
        // Row 3 comes from the second strip.
        assert_eq!(
            &pixels[3 * 8..4 * 8],
            &[200, 210, 220, 255, 200, 210, 220, 255]
        );

        // Empty list and mismatched widths fail.
        assert!(stitch_frames(&[]).is_err());
        let bad_width = CapturedStrip {
            top: 0,
            width: 3,
            height: 1,
            rgba: solid_rgba(3, 1, [0, 0, 0, 255]),
        };
        let other = CapturedStrip {
            top: 1,
            width: 2,
            height: 1,
            rgba: solid_rgba(2, 1, [0, 0, 0, 255]),
        };
        assert!(stitch_frames(&[bad_width, other]).is_err());

        // Scroll planner delegates to mercury_capture::plan_scrolls.
        let offsets = plan_full_page_scrolls(250, 100, 20, 10).expect("plans scrolls");
        assert_eq!(offsets, vec![0, 80, 150]);
    }

    #[test]
    fn recognizes_text_in_reading_order_and_reports_unavailable_without_backend() {
        set_text_recognizer(None);
        let pixels = solid_rgba(50, 50, [255, 255, 255, 255]);
        let err = recognize_text(&pixels, 50, 50).expect_err("unavailable without backend");
        assert!(err.contains("not available"));

        let fake = FakeRecognizer::new();
        fake.returning(vec![
            TextBlock {
                text: "Second line".to_owned(),
                confidence: 0.95,
                bounds: Some(PixelRect::new(0, 25, 20, 10)),
            },
            TextBlock {
                text: "First line".to_owned(),
                confidence: 0.98,
                bounds: Some(PixelRect::new(0, 5, 20, 10)),
            },
        ]);
        let text = recognize_text_with(&pixels, 50, 50, &fake).expect("recognizes via fake");
        assert_eq!(text, "First line\nSecond line");

        // Also test via thread-local installed recognizer.
        let installed = FakeRecognizer::new();
        installed.returning(vec![TextBlock {
            text: "Hello Mercury".to_owned(),
            confidence: 0.99,
            bounds: Some(PixelRect::new(2, 2, 10, 8)),
        }]);
        set_text_recognizer(Some(Box::new(installed)));
        assert_eq!(
            recognize_text(&pixels, 50, 50).expect("uses installed recognizer"),
            "Hello Mercury"
        );
        set_text_recognizer(None);
    }
}
