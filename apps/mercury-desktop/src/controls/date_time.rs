// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The date and time picker's popup state (txt-2 T11b): the shown month, the selection and the
//! min/max range, on top of `mercury_ui::date_picker`'s pure model.

use mercury_ui::date_picker::{
    DateTime, GridDay, NavKey, PickerKind, format_value, month_grid, navigate, parse_value,
    year_grid,
};

/// The key presses the popup acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DateKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Return,
    Escape,
}

/// What a key press did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DateOutcome {
    Stay,
    /// The popover is done: `Some` carries the HTML value, `None` means cancelled.
    Close(Option<String>),
}

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[derive(Clone, Debug)]
pub(crate) struct DateModel {
    kind: PickerKind,
    value: DateTime,
    shown_year: i32,
    shown_month: u32,
    min: Option<DateTime>,
    max: Option<DateTime>,
    grid: Vec<GridDay>,
    selected: usize,
}

impl DateModel {
    pub(crate) fn new(kind: PickerKind, value: &str, min: Option<&str>, max: Option<&str>) -> Self {
        let value = parse_value(kind, value).unwrap_or_else(mercury_ui::date_picker::today);
        let min = min.and_then(|min| parse_value(kind, min));
        let max = max.and_then(|max| parse_value(kind, max));
        let mut model = Self {
            kind,
            value,
            shown_year: value.year,
            shown_month: value.month,
            min,
            max,
            grid: Vec::new(),
            selected: 0,
        };
        model.rebuild();
        model
    }

    fn rebuild(&mut self) {
        let months = self.shows_months();
        self.grid = if months {
            year_grid(self.shown_year, self.min, self.max)
        } else {
            month_grid(self.shown_year, self.shown_month, self.min, self.max)
        };
        // The selection follows the value when it is on the shown month, else the first enabled
        // day of the month.
        let matching = self.grid.iter().position(|cell| {
            cell.in_month
                && cell.date.year == self.value.year
                && cell.date.month == self.value.month
                && (months || cell.date.day == self.value.day)
        });
        self.selected = matching.unwrap_or_else(|| {
            self.grid
                .iter()
                .position(|cell| cell.in_month && !cell.disabled)
                .unwrap_or(0)
        });
    }

    pub(crate) fn title(&self) -> String {
        if self.shows_months() {
            return self.shown_year.to_string();
        }
        let month = MONTH_NAMES[(self.shown_month.clamp(1, 12) - 1) as usize];
        format!("{month} {}", self.shown_year)
    }

    pub(crate) fn grid(&self) -> &[GridDay] {
        &self.grid
    }

    pub(crate) fn selected(&self) -> usize {
        self.selected
    }

    pub(crate) fn hour(&self) -> u32 {
        self.value.hour
    }

    pub(crate) fn minute(&self) -> u32 {
        self.value.minute
    }

    pub(crate) fn kind(&self) -> PickerKind {
        self.kind
    }

    pub(crate) fn shows_calendar(&self) -> bool {
        self.kind != PickerKind::Time
    }

    /// A month input picks from the months of a year, not from days.
    pub(crate) fn shows_months(&self) -> bool {
        self.kind == PickerKind::Month
    }

    pub(crate) fn shows_time(&self) -> bool {
        matches!(self.kind, PickerKind::Time | PickerKind::DatetimeLocal)
    }

    pub(crate) fn previous_month(&mut self) {
        if self.shows_months() {
            self.shown_year -= 1;
            self.rebuild();
            return;
        }
        self.shown_month -= 1;
        if self.shown_month == 0 {
            self.shown_month = 12;
            self.shown_year -= 1;
        }
        self.rebuild();
    }

    pub(crate) fn next_month(&mut self) {
        if self.shows_months() {
            self.shown_year += 1;
            self.rebuild();
            return;
        }
        self.shown_month += 1;
        if self.shown_month == 13 {
            self.shown_month = 1;
            self.shown_year += 1;
        }
        self.rebuild();
    }

    /// Picks the grid cell; a disabled cell is ignored.
    pub(crate) fn day_picked(&mut self, index: usize) {
        let Some(cell) = self.grid.get(index) else {
            return;
        };
        if cell.disabled {
            return;
        }
        self.value.year = cell.date.year;
        self.value.month = cell.date.month;
        self.value.day = cell.date.day;
        self.shown_year = cell.date.year;
        self.shown_month = cell.date.month;
        self.rebuild();
    }

    pub(crate) fn hour_changed(&mut self, hour: i32) {
        self.value.hour = hour.rem_euclid(24) as u32;
    }

