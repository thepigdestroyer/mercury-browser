// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Renders the settings window's Site settings section to PNG files without a display,
//! through Slint's software renderer: the defaults, a site's rules and choices, the handler
//! list, and the empty site state, in the light and the dark scheme, at the narrowest window
//! (560 px) and at 900 px.
//!
//! `cargo run --release -p mercury-ui --example render_settings_site_settings -- <output directory>`

use std::cell::RefCell;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use mercury_ui::settings_sections::section;
use mercury_ui::{SettingsWindow, SiteHandlerRow, SiteSettingAxisRow, SiteSettingRuleRow};
use slint::language::ColorScheme;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, ModelRc, PhysicalSize, Rgb8Pixel, SharedString, VecModel};

const SCALE: f32 = 2.0;

struct HeadlessPlatform {
    windows: RefCell<Vec<Rc<MinimalSoftwareWindow>>>,
}

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        self.windows.borrow_mut().push(Rc::clone(&window));
        Ok(window)
    }
}

fn render(window: &slint::Window, logical: (u32, u32), path: &Path) -> Result<(), Box<dyn Error>> {
    window.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: SCALE,
    });
    window.set_size(PhysicalSize::new(logical.0 * 2, logical.1 * 2));
    for _ in 0..3 {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        let _ = window.take_snapshot();
    }
    let snapshot = window.take_snapshot()?;
    let bytes = snapshot
        .as_slice()
        .iter()
        .map(|pixel| Rgb8Pixel::new(pixel.r, pixel.g, pixel.b))
        .flat_map(|pixel| [pixel.r, pixel.g, pixel.b])
        .collect::<Vec<_>>();
    image::save_buffer(
        path,
        &bytes,
        snapshot.width(),
        snapshot.height(),
        image::ExtendedColorType::Rgb8,
    )?;
    println!("wrote {}", path.display());
    Ok(())
}

fn strings(values: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| SharedString::from(*value))
            .collect::<Vec<_>>(),
    ))
}

fn axis(id: &str, label: &str, choices: &[&str], index: i32) -> SiteSettingAxisRow {
    SiteSettingAxisRow {
        id: id.into(),
        label: label.into(),
        choices: strings(choices),
        choice_index: index,
    }
}

fn rule(pattern: &str, axis: &str, label: &str, source: &str) -> SiteSettingRuleRow {
    SiteSettingRuleRow {
        pattern: pattern.into(),
        axis: axis.into(),
        qualifier: "".into(),
        label: label.into(),
        source: source.into(),
    }
}

fn handler(scheme: &str, origin: &str, title: &str, is_default: bool) -> SiteHandlerRow {
    SiteHandlerRow {
        scheme: scheme.into(),
        origin: origin.into(),
        title: title.into(),
        is_default,
    }
}

fn fill(window: &SettingsWindow, with_site: bool) {
    window.set_section(section::SITE_SETTINGS);
    window.set_site_settings_defaults(ModelRc::new(VecModel::from(vec![
        axis("camera", "Camera", &["Ask", "Allow", "Block"], 0),
        axis("microphone", "Microphone", &["Ask", "Allow", "Block"], 0),
        axis("popups", "Popups", &["Allow", "Block"], 1),
        axis(
            "autoplay",
            "Autoplay",
            &["Allow", "Block with sound", "Block"],
            1,
        ),
        axis("zoom", "Zoom", &["50%", "75%", "100%", "125%", "150%"], 2),
        axis(
            "site_data",
            "Site data",
            &[
                "Follow the global setting",
                "Keep",
                "Clear on exit",
                "Forget on close",
                "Block",
            ],
            0,
        ),
    ])));
    window.set_site_settings_site(if with_site { "www.example.com" } else { "" }.into());
    window.set_site_settings_site_available(with_site);
    window.set_site_settings_site_rules(ModelRc::new(VecModel::from(if with_site {
        vec![
            rule("https://www.example.com", "zoom", "Zoom: 125%", "This site"),
            rule(
                "site:example.com",
                "camera",
                "Camera: Allow",
                "site:example.com",
            ),
            rule("*", "popups", "Popups: Block", "Your default"),
        ]
    } else {
        Vec::new()
    })));
    window.set_site_settings_site_choices(ModelRc::new(VecModel::from(if with_site {
        vec![
            axis(
                "camera",
                "Camera for this site",
                &["Ask", "Allow", "Block"],
                1,
            ),
            axis(
                "zoom",
                "Zoom for this site",
                &["50%", "75%", "100%", "125%", "150%"],
                3,
            ),
        ]
    } else {
        Vec::new()
    })));
    window.set_site_settings_handlers(ModelRc::new(VecModel::from(vec![
        handler("mailto", "https://mail.example.com", "Web Mail", true),
        handler("webcal", "https://calendar.example.com", "Calendar", false),
    ])));
}

fn main() -> Result<(), Box<dyn Error>> {
    let output = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: render_settings_site_settings <output directory>")?,
    );
    std::fs::create_dir_all(&output)?;
    slint::platform::set_platform(Box::new(HeadlessPlatform {
        windows: RefCell::default(),
    }))
    .map_err(|error| format!("{error:?}"))?;

    for (scheme, scheme_name) in [(ColorScheme::Light, "light"), (ColorScheme::Dark, "dark")] {
        for (name, with_site, height) in [("with-site", true, 1900_u32), ("no-site", false, 1500)] {
            for width in [560_u32, 900] {
                let window = SettingsWindow::new()?;
                window.set_forced_color_scheme(scheme);
                fill(&window, with_site);
                window.show()?;
                window
                    .window()
                    .dispatch_event(WindowEvent::ScaleFactorChanged {
                        scale_factor: SCALE,
                    });
                window
                    .window()
                    .set_size(PhysicalSize::new(width * 2, height * 2));
                render(
                    window.window(),
                    (width, height),
                    &output.join(format!("site-settings-{scheme_name}-{name}-{width}.png")),
                )?;
                window.hide()?;
            }
        }
    }
    Ok(())
}
