// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Renders the protections chrome with Slint's software renderer: the shield in the address
//! bar and its panel, in each appearance. Set `MERCURY_UI_RENDER_DIR` to keep the PNGs.
//!
//! `cargo test --release -p mercury-ui --all-features --test render_shields`

use std::path::PathBuf;

use mercury_ui::{
    BrowserTab, ChromePalette, ChromeTheme, MainWindow, ShieldCategoryRow, ShieldHostRow,
    ShieldsView, TabAudioState,
};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Image, LogicalSize, ModelRc, SharedPixelBuffer, VecModel};

struct SoftwarePlatform;

impl Platform for SoftwarePlatform {
    fn create_window_adapter(
        &self,
    ) -> Result<std::rc::Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

const THEMES: [(ChromeTheme, &str); 3] = [
    (ChromeTheme::Light, "light"),
    (ChromeTheme::Dark, "dark"),
    (ChromeTheme::System, "system"),
];

fn save(pixels: &SharedPixelBuffer<slint::Rgba8Pixel>, name: &str) {
    let directory = std::env::var_os("MERCURY_UI_RENDER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    image::save_buffer_with_format(
        directory.join(name),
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

fn window(theme: ChromeTheme) -> MainWindow {
    let window = MainWindow::new().expect("the main window can be created");
    window.global::<ChromePalette>().set_theme(theme);
    window.window().set_size(LogicalSize::new(900.0, 600.0));
    window.set_tabs(ModelRc::new(VecModel::from(vec![BrowserTab {
        title: "Example".into(),
        icon: Image::default(),
        has_icon: false,
        active: true,
        loading: false,
        id: 1,
        pinned: false,
        url: "https://example.com/".into(),
        audio: TabAudioState::Silent,
        ..Default::default()
    }])));
    window.set_is_new_tab(false);
    window.set_web_view_visible(true);
    window.set_address("https://example.com/".into());
    window
}

/// What the desktop builds for a page with an exception and many blocks: all nine categories
/// and a host list long enough that the panel has to scroll.
fn shields() -> ShieldsView {
    let category_names = [
        ("ads_and_trackers", "Ads and trackers"),
        ("social_trackers", "Social trackers"),
        ("cross_site_cookies", "Cross-site cookies"),
        ("fingerprinting", "Fingerprinting protection"),
        ("cryptominers", "Cryptominers"),
        ("cookie_banners", "Cookie banners"),
        ("bounce_tracking", "Bounce tracking"),
        ("url_cleaning", "Tracking parameters"),
        ("local_network", "Local network"),
    ];
    ShieldsView {
        available: true,
        site: "example.com".into(),
        shields_down: false,
        level_index: 0,
        blocked: 7,
        week: 42,
        has_exception: true,
        categories: ModelRc::new(VecModel::from(
            category_names
                .into_iter()
                .enumerate()
                .map(|(index, (id, name))| ShieldCategoryRow {
                    id: id.into(),
                    name: name.into(),
                    state: if index == 2 { "Off" } else { "Standard" }.into(),
                    active: index != 2,
                    count: i32::try_from(index).unwrap_or(0) * 2,
                    overridden: index == 2,
                })
                .collect::<Vec<_>>(),
        )),
        hosts: ModelRc::new(VecModel::from(
            (0..50)
                .map(|index| ShieldHostRow {
                    host: format!("tracker-{index}.example").into(),
                    category: "Ads and trackers".into(),
                    count: index + 1,
                })
                .collect::<Vec<_>>(),
        )),
    }
}

#[test]
fn the_protections_chrome_renders() {
    slint::platform::set_platform(Box::new(SoftwarePlatform)).expect("no platform is set yet");
    for (theme, name) in THEMES {
        let window = window(theme);
        window.set_shields_view(shields());
        window.show().expect("the window can be shown");
        let pixels = window.window().take_snapshot().expect("the window renders");
        save(&pixels, &format!("shields-bar-{name}.png"));

        window.invoke_show_shields();
        let pixels = window.window().take_snapshot().expect("the window renders");
        save(&pixels, &format!("shields-panel-{name}.png"));
        // The count line and the rows are drawn on the popup's background: the panel is not blank.
        let panel = rgb(window.global::<ChromePalette>().get_popup_background());
        let different = (110..260)
            .flat_map(|y| (10..330).map(move |x| (x, y)))
            .any(|(x, y)| pixel(&pixels, x, y) != panel);
        assert!(different, "the panel has content: {name}");
        // The panel is under the shield, at the left of the window.
        assert_eq!(pixel(&pixels, 200, 160), panel, "{name}");
        // Escape closes it.
        window.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Escape.into(),
        });
        window.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Escape.into(),
        });
        let pixels = window.window().take_snapshot().expect("the window renders");
        assert_ne!(pixel(&pixels, 200, 160), panel, "{name}");
        window.hide().expect("the window can be hidden");
    }
}
