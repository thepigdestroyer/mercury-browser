// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Classic strip's group labels, desktop side (the desktop half of task 6): `strip_rows`
//! fills every group field of `BrowserTab` from the controller, so the strip can draw a run's
//! name chip and its line, reserve the chip's width in the slot model and answer the drop index.
//!
//! The chip width is one constant, [`GROUP_LABEL_WIDTH`], pushed into the Slint global
//! `TabStripMetrics.group-label-width` when the strip is connected: the same number goes into
//! `tab_rows::chip_offsets` and the strip's own drawing, never two.

use mercury_appearance::group_colour::{self, GroupColour as PaletteColour};
use mercury_appearance::{Colour, Scheme};
use mercury_ui::{
    BrowserTab, ChromePalette, MainWindow, TabStripMetrics, chip_offsets, drop_index, run_starts,
};
use slint::{Color, ComponentHandle, Model};
use talaria_core::{BrowserController, GroupColour};

/// The width of a group's name chip before its first tab: the one constant. The Slint global
/// `TabStripMetrics.group-label-width` is set from it, and the slot model uses it.
pub(crate) const GROUP_LABEL_WIDTH: f32 = 96.0;

/// The window's live colours, which the group labels' swatches are computed from: whatever the
/// window's `ChromePalette` holds now, in the scheme it shows now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowStyle {
    /// The scheme the window shows (`ChromePalette.dark`).
    dark: bool,
    /// `ChromePalette.popup-background`: the surface of the tints.
    surface: Colour,
    /// `ChromePalette.text`: the ink read on the tints.
    text: Colour,
    /// The width of a group's label chip: the live `TabStripMetrics.group-label-width`.
    chip_width: f32,
}

impl RowStyle {
    fn from_window(window: &MainWindow) -> RowStyle {
        let palette = window.global::<ChromePalette>();
        let opaque = |colour: Color| Colour::rgb(colour.red(), colour.green(), colour.blue());
        RowStyle {
            dark: palette.get_dark(),
            surface: opaque(palette.get_popup_background()),
            text: opaque(palette.get_text()),
            chip_width: 0.0,
        }
    }
}

/// The group's colour in the appearance crate's terms: the preset of the same name, or the custom
/// colour.
fn palette_colour(colour: GroupColour) -> PaletteColour {
    match colour {
        GroupColour::Preset(preset) => group_colour::preset(preset.name()).map_or_else(
            || PaletteColour::custom(Colour::hex(0x007c_8088)),
            PaletteColour::Preset,
        ),
        GroupColour::Custom(rgb) => {
            PaletteColour::custom(Colour::rgb(rgb.red, rgb.green, rgb.blue))
        }
    }
}

/// A group colour's swatch for the label chip: its fill, its tint and its text.
fn group_swatch(colour: GroupColour, style: &RowStyle) -> (Color, Color, Color) {
    let scheme = if style.dark {
        Scheme::Dark
    } else {
        Scheme::Light
    };
    let swatch = palette_colour(colour).swatch_for_scheme(style.surface, style.text, scheme);
    let slint = |colour: Colour| Color::from_rgb_u8(colour.r, colour.g, colour.b);
    (slint(swatch.colour), slint(swatch.tint), slint(swatch.deep))
}

