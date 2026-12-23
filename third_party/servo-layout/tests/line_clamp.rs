/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: tests of the pure part of `line-clamp` (lane lay-2, item ED8).
//!
//! `line_clamp.rs` has nothing in it but the standard library, so this test includes the file
//! itself with `#[path]` instead of reaching it through the crate.

#[allow(dead_code)]
#[path = "../line_clamp.rs"]
mod line_clamp;

mod line_clamp_tests {
    use super::line_clamp::{ClampMarker, LineClamp};

    #[test]
    fn a_clamp_of_two_keeps_two_lines_and_no_more() {
        let clamp = LineClamp::new(2, ClampMarker::Ellipsis).unwrap();

        assert!(clamp.allows_another_line(0));
        assert!(clamp.allows_another_line(1));
        assert!(!clamp.allows_another_line(2));
        assert!(!clamp.allows_another_line(3));
    }

    #[test]
    fn the_last_line_is_the_one_that_fills_the_clamp() {
        let clamp = LineClamp::new(2, ClampMarker::Ellipsis).unwrap();

        assert!(!clamp.is_last_line(0));
        assert!(clamp.is_last_line(1));
        // Nothing after the last line is "the last line" again.
        assert!(!clamp.is_last_line(2));
    }

    #[test]
    fn a_clamp_of_one_makes_the_first_line_the_last() {
        let clamp = LineClamp::new(1, ClampMarker::Ellipsis).unwrap();

        assert!(clamp.is_last_line(0));
        assert!(!clamp.allows_another_line(1));
    }

    #[test]
    fn a_clamp_of_zero_is_no_clamp() {
        assert_eq!(LineClamp::new(0, ClampMarker::Ellipsis), None);
    }

    #[test]
    fn the_marker_is_kept_exactly() {
        let string = LineClamp::new(3, ClampMarker::String("…more".to_owned())).unwrap();
        assert_eq!(string.marker(), &ClampMarker::String("…more".to_owned()));

        let none = LineClamp::new(3, ClampMarker::None).unwrap();
        assert_eq!(none.marker(), &ClampMarker::None);

        let ellipsis = LineClamp::new(3, ClampMarker::Ellipsis).unwrap();
        assert_eq!(ellipsis.marker(), &ClampMarker::Ellipsis);
    }

    #[test]
    fn the_maximum_is_the_one_given() {
        assert_eq!(LineClamp::new(7, ClampMarker::None).unwrap().max_lines(), 7);
    }
}
