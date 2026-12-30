// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The date and time picker's pure model (txt-2 T11b): the month grid, the values in the HTML
//! format of the five picker kinds, week numbers, min/max and keyboard navigation.
//!
//! The engine sends and accepts the HTML value formats (spec D9): `2026-11-22`, `13:45`,
//! `2026-11`, `2026-W47`, `2026-11-22T13:45`. Nothing here parses a date on the shell side of a
//! clipboard request; this is the picker popover's own model, and its answers go back to the
//! engine, which sanitises them again.

use std::fmt::Write as _;

/// The five kinds of `<input>` the picker serves (a local mirror of the engine's `DateTimeKind`,
/// so this crate stays engine-free).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    Date,
    Time,
    Month,
    Week,
    DatetimeLocal,
}

/// The popover's width in logical pixels.
pub const POPUP_WIDTH: f32 = 280.0;

/// The popover's height in logical pixels: what `ui/controls/date-picker.slint` needs for `kind`.
pub const fn popup_height(kind: PickerKind) -> f32 {
    match kind {
        PickerKind::Date | PickerKind::Week => 314.0,
        PickerKind::Month => 252.0,
        PickerKind::Time => 104.0,
        PickerKind::DatetimeLocal => 350.0,
    }
}

/// A civil date and time, as the picker edits it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

/// A day cell of the month grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridDay {
    pub date: DateTime,
    /// The day belongs to the shown month (the leading and trailing cells do not).
    pub in_month: bool,
    /// Outside the input's `min`/`max`.
    pub disabled: bool,
    /// The ISO-8601 week number of the day's Monday.
    pub week: u32,
}

/// The keys the popover moves with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 30,
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days since 1970-01-01 (Howard Hinnant's civil-date arithmetic, written out here).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = month as i64;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let day_of_era =
        year_of_era as i64 * 365 + year_of_era as i64 / 4 - year_of_era as i64 / 100 + day_of_year;
    era as i64 * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_part + 2) / 5 + 1) as u32;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year } as i32, month, day)
}

fn add_days(date: DateTime, days: i64) -> DateTime {
    let (year, month, day) =
        civil_from_days(days_from_civil(date.year, date.month, date.day) + days);
    DateTime {
        year,
        month,
        day,
        ..date
    }
}

/// The day of the week, 0 = Sunday.
fn weekday(date: DateTime) -> u32 {
    // 1970-01-01 was a Thursday (4).
    (days_from_civil(date.year, date.month, date.day) + 4).rem_euclid(7) as u32
}

/// The ISO-8601 week number of `date`'s week (weeks start on Monday; week 1 holds January 4th).
pub fn iso_week(date: DateTime) -> u32 {
    iso_year_week(date).1
}

/// The ISO-8601 year and week of `date`: at the year's ends the ISO year differs from `date.year`
/// (2027-01-01 is 2026-W53).
pub fn iso_year_week(date: DateTime) -> (i32, u32) {
    let day_of_year =
        days_from_civil(date.year, date.month, date.day) - days_from_civil(date.year, 1, 1) + 1;
    let weekday_monday = ((weekday(date) + 6) % 7) as i64 + 1; // 1 = Monday
    let week = (day_of_year - weekday_monday + 10) / 7;
    if week < 1 {
        (date.year - 1, weeks_in_year(date.year - 1) as u32)
    } else if week > weeks_in_year(date.year) {
        (date.year + 1, 1)
    } else {
        (date.year, week as u32)
    }
}

/// 52 or 53: a year has 53 ISO weeks when its January 1st is a Thursday, or a Wednesday of a
/// leap year.
fn weeks_in_year(year: i32) -> i64 {
    let jan1 = weekday(DateTime {
        year,
        month: 1,
        day: 1,
        ..DateTime::default()
    });
    if jan1 == 4 || (jan1 == 3 && is_leap_year(year)) {
        53
    } else {
        52
    }
}

/// Parses an HTML-format value of `kind`; `None` for an invalid or out-of-shape value.
pub fn parse_value(kind: PickerKind, value: &str) -> Option<DateTime> {
    let mut date = DateTime::default();
    match kind {
        PickerKind::Date => {
            let [year, month, day] = parts::<3>(value, "-")?;
            date.year = year.parse().ok()?;
            date.month = month.parse().ok()?;
            date.day = day.parse().ok()?;
        }
        PickerKind::Time => {
            let [hour, minute] = parts::<2>(value, ":")?;
            date.hour = hour.parse().ok()?;
            date.minute = minute.parse().ok()?;
        }
        PickerKind::Month => {
            let [year, month] = parts::<2>(value, "-")?;
            date.year = year.parse().ok()?;
            date.month = month.parse().ok()?;
            date.day = 1;
        }
        PickerKind::Week => {
            let [year, week] = parts::<2>(value, "-W")?;
            date.year = year.parse().ok()?;
            let week: i64 = week.parse().ok()?;
            if !(1..=53).contains(&week) {
                return None;
            }
            // The Monday of week 1 is the Monday of the week holding January 4th.
            let jan4 = DateTime {
                year: date.year,
                month: 1,
                day: 4,
                ..DateTime::default()
            };
            let monday = add_days(jan4, -(((weekday(jan4) + 6) % 7) as i64));
            date = add_days(monday, (week - 1) * 7);
        }
        PickerKind::DatetimeLocal => {
            let (date_part, time_part) = value.split_once('T')?;
            let [year, month, day] = parts::<3>(date_part, "-")?;
            let [hour, minute] = parts::<2>(time_part, ":")?;
            date.year = year.parse().ok()?;
            date.month = month.parse().ok()?;
            date.day = day.parse().ok()?;
            date.hour = hour.parse().ok()?;
            date.minute = minute.parse().ok()?;
        }
    }
    valid(kind, date).then_some(date)
}