/// The strip's rows, in strip order, with the Classic group labels.
pub(crate) fn strip_rows(controller: &BrowserController, style: &RowStyle) -> Vec<BrowserTab> {
    let chip_width = style.chip_width;
    let groups: Vec<Option<i32>> = controller
        .tabs()
        .map(|tab| {
            controller
                .group_of(tab.id())
                .map(|group| group.value() as i32)
        })
        .collect();
    let chips = chip_offsets(&groups, chip_width);
    let starts = run_starts(&groups);
    let base: Vec<BrowserTab> = crate::tab_strip::strip_rows(controller);
    base.into_iter()
        .enumerate()
        .map(|(index, row)| {
            let group = groups[index];
            let first = group.is_some() && (index == 0 || groups[index - 1] != group);
            let last = group.is_some() && groups.get(index + 1) != Some(&group);
            let named = group
                .and_then(|id| u64::try_from(id).ok())
                .and_then(|id| controller.group(talaria_core::GroupId::new(id)));
            let (colour, tint, deep, name, key) = match named {
                Some(group) => {
                    let (colour, tint, deep) = group_swatch(group.colour, style);
                    (
                        colour,
                        tint,
                        deep,
                        if first {
                            group.name.clone()
                        } else {
                            String::new()
                        },
                        group
                            .key
                            .map(|key| key.letter().to_string())
                            .unwrap_or_default(),
                    )
                }
                None => Default::default(),
            };
            BrowserTab {
                chip_before: chips[index],
                // -1 for a loose (or pinned) tab; Slint's struct default is 0.
                group: group.unwrap_or(-1),
                // Non-empty only on the first tab of a run.
                group_name: name.into(),
                group_colour: colour,
                group_tint: tint,
                group_deep: deep,
                group_first: first,
                group_last: last,
                group_key: key.into(),
                group_run_start: starts[index].map_or(0, |start| start as i32),
                ..row
            }
        })
        .collect()
}

/// The strip's rows for the window now, with the shared chip width and the app's one style.
pub(crate) fn rows_for(window: &MainWindow, controller: &BrowserController) -> Vec<BrowserTab> {
    let mut style = RowStyle::from_window(window);
    style.chip_width = chip_width(window);
    strip_rows(controller, &style)
}

/// The chip width the Slint global holds (set from [`GROUP_LABEL_WIDTH`] when the strip connects).
pub(crate) fn chip_width(window: &MainWindow) -> f32 {
    window.global::<TabStripMetrics>().get_group_label_width()
}

/// The slot starts of the strip's tabs, as the strip lays them out (its forwarded `stride`,
/// `pinned-stride` and `pinned-region`), each shifted by the chips before it: what
/// `MainWindow.drop-index-of` answers from, through [`drop_index`].
fn slot_starts(window: &MainWindow) -> Vec<f32> {
    let tabs = window.get_tabs();
    let pinned = usize::try_from(window.get_pinned_tab_count().max(0)).unwrap_or(0);
    let (stride, pinned_stride, pinned_region) = (
        window.get_tab_stride(),
        window.get_tab_pinned_stride(),
        window.get_tab_pinned_region(),
    );
    (0..tabs.row_count())
        .map(|index| {
            let chip_before = tabs.row_data(index).map_or(0.0, |row| row.chip_before);
            if index < pinned {
                index as f32 * pinned_stride
            } else {
                pinned_region + (index - pinned) as f32 * stride + chip_before
            }
        })
        .collect()
}

/// Answers `MainWindow.drop-index-of` from the live slot model: the slot under the pointer's x
/// (`tab_rows::drop_index`, a binary search over the starts). The strip clamps the answer to the
/// pinned region.
pub(crate) fn connect_drop_index(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_drop_index_of(move |x| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(window) = weak.upgrade() else {
            return 0;
        };
        drop_index(&slot_starts(&window), x) as i32
    });
}

/// Pushes the one chip width into the Slint global the strip draws with.
pub(crate) fn push_chip_width(window: &MainWindow) {
    window
        .global::<TabStripMetrics>()
        .set_group_label_width(GROUP_LABEL_WIDTH);
}

#[cfg(test)]
mod tests {
    use mercury_ui::{ChromePalette, ChromeTheme};
    use talaria_core::TabId;

    use super::*;

    fn window() -> MainWindow {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        window
            .global::<ChromePalette>()
            .set_theme(ChromeTheme::Light);
        window
    }

    /// The window's style with the chip width the desktop pushes.
    fn test_style(window: &MainWindow) -> RowStyle {
        RowStyle {
            chip_width: GROUP_LABEL_WIDTH,
            ..RowStyle::from_window(window)
        }
    }

