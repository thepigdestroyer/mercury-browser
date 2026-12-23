// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! Renders the history popup's panel with Slint's software renderer, so it can be seen without
//! opening it by hand. Set `MERCURY_UI_RENDER_DIR` to keep the PNGs.

use std::path::PathBuf;
use std::rc::Rc;

use mercury_ui::{ChromePalette, ChromeTheme, HistoryPopupPreview, HistoryPopupRow};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, LogicalSize, Model, ModelRc, SharedPixelBuffer, VecModel};

struct SoftwarePlatform;

impl Platform for SoftwarePlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

const THEMES: [(ChromeTheme, &str); 3] = [
    (ChromeTheme::Light, "light"),
    (ChromeTheme::Dark, "dark"),
    (ChromeTheme::System, "system"),
];

/// The panel is 320 px wide, and the window leaves 12 px around it.
const PANEL_WIDTH: u32 = 320;
const MARGIN: u32 = 12;
/// A row's height (`HistoryPopupItem`), and the 6 px of padding above and below the rows.
const ROW_HEIGHT: u32 = 30;
const PADDING: u32 = 6;
/// What "Show full history" adds under the rows: a 9 px separator and one row.
const FULL_HISTORY_EXTRA: u32 = 9 + ROW_HEIGHT;

fn output_path(name: &str) -> PathBuf {
    let directory = std::env::var_os("MERCURY_UI_RENDER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    directory.join(name)
}

fn save(pixels: &SharedPixelBuffer<slint::Rgba8Pixel>, name: &str) {
    image::save_buffer_with_format(
        output_path(name),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .expect("the rendering can be saved");
}

fn pixel(pixels: &SharedPixelBuffer<slint::Rgba8Pixel>, x: u32, y: u32) -> [u8; 3] {
    let pixel = pixels.as_slice()[(y * pixels.width() + x) as usize];
    [pixel.r, pixel.g, pixel.b]
}

fn rgb(color: slint::Color) -> [u8; 3] {
    [color.red(), color.green(), color.blue()]
}

/// `count` rows whose labels are `label_length` characters long.
fn rows(count: usize, label_length: usize) -> ModelRc<HistoryPopupRow> {
    let filler = "Example page title ".repeat(4);
    let entries: Vec<HistoryPopupRow> = (0..count)
        .map(|index| {
            let text = format!("{index} {filler}");
            HistoryPopupRow {
                label: text.chars().take(label_length).collect::<String>().into(),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(entries))
}

struct Shot {
    pixels: SharedPixelBuffer<slint::Rgba8Pixel>,
    panel_height: u32,
}

/// The panel with these rows, rendered in a window just big enough for it.
fn render(
    theme: ChromeTheme,
    rows: ModelRc<HistoryPopupRow>,
    show_full_history: bool,
    highlighted: i32,
) -> Shot {
    let window = HistoryPopupPreview::new().expect("the preview can be created");
    window.global::<ChromePalette>().set_theme(theme);
    let count = rows.row_count() as u32;
    window.set_rows(rows);
    window.set_show_full_history_row(show_full_history);
    window.set_highlighted(highlighted);
    window.set_accessible_title("Back history".into());
    let panel_height = PADDING * 2
        + ROW_HEIGHT * count
        + if show_full_history {
            FULL_HISTORY_EXTRA
        } else {
            0
        };
    window.window().set_size(LogicalSize::new(
        (PANEL_WIDTH + 2 * MARGIN) as f32,
        (panel_height + 2 * MARGIN) as f32,
    ));
    window.show().expect("the preview can be shown");
    let pixels = window.window().take_snapshot().expect("the window renders");
    window.hide().expect("the preview can be hidden");
    Shot {
        pixels,
        panel_height,
    }
}

/// The colour just inside the panel's left edge, past its rounded corner, at a row's middle.
fn row_colour(pixels: &SharedPixelBuffer<slint::Rgba8Pixel>, index: u32) -> [u8; 3] {
    let top = MARGIN + PADDING + ROW_HEIGHT * index;
    pixel(pixels, MARGIN + 7, top + ROW_HEIGHT / 2)
}

/// The selection colour the palette gives in this theme, read from a window in that theme.
fn selection_colour(theme: ChromeTheme) -> [u8; 3] {
    let window = HistoryPopupPreview::new().expect("the preview can be created");
    window.global::<ChromePalette>().set_theme(theme);
    rgb(window.global::<ChromePalette>().get_item_selected())
}

fn check_panel(name: &str, shot: &Shot, rows: u32, full_history: bool) {
    save(&shot.pixels, &format!("history-popup-{name}.png"));
    let minimum = rows * ROW_HEIGHT + if full_history { FULL_HISTORY_EXTRA } else { 0 };
    assert!(
        shot.panel_height >= minimum,
        "{name}: the panel is {} px for {rows} rows",
        shot.panel_height
    );
    assert_eq!(shot.pixels.width(), PANEL_WIDTH + 2 * MARGIN, "{name}");
}

#[test]
fn the_history_popup_renders_in_every_theme() {
    slint::platform::set_platform(Box::new(SoftwarePlatform)).expect("no platform is set yet");

    for (theme, theme_name) in THEMES {
        let short = render(theme, rows(3, 24), false, -1);
        check_panel(&format!("{theme_name}-short"), &short, 3, false);

        let long = render(theme, rows(15, 60), false, -1);
        check_panel(&format!("{theme_name}-long"), &long, 15, false);

        let forward = render(theme, rows(4, 30), true, -1);
        check_panel(&format!("{theme_name}-forward"), &forward, 4, true);

        let full = render(theme, rows(3, 24), true, -1);
        check_panel(&format!("{theme_name}-full"), &full, 3, true);

        // Row 1 is highlighted: its colour is the selection colour and row 0's is not.
        let chosen = render(theme, rows(3, 24), false, 1);
        let selected = selection_colour(theme);
        assert_eq!(
            row_colour(&chosen.pixels, 1),
            selected,
            "{theme_name}: row 1 is selected"
        );
        assert_ne!(
            row_colour(&chosen.pixels, 0),
            selected,
            "{theme_name}: row 0 is not"
        );
        save(
            &chosen.pixels,
            &format!("history-popup-{theme_name}-highlighted.png"),
        );
    }
}
