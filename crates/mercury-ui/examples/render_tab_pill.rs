// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Draws the tab pill in each of its states as PNG files, light and dark, without a window:
//!
//! ```text
//! cargo run -p mercury-ui --example render_tab_pill -- <output directory>
//! ```
//!
//! The software renderer draws no shadows; the app does.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use mercury_appearance::group_colour::PRESETS;
use mercury_ui::tab_pill::{Chosen, Group, LOOSE, Menu, Rows, Tab, TabPill};
use mercury_ui::{ChromePalette, ChromeTheme, PillBridge, TabPillPreview};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};

const SCALE: f32 = 2.0;

struct HeadlessPlatform;

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

fn group(id: i32, name: &str, colour: &str) -> Group {
    Group {
        id,
        name: name.into(),
        colour: colour.into(),
        key: name.chars().next(),
    }
}

fn tab(id: i32, group: i32, title: &str, host: &str) -> Tab {
    Tab {
        id,
        group,
        title: title.into(),
        host: host.into(),
        ..Tab::default()
    }
}

/// Four groups, with the second one's first tab in front.
fn everyday() -> Rows {
    let mut tabs = vec![
        tab(1, 1, "Inbox (3)", "mail.example.com"),
        tab(2, 2, "Mercury (planet) - Wikipedia", "en.wikipedia.org"),
        tab(3, 2, "Mercury - NASA Science", "science.nasa.gov"),
        tab(4, 2, "BepiColombo - ESA", "www.esa.int"),
        tab(
            5,
            2,
            "MESSENGER - Johns Hopkins APL",
            "messenger.jhuapl.edu",
        ),
        tab(6, 3, "Desk lamps", "shop.example.com"),
        tab(7, 4, "Long reads", "news.example.org"),
    ];
    tabs[1].active = true;
    Rows {
        groups: vec![
            group(1, "Work", "brown"),
            group(2, "Research", "slate"),
            group(3, "Shopping", "amber"),
            group(4, "Reading", "blue"),
        ],
        tabs,
        ..Rows::default()
    }
}

/// A new window: no groups, one tab.
fn fresh() -> Rows {
    let mut first = tab(1, LOOSE, "", "");
    first.active = true;
    Rows {
        tabs: vec![first],
        ..Rows::default()
    }
}

/// A group of every colour, one with a colour of the user's own, loose tabs, and a long list.
fn crowded() -> Rows {
    let mut groups: Vec<Group> = (1..)
        .zip(&PRESETS)
        .map(|(id, preset)| group(id, preset.name, preset.id))
        .collect();
    groups.push(group(40, "My very own colour with a long name", "#d2452b"));
    let mut tabs: Vec<Tab> = groups
        .iter()
        .map(|group| tab(group.id, group.id, &group.name, "example.com"))
        .collect();
    tabs.push(tab(90, LOOSE, "A loose tab", "example.net"));
    tabs.extend((100..124).map(|id| {
        let title = format!("Page {id} of a list that has far more tabs than there is room for");
        tab(id, 40, &title, "a-long-subdomain.documentation.example.com")
    }));
    let last = tabs.len() - 1;
    tabs[last].active = true;
    tabs[last - 1].audible = true;
    tabs[last - 2].muted = true;
    tabs[last - 3].loading = true;
    tabs[2].audible = true;
    Rows {
        groups,
        tabs,
        ..Rows::default()
    }
}

type Pose = fn(&TabPillPreview, &TabPill);

fn point_at(window: &TabPillPreview, x: f32, y: f32) {
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    std::thread::sleep(Duration::from_millis(450));
}

/// A picture's name, the size of its window, its rows and what is done before it is taken.
type Picture = (&'static str, (f32, f32), fn() -> Rows, Pose);

const POSES: &[Picture] = &[
    ("closed", (1000.0, 640.0), everyday, |_, _| {}),
    ("tabs", (1000.0, 640.0), everyday, |window, pill| {
        pill.open_tabs(&window.global::<PillBridge>());
    }),
    (
        "tabs-pointed-at",
        (1000.0, 640.0),
        everyday,
        |window, pill| {
            pill.open_tabs(&window.global::<PillBridge>());
            point_at(window, 500.0, 380.0);
        },
    ),
    (
        "planet-pointed-at",
        (1000.0, 640.0),
        everyday,
        |window, _| {
            point_at(window, 583.0, 584.0);
        },
    ),
    ("small", (1000.0, 640.0), everyday, |window, _| {
        window.global::<PillBridge>().set_resting(true);
    }),
    ("group-menu", (1000.0, 640.0), everyday, |window, pill| {
        pill.open_menu(&window.global::<PillBridge>(), Menu::Group(2));
    }),
    ("tab-menu", (1000.0, 640.0), everyday, |window, pill| {
        pill.open_menu(&window.global::<PillBridge>(), Menu::Tab(3));
    }),
    ("keys", (1000.0, 640.0), everyday, |window, pill| {
        let chosen = Chosen {
            group: Some(2),
            tab: Some(3),
        };
        pill.show_keys(&window.global::<PillBridge>(), Some(chosen));
    }),
    ("fresh", (1000.0, 640.0), fresh, |_, _| {}),
    ("fresh-tabs", (1000.0, 640.0), fresh, |window, pill| {
        pill.open_tabs(&window.global::<PillBridge>());
    }),
    ("crowded", (720.0, 560.0), crowded, |window, pill| {
        pill.open_tabs(&window.global::<PillBridge>());
    }),
    (
        "crowded-tab-menu",
        (720.0, 560.0),
        crowded,
        |window, pill| {
            pill.open_menu(&window.global::<PillBridge>(), Menu::Tab(100));
        },
    ),
    ("crowded-small", (720.0, 560.0), crowded, |window, _| {
        window.global::<PillBridge>().set_resting(true);
    }),
];

fn draw(window: &slint::Window, path: &Path) -> Result<(), Box<dyn Error>> {
    // Each pass settles what the last one's layout changed.
    for _ in 0..4 {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.take_snapshot()?;
    }
    let picture = window.take_snapshot()?;
    image::save_buffer(
        path,
        picture.as_bytes(),
        picture.width(),
        picture.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    println!("wrote {}", path.display());
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let output = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: render_tab_pill <output directory>")?,
    );
    std::fs::create_dir_all(&output)?;
    slint::platform::set_platform(Box::new(HeadlessPlatform))
        .map_err(|error| format!("{error:?}"))?;

    for (dark, theme) in [(false, ChromeTheme::Light), (true, ChromeTheme::Dark)] {
        for (name, (width, height), rows, pose) in POSES {
            let window = TabPillPreview::new()?;
            window
                .window()
                .dispatch_event(WindowEvent::ScaleFactorChanged {
                    scale_factor: SCALE,
                });
            window.window().set_size(PhysicalSize::new(
                (width * SCALE) as u32,
                (height * SCALE) as u32,
            ));
            window.global::<ChromePalette>().set_theme(theme);
            let bridge = window.global::<PillBridge>();
            bridge.set_reduce_motion(true);
            let pill = TabPill::install(&bridge);
            let rows = Rows {
                dark,
                scale: SCALE,
                ..rows()
            };
            pill.set_rows(&bridge, rows);
            window.show()?;
            window.window().take_snapshot()?;
            pose(&window, &pill);
            let tag = if dark { "dark" } else { "light" };
            draw(window.window(), &output.join(format!("{name}-{tag}.png")))?;
            window.hide()?;
        }
    }
    Ok(())
}
