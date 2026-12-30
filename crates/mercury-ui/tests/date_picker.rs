// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The date and time picker's pure model (txt-2 T11b).

use mercury_ui::date_picker::{
    DateTime, NavKey, PickerKind, format_value, iso_week, month_grid, navigate, parse_value,
};

fn date(year: i32, month: u32, day: u32) -> DateTime {
    DateTime {
        year,
        month,
        day,
        ..DateTime::default()
    }
}

#[test]
fn month_grid_of_november_2026_starts_on_sunday_the_1st() {
    let grid = month_grid(2026, 11, None, None);
    assert_eq!(grid.len(), 42);
    // 2026-11-01 is a Sunday, so the Sunday-first grid starts on it.
    assert_eq!(grid[0].date, date(2026, 11, 1));
    assert!(grid[0].in_month);
    // November has 30 days: index 29 is the 30th, index 30 is December's 1st.
    assert_eq!(grid[29].date, date(2026, 11, 30));
    assert!(grid[29].in_month);
    assert_eq!(grid[30].date, date(2026, 12, 1));
    assert!(!grid[30].in_month);
}

#[test]
fn format_and_parse_round_trip_for_all_five_kinds() {
    let moment = DateTime {
        year: 2026,
        month: 11,
        day: 22,
        hour: 13,
        minute: 45,
    };
    for (kind, expected) in [
        (PickerKind::Date, "2026-11-22"),
        (PickerKind::Time, "13:45"),
        (PickerKind::Month, "2026-11"),
        (PickerKind::Week, "2026-W47"),
        (PickerKind::DatetimeLocal, "2026-11-22T13:45"),
    ] {
        let formatted = format_value(kind, moment);
        assert_eq!(formatted, expected, "{kind:?}");
        let parsed = parse_value(kind, &formatted).expect("the formatted value parses");
        // The week value parses to its Monday, the 16th.
        if kind == PickerKind::Week {
            assert_eq!(parsed, date(2026, 11, 16));
        } else if kind == PickerKind::DatetimeLocal {
            assert_eq!(parsed, moment, "{kind:?}");
        } else if kind == PickerKind::Time {
            assert_eq!((parsed.hour, parsed.minute), (moment.hour, moment.minute));
        }
        // The date-only kinds drop the time, so the round trip is checked on the formatted value.
        assert_eq!(format_value(kind, parsed), formatted, "{kind:?}");
    }
}

#[test]
fn min_and_max_disable_days() {
    let grid = month_grid(2026, 11, Some(date(2026, 11, 10)), Some(date(2026, 11, 20)));
    let disabled = |day: u32| {
        grid.iter()
            .find(|cell| cell.in_month && cell.date.day == day)
            .expect("the day is in the grid")
            .disabled
    };
    assert!(disabled(9));
    assert!(!disabled(10));
    assert!(!disabled(20));
    assert!(disabled(21));
    // The days outside November are disabled too (they are outside the range whatever they are).
    assert!(
        grid.iter()
            .filter(|cell| !cell.in_month)
            .all(|cell| cell.disabled)
    );
}

#[test]
fn week_value_is_iso_8601() {
    assert_eq!(iso_week(date(2026, 11, 16)), 47);
    assert_eq!(
        format_value(PickerKind::Week, date(2026, 11, 16)),
        "2026-W47"
    );
    // A week straddling the new year keeps the ISO year: 2026-12-31 is in week 53 of 2026.
    assert_eq!(iso_week(date(2026, 12, 31)), 53);
    // 2027-01-01 belongs to that same ISO week 53 of year 2026.
    assert_eq!(iso_week(date(2027, 1, 1)), 53);
}

#[test]
fn invalid_values_parse_to_none() {
    for (kind, value) in [
        (PickerKind::Date, "2026-02-30"),
        (PickerKind::Date, "2026-13-01"),
        (PickerKind::Date, "2026-11"),
        (PickerKind::Time, "25:00"),
        (PickerKind::Time, "13:60"),
        (PickerKind::Month, "2026-00"),
        (PickerKind::Week, "2026-W54"),
        (PickerKind::DatetimeLocal, "2026-11-22 13:45"),
        (PickerKind::Date, "garbage"),
    ] {
        assert_eq!(parse_value(kind, value), None, "{kind:?} {value}");
    }
}

#[test]
fn keyboard_navigation_moves_by_day_week_month() {
    let start = date(2026, 11, 22);
    assert_eq!(
        navigate(PickerKind::Date, start, NavKey::Right),
        date(2026, 11, 23)
    );
    assert_eq!(
        navigate(PickerKind::Date, start, NavKey::Left),
        date(2026, 11, 21)
    );
    assert_eq!(
        navigate(PickerKind::Date, start, NavKey::Up),
        date(2026, 11, 15)
    );
    assert_eq!(
        navigate(PickerKind::Date, start, NavKey::Down),
        date(2026, 11, 29)
    );
    // PageUp and PageDown keep the day of the month.
    assert_eq!(
        navigate(PickerKind::Date, start, NavKey::PageDown),
        date(2026, 12, 22)
    );
    assert_eq!(
        navigate(PickerKind::Date, start, NavKey::PageUp),
        date(2026, 10, 22)
    );
    assert_eq!(
        navigate(PickerKind::Date, date(2027, 3, 1), NavKey::PageUp),
        date(2027, 2, 1)
    );
    // A day the other month does not have becomes its last day.
    assert_eq!(
        navigate(PickerKind::Date, date(2027, 1, 31), NavKey::PageDown),
        date(2027, 2, 28)
    );
    assert_eq!(
        navigate(PickerKind::Date, date(2026, 12, 31), NavKey::PageDown),
        date(2027, 1, 31)
    );
    // The time kind moves by minutes and hours, and wraps at midnight.
    let time = DateTime {
        hour: 23,
        minute: 59,
        ..DateTime::default()
    };
    assert_eq!(
        navigate(PickerKind::Time, time, NavKey::Up),
        DateTime {
            hour: 0,
            minute: 0,
            ..DateTime::default()
        }
    );
}
