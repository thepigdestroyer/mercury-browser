// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! QR codes (MD24): the page address as a matrix, ready to render or export.
//!
//! The encoding is the `qrcode` crate's; this module owns the matrix type so the rest of the
//! browser never names that crate. The desktop side renders the matrix (Slint) or hands it to the
//! exporter; nothing here draws a window.

use std::fmt;

use qrcode::{Color, EcLevel, QrCode};

use crate::frame::MAX_DIMENSION;

/// How much of a QR code may be damaged and still read. More correction makes the code denser
/// for the same text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QrCorrection {
    /// About 7% recoverable.
    Low,
    /// About 15% recoverable; the default, what most readers expect.
    #[default]
    Medium,
    /// About 25% recoverable.
    Quartile,
    /// About 30% recoverable: the best choice for a code shown on a screen or printed small.
    High,
}

impl QrCorrection {
    const fn ec_level(self) -> EcLevel {
        match self {
            Self::Low => EcLevel::L,
            Self::Medium => EcLevel::M,
            Self::Quartile => EcLevel::Q,
            Self::High => EcLevel::H,
        }
    }
}

/// Why a QR code cannot be made or drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrError {
    /// There is nothing to encode.
    EmptyText,
    /// The text does not fit in the largest QR code (about 3 KB at the lowest correction).
    TooLong,
    /// The encoder refused the text for another reason (unsupported characters).
    Unsupported,
    /// A scale of zero would draw nothing.
    ZeroScale,
    /// The picture would be larger than [`MAX_DIMENSION`] on a side.
    TooLarge { width: u32, height: u32 },
}

impl fmt::Display for QrError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyText => formatter.write_str("there is no text to put in the QR code"),
            Self::TooLong => formatter.write_str("the text is too long for a QR code"),
            Self::Unsupported => formatter.write_str("the text cannot be encoded as a QR code"),
            Self::ZeroScale => formatter.write_str("a QR code cannot be drawn at scale 0"),
            Self::TooLarge { width, height } => write!(
                formatter,
                "a {width}x{height} QR picture is larger than {MAX_DIMENSION} on a side"
            ),
        }
    }
}

impl std::error::Error for QrError {}

/// A QR code as a square matrix of modules, dark or light.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    width: u32,
    /// Row by row, `width * width` entries: true is dark.
    dark: Vec<bool>,
}

impl QrMatrix {
    /// The QR code of `text` at the default ([`QrCorrection::Medium`]) correction, sized to the
    /// smallest version that fits.
    pub fn encode(text: &str) -> Result<Self, QrError> {
        Self::encode_with(text, QrCorrection::default())
    }

    /// The QR code of `text` at `correction`.
    pub fn encode_with(text: &str, correction: QrCorrection) -> Result<Self, QrError> {
        if text.is_empty() {
            return Err(QrError::EmptyText);
        }
        let code = QrCode::with_error_correction_level(text.as_bytes(), correction.ec_level())
            .map_err(|error| match error {
                qrcode::types::QrError::DataTooLong => QrError::TooLong,
                _ => QrError::Unsupported,
            })?;
        let width = u32::try_from(code.width()).map_err(|_| QrError::Unsupported)?;
        let dark = code
            .to_colors()
            .into_iter()
            .map(|color| color == Color::Dark)
            .collect();
        Ok(Self { width, dark })
    }

    /// The number of modules on a side (a QR code is `4 * version + 17`).
    pub fn width(&self) -> u32 {
        self.width
    }

    /// True if the module at column `x`, row `y` is dark. Outside the matrix: light.
    pub fn is_dark(&self, x: u32, y: u32) -> bool {
        if x >= self.width || y >= self.width {
            return false;
        }
        self.dark[y as usize * self.width as usize + x as usize]
    }

    /// The side of the grey picture [`Self::to_gray`] makes: the matrix, a quiet zone of
    /// `quiet_zone` modules on every side, each module `scale` pixels.
    pub fn side_with(&self, quiet_zone: u32, scale: u32) -> u32 {
        self.width
            .saturating_add(quiet_zone.saturating_mul(2))
            .saturating_mul(scale)
    }

    /// The code as an 8-bit grey picture (0 dark, 255 light), one module `scale` pixels,
    /// surrounded by a `quiet_zone`-module light border. Readers need the quiet zone (at least
    /// four modules is the usual minimum).
    pub fn to_gray(&self, scale: u32, quiet_zone: u32) -> Result<Vec<u8>, QrError> {
        if scale == 0 {
            return Err(QrError::ZeroScale);
        }
        let side = self.side_with(quiet_zone, scale);
        if side > MAX_DIMENSION {
            return Err(QrError::TooLarge {
                width: side,
                height: side,
            });
        }
        let side = side as usize;
        let mut gray = vec![255_u8; side * side];
        let origin = quiet_zone as usize * scale as usize;
        for y in 0..self.width {
            for x in 0..self.width {
                if !self.is_dark(x, y) {
                    continue;
                }
                for pixel_y in 0..scale as usize {
                    let row = origin + y as usize * scale as usize + pixel_y;
                    let start = row * side + origin + x as usize * scale as usize;
                    for pixel_x in 0..scale as usize {
                        gray[start + pixel_x] = 0;
                    }
                }
            }
        }
        Ok(gray)
    }
}