fn parts<'a, const N: usize>(value: &'a str, separator: &str) -> Option<[&'a str; N]> {
    let pieces: Vec<&str> = value.split(separator).collect();
    pieces.try_into().ok()
}

/// Whether the fields name a real date and a real time (the time kind carries no date).
fn valid(kind: PickerKind, date: DateTime) -> bool {
    let time_ok = date.hour < 24 && date.minute < 60;
    if kind == PickerKind::Time {
        return time_ok;
    }
    (1..=12).contains(&date.month)
        && date.day >= 1
        && date.day <= days_in_month(date.year, date.month)
        && time_ok
}

/// The HTML-format value of `kind` for `date`.
pub fn format_value(kind: PickerKind, date: DateTime) -> String {
    let mut out = String::new();
    match kind {
        PickerKind::Date => {
            let _ = write!(out, "{:04}-{:02}-{:02}", date.year, date.month, date.day);
        }
        PickerKind::Time => {
            let _ = write!(out, "{:02}:{:02}", date.hour, date.minute);
        }
        PickerKind::Month => {
            let _ = write!(out, "{:04}-{:02}", date.year, date.month);
        }
        PickerKind::Week => {
            let (year, week) = iso_year_week(date);
            let _ = write!(out, "{year:04}-W{week:02}");
        }
        PickerKind::DatetimeLocal => {
            let _ = write!(
                out,
                "{:04}-{:02}-{:02}T{:02}:{:02}",
                date.year, date.month, date.day, date.hour, date.minute
            );
        }
    }
    out
}

/// The 42 cells (six weeks, Sunday first) of the month grid around `year`-`month`.
pub fn month_grid(
    year: i32,
    month: u32,
    min: Option<DateTime>,
    max: Option<DateTime>,
) -> Vec<GridDay> {
    let first = DateTime {
        year,
        month,
        day: 1,
        ..DateTime::default()
    };
    let start = add_days(first, -(weekday(first) as i64));
    (0..42)
        .map(|offset| {
            let date = add_days(start, offset);
            GridDay {
                date,
                in_month: date.year == year && date.month == month,
                disabled: is_outside(date, min, max),
                week: iso_week(date),
            }
        })
        .collect()
}

/// The twelve months of `year`, for the month kind: each cell is the first day of its month.
pub fn year_grid(year: i32, min: Option<DateTime>, max: Option<DateTime>) -> Vec<GridDay> {
    (1..=12)
        .map(|month| {
            let date = DateTime {
                year,
                month,
                day: 1,
                ..DateTime::default()
            };
            GridDay {
                date,
                in_month: true,
                disabled: is_outside(date, min, max),
                week: iso_week(date),
            }
        })
        .collect()
}

/// Whether `date` is before `min` or after `max` (either optional). The time is compared only
/// when both sides carry one (the date kinds keep midnight).
pub fn is_outside(date: DateTime, min: Option<DateTime>, max: Option<DateTime>) -> bool {
    let day = |date: DateTime| (date.year, date.month, date.day);
    if let Some(min) = min
        && (day(date) < day(min) || (day(date) == day(min) && time_of(date) < time_of(min)))
    {
        return true;
    }
    if let Some(max) = max
        && (day(date) > day(max) || (day(date) == day(max) && time_of(date) > time_of(max)))
    {
        return true;
    }
    false
}

fn time_of(date: DateTime) -> (u32, u32) {
    (date.hour, date.minute)
}

/// Today's date (UTC), the starting point of a picker opened on an empty value.
pub fn today() -> DateTime {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| (elapsed.as_secs() / 86_400) as i64)
        .unwrap_or(0);
    let (year, month, day) = civil_from_days(days);
    DateTime {
        year,
        month,
        day,
        hour: 0,
        minute: 0,
    }
}

/// `date` moved by `months`; a day the new month does not have becomes its last day.
fn add_months(date: DateTime, months: i32) -> DateTime {
    let total = date.year * 12 + date.month as i32 - 1 + months;
    let year = total.div_euclid(12);
    let month = total.rem_euclid(12) as u32 + 1;
    DateTime {
        year,
        month,
        day: date.day.min(days_in_month(year, month)),
        ..date
    }
}

/// The date after a key press in the popover: arrows move by a day or a week, PageUp/PageDown by a
/// month. In the month kind they move by a month, a row of three months and a year; in the time
/// kind Up/Down move by a minute, and the other keys by an hour.
pub fn navigate(kind: PickerKind, current: DateTime, key: NavKey) -> DateTime {
    if kind == PickerKind::Time {
        let minutes: i64 = match key {
            NavKey::Up => 1,
            NavKey::Down => -1,
            NavKey::Left | NavKey::PageDown => -60,
            NavKey::Right | NavKey::PageUp => 60,
        };
        let total =
            (current.hour as i64 * 60 + current.minute as i64 + minutes).rem_euclid(24 * 60);
        return DateTime {
            hour: (total / 60) as u32,
            minute: (total % 60) as u32,
            ..current
        };
    }
    if kind == PickerKind::Month {
        let months = match key {
            NavKey::Left => -1,
            NavKey::Right => 1,
            NavKey::Up => -3,
            NavKey::Down => 3,
            NavKey::PageUp => -12,
            NavKey::PageDown => 12,
        };
        return add_months(current, months);
    }
    match key {
        NavKey::Left => add_days(current, -1),
        NavKey::Right => add_days(current, 1),
        NavKey::Up => add_days(current, -7),
        NavKey::Down => add_days(current, 7),
        NavKey::PageUp => add_months(current, -1),
        NavKey::PageDown => add_months(current, 1),
    }
}
