// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Renders the Settings window's General section with the login item row (macos-1) in its four
//! states headlessly with Slint's software renderer: off, on, waiting for approval, and
//! unavailable. Each PNG (written when `MERCURY_UI_RENDER_DIR` is set) is decoded back and
//! checked to be a real picture, and the login check box is checked to be in the same column as
//! the "Block ads and trackers" check box of the privacy section.
//!
//! `cargo test --release -p mercury-ui --features test-support --test render_settings_login`

#![cfg(feature = "test-support")]

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use mercury_ui::SettingsWindow;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, ModelRc, PhysicalSize, VecModel};
use std::rc::Rc;

struct TestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

const SCALE: f32 = 2.0;

/// `LabelledRow`'s label width and spacing, in logical pixels.
const LABEL_COLUMN: f32 = 170.0 + 12.0;
const WIDTH: u32 = 1600;
const HEIGHT: u32 = 1200;

/// One state of the login row: `(name, checked, enabled, note, needs approval)`.
const STATES: [(&str, bool, bool, Option<&str>, bool); 4] = [
    ("not-registered", false, true, None, false),
    ("enabled", true, true, None, false),
    (
        "requires-approval",
        true,
        true,
        Some("Allow Mercury Browser in System Settings ▸ General ▸ Login Items."),
        true,
    ),
    ("unavailable", false, false, Some("automated run"), false),
];

struct Fixture {
    window: Rc<MinimalSoftwareWindow>,
    settings: SettingsWindow,
}

impl Fixture {
    fn new() -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(TestPlatform(window.clone())))
            .expect("the platform is set once");
        let settings = SettingsWindow::new().expect("the settings window builds");
        window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
            scale_factor: SCALE,
        });
        window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
        settings.show().expect("the settings window shows");
        settings.set_startup_index(0);
        settings.set_engine_choices(ModelRc::new(VecModel::from(vec![
            slint::SharedString::from("DuckDuckGo"),
        ])));
        settings.set_engine_index(0);
        settings.set_zoom_choices(ModelRc::new(VecModel::from(vec![
            slint::SharedString::from("100%"),
        ])));
        settings.set_zoom_index(0);
        Self { window, settings }
    }

    fn set_state(&self, state: (bool, bool, Option<&str>, bool)) {
        let (checked, enabled, note, needs_approval) = state;
        self.settings.set_open_at_login(checked);
        self.settings.set_open_at_login_enabled(enabled);
        self.settings
            .set_open_at_login_note(note.unwrap_or_default().into());
        self.settings
            .set_open_at_login_needs_approval(needs_approval);
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            let _ = self.render();
        }
    }

    fn render(&self) -> Vec<PremultipliedRgbaColor> {
        self.window.request_redraw();
        let mut buffer = vec![PremultipliedRgbaColor::default(); (WIDTH * HEIGHT) as usize];
        self.window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, WIDTH as usize);
        });
        buffer
    }

    fn save(&self, name: &str) -> Vec<PremultipliedRgbaColor> {
        let pixels = self.render();
        if let Some(directory) = std::env::var_os("MERCURY_UI_RENDER_DIR") {
            std::fs::create_dir_all(&directory).expect("the render directory");
            let bytes = pixels
                .iter()
                .flat_map(|pixel| [pixel.red, pixel.green, pixel.blue, 255])
                .collect::<Vec<_>>();
            let path = std::path::Path::new(&directory).join(format!("{name}.png"));
            image::save_buffer(
                &path,
                &bytes,
                WIDTH,
                HEIGHT,
                image::ExtendedColorType::Rgba8,
            )
            .expect("the PNG is written");
        }
        pixels
    }
}

/// Whether a rendering shows something (not one flat colour).
fn is_a_picture(pixels: &[PremultipliedRgbaColor]) -> bool {
    let first = pixels.first().copied().unwrap_or_default();
    pixels
        .iter()
        .any(|pixel| (pixel.red, pixel.green, pixel.blue) != (first.red, first.green, first.blue))
}

fn check_box(window: &SettingsWindow, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(window, label)
        .find(|element| element.accessible_role() == Some(AccessibleRole::Checkbox))
        .unwrap_or_else(|| panic!("no check box labelled {label:?}"))
}

// One test: Slint's platform can be set only once per process.
#[test]
fn the_login_row_renders_in_every_state_in_the_check_box_column() {
    let fixture = Fixture::new();
    let mut columns = Vec::new();
    for (name, checked, enabled, note, needs_approval) in STATES {
        fixture.set_state((checked, enabled, note, needs_approval));
        let pixels = fixture.save(&format!("settings-login-{name}"));
        assert!(is_a_picture(&pixels), "{name} is blank");
        let check = check_box(&fixture.settings, "Open Mercury Browser at login");
        assert_eq!(check.accessible_checked(), Some(checked), "{name}");
        columns.push(check.absolute_position().x);
    }
    // The same column: the login box sits where the check boxes of the other sections do. The
    // privacy section's boxes are not inside a `LabelledRow`, the login one is, so the row's
    // label column (170 px + 12 px spacing) is added to them.
    fixture
        .settings
        .set_section(mercury_ui::settings_sections::section::PRIVACY);
    fixture.settings.set_block_ads_and_trackers(true);
    let privacy = fixture.save("settings-login-privacy");
    assert!(is_a_picture(&privacy));
    let privacy_column = check_box(&fixture.settings, "Block ads and trackers")
        .absolute_position()
        .x
        + LABEL_COLUMN;
    for column in columns {
        assert_eq!(column, privacy_column);
    }
}
