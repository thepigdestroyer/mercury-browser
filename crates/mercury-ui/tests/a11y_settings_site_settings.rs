// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The Site settings section, read the way an assistive technology reads it (lane
//! `site-settings-ui`): every control labelled, the reading order frozen in
//! `tests/a11y-snapshots/settings-site-settings.txt`, and each button's default action checked
//! to reach the callback the browser connects.
//!
//! `cargo test --release -p mercury-ui --features test-support --test a11y_settings_site_settings`;
//! bless the golden file with `MERCURY_A11Y_BLESS=1` in front of it.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::a11y;
use i_slint_backend_testing::AccessibleRole;
use mercury_ui::settings_sections::section;
use mercury_ui::{SettingsWindow, SiteHandlerRow, SiteSettingAxisRow, SiteSettingRuleRow};
use slint::{ModelRc, SharedString, VecModel};

use AccessibleRole as Role;

/// Tall enough that the whole section is on screen.
const WIDE: (f32, f32) = (900.0, 1900.0);

fn strings(values: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| SharedString::from(*value))
            .collect::<Vec<_>>(),
    ))
}

fn axis(id: &str, label: &str, index: i32) -> SiteSettingAxisRow {
    SiteSettingAxisRow {
        id: id.into(),
        label: label.into(),
        choices: strings(&["Ask", "Allow", "Block"]),
        choice_index: index,
    }
}

fn filled() -> SettingsWindow {
    let window = SettingsWindow::new().expect("a settings window");
    window.set_section(section::SITE_SETTINGS);
    window.set_site_settings_defaults(ModelRc::new(VecModel::from(vec![
        axis("camera", "Camera", 0),
        axis("microphone", "Microphone", 0),
    ])));
    window.set_site_settings_site("www.example.com".into());
    window.set_site_settings_site_available(true);
    window.set_site_settings_site_rules(ModelRc::new(VecModel::from(vec![
        SiteSettingRuleRow {
            pattern: "https://www.example.com".into(),
            axis: "zoom".into(),
            qualifier: "".into(),
            label: "Zoom: 125%".into(),
            source: "This site".into(),
        },
        SiteSettingRuleRow {
            pattern: "*".into(),
            axis: "popups".into(),
            qualifier: "".into(),
            label: "Popups: Block".into(),
            source: "Your default".into(),
        },
    ])));
    window.set_site_settings_site_choices(ModelRc::new(VecModel::from(vec![axis(
        "camera",
        "Camera for this site",
        1,
    )])));
    window.set_site_settings_handlers(ModelRc::new(VecModel::from(vec![
        SiteHandlerRow {
            scheme: "mailto".into(),
            origin: "https://mail.example.com".into(),
            title: "Web Mail".into(),
            is_default: true,
        },
        SiteHandlerRow {
            scheme: "webcal".into(),
            origin: "https://calendar.example.com".into(),
            title: "Calendar".into(),
            is_default: false,
        },
    ])));
    window
}

#[test]
fn the_site_settings_section_is_labelled_and_read_in_order() {
    a11y::init();
    let window = filled();
    a11y::open_window(&window, WIDE.0, WIDE.1);

    let nodes = a11y::reading_order(&window);

    a11y::assert_labelled(&nodes, "the Site settings section");
    a11y::assert_bounds(&nodes, WIDE);
    a11y::assert_snapshot("settings-site-settings", &nodes);
}

#[test]
fn the_buttons_reach_their_callbacks() {
    a11y::init();
    let window = filled();
    a11y::open_window(&window, WIDE.0, WIDE.1);
    let pressed: Rc<RefCell<Vec<String>>> = Rc::default();
    let record = Rc::clone(&pressed);
    window.on_site_settings_rule_reset(move |pattern, axis, qualifier| {
        record
            .borrow_mut()
            .push(format!("reset {pattern} {axis} {qualifier}"));
    });
    let record = Rc::clone(&pressed);
    window.on_site_settings_handler_default(move |scheme, origin| {
        record
            .borrow_mut()
            .push(format!("default {scheme} {origin}"));
    });
    let record = Rc::clone(&pressed);
    window.on_site_settings_handler_remove(move |scheme, origin| {
        record
            .borrow_mut()
            .push(format!("remove {scheme} {origin}"));
    });

    a11y::control(&window, Role::Button, "Reset Zoom: 125%").invoke_accessible_default_action();
    a11y::control(
        &window,
        Role::Button,
        "Make Calendar the default for webcal",
    )
    .invoke_accessible_default_action();
    a11y::control(&window, Role::Button, "Remove Web Mail for mailto")
        .invoke_accessible_default_action();

    assert_eq!(
        *pressed.borrow(),
        [
            "reset https://www.example.com zoom ",
            "default webcal https://calendar.example.com",
            "remove mailto https://mail.example.com",
        ]
    );
}

#[test]
fn the_combo_of_a_setting_shows_its_value() {
    a11y::init();
    let window = filled();
    a11y::open_window(&window, WIDE.0, WIDE.1);

    let camera = a11y::control(&window, Role::Combobox, "Camera");
    assert_eq!(camera.accessible_value().as_deref(), Some("Ask"));
    let site = a11y::control(&window, Role::Combobox, "Camera for this site");
    assert_eq!(site.accessible_value().as_deref(), Some("Allow"));
}