    fn controller_with_tabs(count: usize) -> (BrowserController, Vec<TabId>) {
        let mut controller = BrowserController::default();
        let mut ids = vec![controller.active_tab_id()];
        for _ in 1..count {
            ids.push(controller.open_tab());
        }
        (controller, ids)
    }

    #[test]
    fn first_and_last_of_run() {
        let window = window();
        let (mut controller, ids) = controller_with_tabs(4);
        // Tabs 0 and 1 in a group, 2 loose, 3 in a second group.
        let a = controller
            .create_group(&ids[0..2], Some("A"), None, std::time::SystemTime::now())
            .expect("a group");
        let b = controller
            .create_group(&ids[3..4], Some("B"), None, std::time::SystemTime::now())
            .expect("a group");
        let rows = strip_rows(&controller, &test_style(&window));
        let flags: Vec<(bool, bool, String)> = rows
            .iter()
            .map(|row| (row.group_first, row.group_last, row.group_name.to_string()))
            .collect();
        assert_eq!(
            flags,
            [
                (true, false, "A".to_owned()),
                (false, true, String::new()),
                (false, false, String::new()),
                (true, true, "B".to_owned()),
            ]
        );
        assert_eq!(rows[0].group, a.value() as i32);
        assert_eq!(rows[3].group, b.value() as i32);
        assert_eq!(rows[1].group_run_start, 0);
        // The chip of the second run sits after the first run's one.
        assert_eq!(rows[0].chip_before, GROUP_LABEL_WIDTH);
        assert_eq!(rows[2].chip_before, GROUP_LABEL_WIDTH);
        assert_eq!(rows[3].chip_before, 2.0 * GROUP_LABEL_WIDTH);
    }

    #[test]
    fn a_loose_tab_has_group_minus_one() {
        let window = window();
        let (controller, _ids) = controller_with_tabs(2);
        let rows = strip_rows(&controller, &test_style(&window));
        assert!(rows.iter().all(|row| !row.group_first && !row.group_last));
        assert!(rows.iter().all(|row| row.group == -1));
        assert!(rows.iter().all(|row| row.chip_before == 0.0));
    }

    #[test]
    fn a_closed_group_leaves_no_label() {
        let window = window();
        let (mut controller, ids) = controller_with_tabs(3);
        controller
            .create_group(&ids[0..2], Some("Gone"), None, std::time::SystemTime::now())
            .expect("a group");
        // Closing both tabs closes the group with them.
        let _ = controller.close_tab(ids[0]);
        let _ = controller.close_tab(ids[1]);
        let rows = strip_rows(&controller, &test_style(&window));
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].group_first);
        assert!(rows[0].group_name.is_empty());
        assert_eq!(rows[0].chip_before, 0.0);
    }

    #[test]
    fn the_drop_index_inverts_the_slot_starts() {
        // The strip's own layout numbers, as the forwarded properties give them.
        let (stride, pinned_stride, pinned_region) = (190.0_f32, 46.0_f32, 0.0_f32);
        let chips = [0.0, 96.0, 96.0, 192.0, 192.0];
        let starts: Vec<f32> = chips
            .iter()
            .enumerate()
            .map(|(index, chips)| pinned_region + index as f32 * stride + chips)
            .collect();
        for (index, &start) in starts.iter().enumerate() {
            assert_eq!(drop_index(&starts, start), index);
            assert_eq!(drop_index(&starts, start + stride / 2.0), index);
        }
        let _ = pinned_stride;
    }

    #[test]
    fn the_chip_width_is_the_one_constant() {
        let window = window();
        assert_eq!(chip_width(&window), 0.0, "nothing pushed: a line only");
        push_chip_width(&window);
        assert_eq!(chip_width(&window), GROUP_LABEL_WIDTH);
    }
}
