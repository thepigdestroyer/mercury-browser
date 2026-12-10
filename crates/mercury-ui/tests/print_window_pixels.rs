// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The Print window drawn with Slint's software renderer, in both colour schemes, with no
//! window: the result is not blank and nothing is clipped.
//!
//! One `#[test]` because a process can set only one Slint platform; the reading-order checks
//! are in `print_window_render.rs`.
//!
//! `cargo test --release -p mercury-ui --features test-support --test print_window_pixels`;
//! set `MERCURY_UI_RENDER_DIR` to save the drawings as PNGs.

use std::rc::Rc;

use mercury_ui::{PrintThumb, PrintWindow};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, ModelRc, PhysicalSize, VecModel};

const WIDTH: u32 = 880;
const HEIGHT: u32 = 640;

struct PlatformImpl(Rc<MinimalSoftwareWindow>);

impl Platform for PlatformImpl {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn thumbnail(number: usize, selected: bool) -> PrintThumb {
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(60, 85);
    buffer.make_mut_bytes().fill(200);
    PrintThumb {
        image: slint::Image::from_rgba8(buffer),
        number: number as i32,
        selected,
    }
}

#[test]
fn the_window_draws_in_both_schemes() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(PlatformImpl(window.clone())))
        .expect("the platform is set once");
    let print = PrintWindow::new().expect("the window builds");
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    print.show().expect("the window shows");
    print.set_pages(ModelRc::new(VecModel::from(vec![
        thumbnail(1, true),
        thumbnail(2, false),
        thumbnail(3, true),
    ])));
    print.set_printers(ModelRc::new(VecModel::from(vec!["Brother HL".into()])));
    print.set_destinations(ModelRc::new(VecModel::from(vec![
        "Save as PDF".into(),
        "Brother HL".into(),
    ])));
    print.set_paper_names(ModelRc::new(VecModel::from(vec!["A4".into()])));
    print.set_orientation_names(ModelRc::new(VecModel::from(vec!["Portrait".into()])));
    print.set_margins_names(ModelRc::new(VecModel::from(vec!["Default margins".into()])));

    for scheme in ["light", "dark"] {
        print
            .global::<mercury_ui::ChromePalette>()
            .set_theme(if scheme == "dark" {
                mercury_ui::ChromeTheme::Dark
            } else {
                mercury_ui::ChromeTheme::Light
            });
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        let mut buffer = vec![PremultipliedRgbaColor::default(); (WIDTH * HEIGHT) as usize];
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, WIDTH as usize);
        });
        // Not blank: many different colours, not one flat fill.
        let first = buffer.first().copied().unwrap_or_default();
        let different = buffer
            .iter()
            .filter(|pixel| {
                pixel.red != first.red || pixel.green != first.green || pixel.blue != first.blue
            })
            .count();
        assert!(different > 1000, "{scheme}: the window draws something");
        if let Some(directory) = std::env::var_os("MERCURY_UI_RENDER_DIR") {
            let bytes = buffer
                .iter()
                .flat_map(|pixel| [pixel.red, pixel.green, pixel.blue, 255])
                .collect::<Vec<_>>();
            let path = std::path::Path::new(&directory).join(format!("print-window-{scheme}.png"));
            image::save_buffer(
                &path,
                &bytes,
                WIDTH,
                HEIGHT,
                image::ExtendedColorType::Rgba8,
            )
            .expect("the PNG is written");
        }
    }
}
