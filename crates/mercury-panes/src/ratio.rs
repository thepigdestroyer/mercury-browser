// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The share of a split that its first pane gets, in permille.

/// The smallest share a pane may get, in permille (15%).
pub const MIN_RATIO: u16 = 150;
/// The largest share, in permille (85%).
pub const MAX_RATIO: u16 = 850;

/// The share of a split that its first pane gets, kept in `MIN_RATIO..=MAX_RATIO`.
///
/// Permille rather than `f32` so that the stored session value, the divider maths and the
/// tests agree exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ratio(u16);

impl Ratio {
    pub const MIN: Ratio = Ratio(MIN_RATIO);
    pub const MAX: Ratio = Ratio(MAX_RATIO);
    pub const HALF: Ratio = Ratio(500);

    /// The ratio nearest to `permille` that a split may have.
    pub fn new(permille: u16) -> Self {
        Self(permille.clamp(MIN_RATIO, MAX_RATIO))
    }

    /// From a 0.0 to 1.0 share; not a number reads as half.
    pub fn from_fraction(fraction: f32) -> Self {
        if fraction.is_nan() {
            return Self::HALF;
        }
        let permille = (fraction * 1000.0).round();
        if permille <= f32::from(MIN_RATIO) {
            Self::MIN
        } else if permille >= f32::from(MAX_RATIO) {
            Self::MAX
        } else {
            Self(permille as u16)
        }
    }

    pub fn permille(self) -> u16 {
        self.0
    }

    pub fn fraction(self) -> f32 {
        f32::from(self.0) / 1000.0
    }

    /// This ratio moved by `delta` permille, clamped into the allowed range.
    pub fn adjusted(self, delta: i32) -> Self {
        let moved = i32::from(self.0).saturating_add(delta);
        Self(moved.clamp(i32::from(MIN_RATIO), i32::from(MAX_RATIO)) as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_ratio_is_clamped_into_the_allowed_range() {
        assert_eq!(Ratio::new(0), Ratio::MIN);
        assert_eq!(Ratio::new(1000), Ratio::MAX);
        assert_eq!(Ratio::new(500).permille(), 500);
    }

    #[test]
    fn a_ratio_from_a_fraction_rounds_and_clamps() {
        assert_eq!(Ratio::from_fraction(0.333).permille(), 333);
        assert_eq!(Ratio::from_fraction(-1.0), Ratio::MIN);
        assert_eq!(Ratio::from_fraction(2.0), Ratio::MAX);
        assert_eq!(Ratio::from_fraction(f32::NAN), Ratio::HALF);
    }

    #[test]
    fn adjusting_a_ratio_stops_at_the_ends() {
        assert_eq!(Ratio::HALF.adjusted(100).permille(), 600);
        assert_eq!(Ratio::MAX.adjusted(100), Ratio::MAX);
        assert_eq!(Ratio::MIN.adjusted(-100), Ratio::MIN);
        assert_eq!(Ratio::HALF.adjusted(-600), Ratio::MIN);
        assert_eq!(Ratio::HALF.adjusted(i32::MAX), Ratio::MAX);
    }

    #[test]
    fn a_ratio_reads_back_as_its_fraction() {
        assert_eq!(Ratio::new(250).fraction(), 0.25);
    }
}