    pub(crate) fn minute_changed(&mut self, minute: i32) {
        self.value.minute = minute.rem_euclid(60) as u32;
    }

    pub(crate) fn key(&mut self, key: DateKey) -> DateOutcome {
        match key {
            DateKey::Return => return DateOutcome::Close(Some(self.answer())),
            DateKey::Escape => return DateOutcome::Close(None),
            _ => {}
        }
        if !self.shows_calendar() {
            // The time kind: arrows move the time.
            let nav = match key {
                DateKey::Up => NavKey::Up,
                DateKey::Down => NavKey::Down,
                DateKey::Left => NavKey::Left,
                DateKey::Right => NavKey::Right,
                DateKey::PageUp => NavKey::PageUp,
                DateKey::PageDown => NavKey::PageDown,
                DateKey::Return | DateKey::Escape => unreachable!(),
            };
            self.value = navigate(self.kind, self.value, nav);
            return DateOutcome::Stay;
        }
        let nav = match key {
            DateKey::Left => NavKey::Left,
            DateKey::Right => NavKey::Right,
            DateKey::Up => NavKey::Up,
            DateKey::Down => NavKey::Down,
            DateKey::PageUp => NavKey::PageUp,
            DateKey::PageDown => NavKey::PageDown,
            DateKey::Return | DateKey::Escape => unreachable!(),
        };
        self.value = navigate(self.kind, self.value, nav);
        self.shown_year = self.value.year;
        self.shown_month = self.value.month;
        self.rebuild();
        DateOutcome::Stay
    }

    /// The HTML value the engine sanitises again.
    pub(crate) fn answer(&self) -> String {
        format_value(self.kind, self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_opens_on_its_month_and_day() {
        let model = DateModel::new(PickerKind::Date, "2026-11-22", None, None);
        assert_eq!(model.title(), "November 2026");
        assert_eq!(model.grid()[model.selected()].date.day, 22);
    }

    #[test]
    fn an_empty_value_opens_on_a_selectable_day() {
        let model = DateModel::new(PickerKind::Date, "", None, None);
        assert!(model.grid()[model.selected()].in_month);
    }

    #[test]
    fn a_disabled_day_is_not_picked() {
        let mut model = DateModel::new(
            PickerKind::Date,
            "2026-11-15",
            Some("2026-11-10"),
            Some("2026-11-20"),
        );
        let outside = model
            .grid()
            .iter()
            .position(|cell| cell.in_month && cell.disabled)
            .expect("a day outside the range");
        model.day_picked(outside);
        assert_eq!(model.answer(), "2026-11-15");
    }

    #[test]
    fn return_answers_and_escape_cancels() {
        let mut model = DateModel::new(PickerKind::DatetimeLocal, "2026-11-22T13:45", None, None);
        assert_eq!(
            model.key(DateKey::Return),
            DateOutcome::Close(Some("2026-11-22T13:45".to_owned()))
        );
        assert_eq!(model.key(DateKey::Escape), DateOutcome::Close(None));
    }

    #[test]
    fn the_time_kind_moves_the_time() {
        let mut model = DateModel::new(PickerKind::Time, "13:45", None, None);
        assert_eq!(model.key(DateKey::Up), DateOutcome::Stay);
        assert_eq!(model.answer(), "13:46");
        assert_eq!(model.key(DateKey::Left), DateOutcome::Stay);
        assert_eq!(model.answer(), "12:46");
    }

    #[test]
    fn month_navigation_wraps_the_year() {
        let mut model = DateModel::new(PickerKind::Date, "2026-01-15", None, None);
        model.previous_month();
        assert_eq!(model.title(), "December 2025");
        model.next_month();
        assert_eq!(model.title(), "January 2026");
    }

    #[test]
    fn a_month_input_offers_the_months_of_a_year() {
        let mut model = DateModel::new(PickerKind::Month, "2026-12", Some("2026-03"), None);
        assert_eq!((model.title().as_str(), model.grid().len()), ("2026", 12));
        assert_eq!(model.selected(), 11);
        assert!(model.grid()[1].disabled, "February is before the minimum");
        assert!(!model.grid()[2].disabled);

        model.key(DateKey::Right);
        assert_eq!((model.title().as_str(), model.selected()), ("2027", 0));
        model.key(DateKey::Up);
        assert_eq!(model.answer(), "2026-10");
        model.key(DateKey::PageDown);
        assert_eq!(model.answer(), "2027-10");

        model.next_month();
        assert_eq!(
            model.title(),
            "2028",
            "the arrows beside the title change the year"
        );
        model.previous_month();
        model.day_picked(4);
        assert_eq!(model.answer(), "2027-05");
    }
}
