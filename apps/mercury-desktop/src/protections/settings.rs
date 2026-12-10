// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The Settings Privacy block's protections part: it shows `Settings.protection` and applies
//! what the user chooses there (protections-ui). The engine is told through the settings
//! subscription in the parent module, not here; the window is shown the stored values again
//! after each change.

use std::rc::Weak;

use mercury_settings::Settings;
use mercury_ui::SettingsWindow;
use slint::{ModelRc, VecModel};

use super::view;
use crate::settings::SettingsHandle;

/// Shows the protection settings in the window.
pub(crate) fn fill(window: &SettingsWindow, settings: &Settings) {
    window.set_protection_level_index(view::level_index(settings.protection.level));
    window.set_protection_rows(ModelRc::new(VecModel::from(view::protection_rows(
        &settings.protection,
    ))));
    window.set_protection_lna_index(view::lna_index(settings.protection.lna));
    window.set_protection_compat_baseline(settings.protection.compat_baseline);
    window.set_protection_compat_convenience(settings.protection.compat_convenience);
    window.set_protection_gpc(settings.protection.gpc);
    window.set_protection_block_cookies(settings.privacy.block_third_party_cookies);
    window.set_protection_week_blocked(i32::try_from(super::week_total()).unwrap_or(i32::MAX));
}

/// Applies what the user does in the block.
pub(crate) fn connect(window: &SettingsWindow, handle: Weak<SettingsHandle>) {
    let level_handle = handle.clone();
    window.on_protection_level_chosen(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = level_handle.upgrade() {
            handle.update(|settings| {
                settings.protection.level = view::level_at(index);
            });
            crate::settings::protections_changed();
        }
    });

    let category_handle = handle.clone();
    window.on_protection_category_chosen(move |id, index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(category) = view::category_with_id(&id) else {
            return;
        };
        if let Some(handle) = category_handle.upgrade() {
            handle.update(|settings| {
                settings.protection.level = mercury_protection::ProtectionLevel::Custom;
                settings.protection.custom = settings
                    .protection
                    .custom
                    .with(category, view::setting_at(index));
            });
            crate::settings::protections_changed();
        }
    });

    let lna_handle = handle.clone();
    window.on_protection_lna_chosen(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = lna_handle.upgrade() {
            handle.update(|settings| {
                settings.protection.lna = view::lna_at(index);
            });
            crate::settings::protections_changed();
        }
    });

    let compat_handle = handle.clone();
    window.on_protection_compat_changed(move |list, on| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = compat_handle.upgrade() {
            handle.update(|settings| match list.as_str() {
                "baseline" => settings.protection.compat_baseline = on,
                "convenience" => settings.protection.compat_convenience = on,
                _ => log::warn!("settings window: unknown compatibility list {list}"),
            });
            crate::settings::protections_changed();
        }
    });

    let gpc_handle = handle.clone();
    window.on_protection_gpc_toggled(move |on| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = gpc_handle.upgrade() {
            handle.update(|settings| settings.protection.gpc = on);
            crate::settings::protections_changed();
        }
    });

    let cookies_handle = handle.clone();
    window.on_protection_block_cookies_toggled(move |on| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = cookies_handle.upgrade() {
            handle.update(|settings| settings.privacy.block_third_party_cookies = on);
            crate::settings::protections_changed();
        }
    });

    window.on_protection_reset_data(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        super::reset_data();
    });
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use mercury_protection::{Category, LnaPolicy, ProtectionLevel, Setting};

    use super::*;
    use crate::settings::tests::init_slint;

    fn window_and_handle() -> (SettingsWindow, Rc<SettingsHandle>) {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = SettingsWindow::new().expect("a window");
        fill(&window, &handle.settings());
        connect(&window, Rc::downgrade(&handle));
        (window, handle)
    }

    #[test]
    fn every_control_edits_the_protection_settings() {
        let (window, handle) = window_and_handle();

        window.invoke_protection_level_chosen(1);
        assert_eq!(
            handle.settings().protection.level,
            ProtectionLevel::Strict
        );

        // A chip of the Custom table edits its category (and switches to Custom).
        window.invoke_protection_category_chosen("ads_and_trackers".into(), 0);
        let protection = handle.settings().protection;
        assert_eq!(protection.level, ProtectionLevel::Custom);
        assert_eq!(
            protection.custom.get(Category::AdsAndTrackers),
            Setting::Off
        );

        window.invoke_protection_lna_chosen(1);
        assert_eq!(handle.settings().protection.lna, LnaPolicy::Ask);

        window.invoke_protection_compat_changed("baseline".into(), false);
        assert!(!handle.settings().protection.compat_baseline);
        window.invoke_protection_compat_changed("convenience".into(), true);
        assert!(handle.settings().protection.compat_convenience);

        window.invoke_protection_gpc_toggled(false);
        assert!(!handle.settings().protection.gpc);

        window.invoke_protection_block_cookies_toggled(false);
        assert!(!handle.settings().privacy.block_third_party_cookies);
    }

    #[test]
    fn resetting_from_the_block_empties_what_it_can() {
        let (window, handle) = window_and_handle();
        // It does not touch the level and the switches.
        window.invoke_protection_level_chosen(1);
        window.invoke_protection_reset_data();
        assert_eq!(
            handle.settings().protection.level,
            ProtectionLevel::Strict,
            "the reset removes the counts and exceptions, not the settings"
        );
    }
}
