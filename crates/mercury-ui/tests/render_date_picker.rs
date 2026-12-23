// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Renders the date picker popover with Slint's software renderer (txt-2 T11b), so its month
//! grid is seen without opening it by hand. Set `MERCURY_UI_RENDER_DIR` to keep the PNG.

use std::rc::Rc;

use mercury_ui::{ChromePalette, ChromeTheme, DateCell, MainWindow};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, LogicalSize, ModelRc, VecModel};

struct SoftwarePlatform;

impl Platform for SoftwarePlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

fn rgb(color: slint::Color) -> [u8; 3] {
    [color.red(), color.green(), color.blue()]
}

/// The popup's place in the window.
const POPUP: (u32, u32, u32, u32) = (100, 100, 280, 336);

#[test]
fn the_date_picker_renders_a_month_grid_with_the_selected_day() {
    slint::platform::set_platform(Box::new(SoftwarePlatform)).expect("no platform is set yet");
    let window = MainWindow::new().expect("the main window can be created");
    window
        .global::<ChromePalette>()
        .set_theme(ChromeTheme::Light);
    window.window().set_size(LogicalSize::new(900.0, 560.0));
    window.set_controls_popup(4);
    window.set_controls_popup_x(POPUP.0 as f32);
    window.set_controls_popup_y(POPUP.1 as f32);
    window.set_controls_popup_width(POPUP.2 as f32);
    window.set_controls_popup_height(POPUP.3 as f32);
    window.set_controls_origin("example.com".into());
    window.set_controls_date_title("November 2026".into());
    let days: Vec<DateCell> = (0..42)
        .map(|index| DateCell {
            day: index % 30 + 1,
            in_month: (14..44).contains(&index),
            disabled: index < 7,
            selected: index == 22,
        })
        .collect();
    window.set_controls_date_days(ModelRc::new(VecModel::from(days)));
    window.set_controls_date_selected(22);
    window.set_controls_date_show_calendar(true);
    window.show().expect("the main window can be shown");

    let pixels = window.window().take_snapshot().expect("the window renders");
    // The six week rows of the grid, under the header and the weekday names.
    let grid_top = POPUP.1 + 84;
    let grid_bottom = grid_top + 6 * 26;
    let in_grid = |x: u32, y: u32| {
        (POPUP.0..POPUP.0 + POPUP.2).contains(&x) && (grid_top..grid_bottom).contains(&y)
    };
    let count = |colour: [u8; 3]| {
        pixels
            .as_slice()
            .iter()
            .enumerate()
            .filter(|(index, pixel)| {
                let (x, y) = (
                    (*index as u32) % pixels.width(),
                    (*index as u32) / pixels.width(),
                );
                in_grid(x, y) && [pixel.r, pixel.g, pixel.b] == colour
            })
            .count()
    };

    // The selected cell is the only filled highlight in the grid: its rounded 36 x 24 cell
    // minus the text and the corners.
    let highlight = count(rgb(window.global::<ChromePalette>().get_item_selected()));
    assert!(
        (400..=36 * 24).contains(&highlight),
        "one day cell is highlighted, not {highlight} px"
    );

    // The title and the day numbers are drawn in the text colour.
    let text = count(rgb(window.global::<ChromePalette>().get_text()));
    assert!(text > 100, "the title and the days are drawn");

    window.hide().expect("the main window can be hidden");
}
