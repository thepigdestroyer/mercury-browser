// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The paper a print uses when the user has not chosen one: taken from the region of the
//! system locale (`PaperSize::for_region` maps US, CA, MX and the other Letter regions to
//! Letter, everything else to A4). The desktop reads the region once, at start-up.

use mercury_print::paper::MarginPreset;
use mercury_print::paper::{Orientation, PaperSize};
use mercury_print::setup::PageSetup;

/// The setup a fresh print starts from, for a locale region such as "US" or "DE" ("" or an
/// unknown region gives A4).
pub fn default_setup(region: &str) -> PageSetup {
    PageSetup {
        paper: PaperSize::for_region(region),
        orientation: Orientation::Portrait,
        margins: MarginPreset::Default,
        scale_percent: 100,
    }
}

/// The region of a POSIX locale string: "en_US.UTF-8" and "de_DE" give "US" and "DE"; anything
/// without a country ("C", "en", "") gives "" (A4). A stop-gap until the app reads the system
/// locale properly (`sdd/deferred-hands-on.md` H10 covers the paper default).
pub fn region_from_locale(locale: &str) -> &str {
    let locale = locale.split(['.', '@']).next().unwrap_or("");
    match locale.split_once('_') {
        Some((_, region)) if region.len() == 2 => region,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_us_region_defaults_to_letter_and_a_german_one_to_a4() {
        assert_eq!(default_setup("US").paper, PaperSize::Letter);
        assert_eq!(default_setup("us").paper, PaperSize::Letter);
        assert_eq!(default_setup("DE").paper, PaperSize::A4);
        assert_eq!(default_setup("").paper, PaperSize::A4);
    }

    #[test]
    fn only_the_paper_changes() {
        let setup = default_setup("US");
        assert_eq!(setup.orientation, Orientation::Portrait);
        assert_eq!(setup.margins, MarginPreset::Default);
        assert_eq!(setup.scale_percent, 100);
    }

    #[test]
    fn the_region_comes_from_the_locale() {
        assert_eq!(region_from_locale("en_US.UTF-8"), "US");
        assert_eq!(region_from_locale("de_DE"), "DE");
        assert_eq!(region_from_locale("en_GB.UTF-8"), "GB");
        assert_eq!(region_from_locale("C"), "");
        assert_eq!(region_from_locale("en"), "");
        assert_eq!(region_from_locale(""), "");
        assert_eq!(region_from_locale("en_US@calendar=gregorian"), "US");
    }
}
