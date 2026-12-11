// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! One font for every pixel test, so a rendered number is the same on every platform.
//!
//! The font is Inter (OFL-1.1-RFN; `LICENSES/OFL-1.1.txt`), the same font Slint itself bundles
//! as a last-resort fallback. Slint reads `SLINT_DEFAULT_FONT` when it builds its font
//! collection: that font becomes the primary family and the first fallback for every script,
//! so text metrics no longer depend on the fonts installed on the machine.

use std::sync::Once;

/// Pins the font for this process. Call it before the Slint platform is created.
pub fn pin() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: every test that creates a Slint platform calls this before it does, and the
        // `Once` makes the write finish before any of them reads the variable (the font
        // collection is built after `pin` returns).
        unsafe {
            std::env::set_var(
                "SLINT_DEFAULT_FONT",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fonts/Inter-VariableFont.ttf"
                ),
            );
        }
    });
}
