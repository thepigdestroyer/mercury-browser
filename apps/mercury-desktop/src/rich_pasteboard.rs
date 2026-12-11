// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The rich half of the system clipboard (txt-2 T11a): which types a read wants, and the
//! conversions between the pasteboard's image types and PNG.
//!
//! The engine and the pages speak `image/png`; `arboard` speaks decoded RGBA. A decode is
//! refused before it allocates when the PNG's header claims more than the engine's own cap
//! (`MAX_RAW_IMAGE_PIXELS`, 16 Mpixel), so a decompression bomb costs nothing.

use talaria_core::{PasteboardImage, mime_essence};

/// The most pixels an image from the clipboard may have, the same cap the engine applies to
/// images a page copies (`servo_embedder_traits::mercury::clipboard::MAX_RAW_IMAGE_PIXELS`).
pub(crate) const MAX_RAW_IMAGE_PIXELS: u64 = 16 * 1024 * 1024;

/// Whether a read for `mimes` wants `mime`; an empty list asks for every type.
pub(crate) fn wanted(mimes: &[String], mime: &str) -> bool {
    mimes.is_empty()
        || mimes
            .iter()
            .any(|wanted| mime_essence(wanted).eq_ignore_ascii_case(mime))
}

/// The RGBA pixels of a PNG, or `None` when it is not a PNG, is over the pixel cap, or does not
/// decode. The dimensions are read from the header first, so an oversized image is refused
/// before any pixel buffer is allocated.
pub(crate) fn png_to_rgba(png: &[u8]) -> Option<PasteboardImage> {
    use image::ImageDecoder as _;
    let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(png)).ok()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_RAW_IMAGE_PIXELS {
        return None;
    }
    let pixels = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .into_rgba8();
    Some(PasteboardImage {
        width,
        height,
        rgba: pixels.into_raw(),
    })
}

/// The PNG encoding of RGBA pixels, for writes back to the system clipboard.
pub(crate) fn rgba_to_png(image: &PasteboardImage) -> Option<Vec<u8>> {
    use image::ImageEncoder as _;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &image.rgba,
            image.width,
            image.height,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_by_two() -> PasteboardImage {
        // Red, green, blue, white.
        PasteboardImage {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        }
    }

    #[test]
    fn png_round_trip_keeps_pixels() {
        let image = two_by_two();
        let png = rgba_to_png(&image).expect("the image encodes");
        let decoded = png_to_rgba(&png).expect("the PNG decodes");
        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.height, 2);
        assert_eq!(decoded.rgba, image.rgba);
    }

    #[test]
    fn png_decode_refuses_a_bomb() {
        // A real 2x2 PNG with its IHDR dimensions rewritten to 20,000 x 20,000 and the chunk
        // CRC fixed up: the header alone must be enough to refuse it.
        let mut png = rgba_to_png(&two_by_two()).expect("the image encodes");
        png[16..20].copy_from_slice(&20_000u32.to_be_bytes());
        png[20..24].copy_from_slice(&20_000u32.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(png_to_rgba(&png), None);
    }

    #[test]
    fn png_decode_refuses_garbage() {
        assert_eq!(png_to_rgba(b"not a png"), None);
    }

    #[test]
    fn wanted_empty_means_all() {
        assert!(wanted(&[], "text/html"));
        assert!(wanted(&[], "image/png"));
        let mimes = vec![
            "text/plain;charset=utf-8".to_owned(),
            "image/png".to_owned(),
        ];
        assert!(wanted(&mimes, "text/plain"));
        assert!(wanted(&mimes, "image/png"));
        assert!(!wanted(&mimes, "text/html"));
    }

    /// CRC-32 (the PNG chunk checksum).
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
}
