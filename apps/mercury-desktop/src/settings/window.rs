// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The settings window: a separate native window built from `SettingsWindow`, created when it
//! is opened and dropped when it is closed.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use mercury_settings::{Settings, Theme, builtin_engines};
use mercury_ui::{FileActionRow, SavedGroupRow, SearchEngineRow, SettingsWindow};
use slint::language::ColorScheme as SlintColorScheme;
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use talaria_core::BrowserController;

use crate::platform::login_item::{self, LoginItemRow, LoginItemStatus, set_login_item};
use crate::platform::system_settings::{self, SettingsPane};

use super::{SettingsHandle, edit};

/// The open settings window, if any, and the search engine being edited in it.
#[derive(Default)]
pub(crate) struct SettingsWindowSlot {
    pub(super) window: RefCell<Option<SettingsWindow>>,
    /// `Some(None)` while adding an engine, `Some(Some(id))` while editing one.
    editing: RefCell<Option<Option<String>>>,
}

impl SettingsWindowSlot {
    /// Hides and drops the window. Never call it from one of the window's own callbacks
    /// directly; `close_later` does that safely.
    pub(crate) fn close(&self) {
        if let Some(window) = self.window.borrow_mut().take()
            && let Err(error) = window.hide()
        {
            log::warn!("could not hide the settings window: {error}");
        }
        self.editing.borrow_mut().take();
        crate::passwords::settings_window_closed(); // passwords-ui
    }
}

/// Opens the settings window, or brings it forward if it is open.
pub(crate) fn show(handle: &Rc<SettingsHandle>, controller: &Rc<RefCell<BrowserController>>) {
    let slot = &handle.window;
    let visible = slot
        .window
        .borrow()
        .as_ref()
        .is_some_and(|window| window.window().is_visible());
    if visible {
        // Already open (Cmd+, again): bring it forward.
        if let Some(window) = slot.window.borrow().as_ref() {
            let _focused = window
                .window()
                .with_winit_window(|native| native.focus_window());
        }
        return;
    }
    slot.close();
    match SettingsWindow::new() {
        Ok(window) => {
            super::apply_chrome_theme(&window);
            connect(&window, Rc::downgrade(handle));
            super::site_settings_panel::connect(&window, Rc::downgrade(handle)); // site-settings
            crate::passwords::connect_settings_window(&window); // passwords-ui
            super::groups_panel::connect(&window, Rc::downgrade(handle)); // settings-ui
            crate::protections::settings::connect(&window, Rc::downgrade(handle)); // protections-ui
            // site-data: the Site data section
            let site_data =
                super::site_data_panel::connect(&window, &Rc::downgrade(handle), controller);
            super::site_data_panel::fill_engine_data(&window, &site_data, controller);
            fill_text_fields(&window, &handle.settings());
            fill_login_item(&window, &crate::platform::services().login_item.status());
            *slot.window.borrow_mut() = Some(window);
        }
        Err(error) => {
            log::error!("could not create the settings window: {error}");
            return;
        }
    }
    refresh(handle);
    if let Some(window) = slot.window.borrow().as_ref()
        && let Err(error) = window.show()
    {
        log::error!("could not show the settings window: {error}");
    }
}

/// Opens the window on the Privacy and security section (protections-ui: the shield's
/// "Settings…" button).
pub(crate) fn show_privacy(handle: &Rc<SettingsHandle>) {
    show(handle);
    if let Some(window) = handle.window.window.borrow().as_ref() {
        window.set_section(mercury_ui::settings_sections::section::PRIVACY);
    }
}

/// Shows the current settings in the window, if it is open. The text fields are filled only
/// when the window opens, so that nothing overwrites what the user is typing.
pub(crate) fn refresh(handle: &SettingsHandle) {
    if let Some(window) = handle.window.window.borrow().as_ref() {
        window.set_system_color_scheme(handle.system_color_scheme());
        fill(window, &handle.settings(), handle.save_problem());
        super::groups_panel::fill_tab_groups(handle, window); // settings-ui
        super::site_data_panel::fill_rules(window, &handle.settings()); // site-data
    }
}

/// Every value the window shows except the text fields.
pub(crate) fn fill(window: &SettingsWindow, settings: &Settings, save_problem: Option<String>) {
    window.set_forced_color_scheme(match settings.appearance.theme {
        Theme::System => SlintColorScheme::Unknown,
        Theme::Light => SlintColorScheme::Light,
        Theme::Dark => SlintColorScheme::Dark,
    });
    window.set_save_problem(save_problem.unwrap_or_default().into());
    super::groups_panel::fill_appearance(window, settings); // settings-ui

    window.set_startup_index(index_of(&edit::STARTUP_CHOICES, &settings.startup));
    window.set_pdf_index(index_of(&edit::PDF_CHOICES, &settings.web.pdf)); // pdf-viewer
    let engines = settings.search.engines();
    let builtin_ids = builtin_engines()
        .into_iter()
        .map(|engine| engine.id)
        .collect::<Vec<_>>();
    let chosen = settings.search.default_engine();
    window.set_engine_choices(strings(engines.iter().map(|engine| engine.name.clone())));
    window.set_engine_index(
        engines
            .iter()
            .position(|engine| engine.id == chosen.id)
            .map_or(0, to_i32),
    );
    window.set_engines(ModelRc::new(VecModel::from(
        engines
            .iter()
            .map(|engine| SearchEngineRow {
                id: engine.id.clone().into(),
                name: engine.name.clone().into(),
                keyword: engine.keyword.clone().into(),
                custom: !builtin_ids.contains(&engine.id),
            })
            .collect::<Vec<_>>(),
    )));
    window.set_can_add_engine(edit::can_add_engine(settings));
    window.set_search_suggestions(settings.search.suggestions);
    let zooms = edit::zoom_choices(settings.appearance.default_zoom_percent);
    window.set_zoom_choices(strings(zooms.iter().map(|zoom| format!("{zoom}%"))));
    window.set_zoom_index(
        zooms
            .iter()
            .position(|&zoom| zoom == settings.appearance.default_zoom_percent)
            .map_or(0, to_i32),
    );

    window.set_theme_index(index_of(&edit::THEME_CHOICES, &settings.appearance.theme));
    window.set_show_home_button(settings.appearance.show_home_button);
    window.set_show_bookmarks_bar(settings.appearance.show_bookmarks_bar);
    // tab-organise-1: the Tabs section
    window.set_new_tab_index(
        edit::NEW_TAB_CHOICES
            .iter()
            .position(|&choice| choice == settings.tabs.new_tab_position)
            .map_or(0, to_i32),
    );
    window.set_tabs_switch_to_new(settings.tabs.switch_to_new_tab);
    window.set_tabs_return_to_opener(settings.tabs.return_to_opener);
    window.set_auto_close_index(
        edit::AUTO_CLOSE_CHOICES
            .iter()
            .position(|&choice| choice == settings.tabs.auto_close_after)
            .map_or(0, to_i32),
    );
    window.set_saved_groups(ModelRc::new(VecModel::from(
        settings
            .tabs
            .saved_group_presets
            .iter()
            .map(|preset| SavedGroupRow {
                name: preset.name.clone().into(),
                colour: preset.colour.clone().into(),
                key: preset.key.clone().unwrap_or_default().into(),
            })
            .collect::<Vec<_>>(),
    )));
    // nav-basics
    window.set_command_click_opens_tab(settings.navigation.command_click_opens_tab);
    window.set_new_tab_becomes_active(settings.navigation.new_tab_becomes_active);
    window.set_warn_before_quitting(settings.navigation.warn_before_quitting);

    window.set_block_ads_and_trackers(settings.privacy.block_ads_and_trackers);
    // blocklists
    window.set_update_filter_lists(settings.privacy.update_filter_lists);
    crate::filter_lists::fill_settings_window(window);
    crate::protections::settings::fill(window, settings); // protections-ui
    window.set_block_popups(settings.privacy.block_popups);
    window.set_https_only(settings.privacy.https_only);
    window.set_clear_history_on_exit(settings.privacy.clear_on_exit.history);
    window.set_clear_cookies_on_exit(settings.privacy.clear_on_exit.cookies);
    window.set_clear_cache_on_exit(settings.privacy.clear_on_exit.cache);
    window.set_clear_browsing_data_available(true); // history lane

    window.set_ask_where_to_save(settings.downloads.ask_where_to_save);
    // downloads-safety
    window.set_download_keep_index(index_of(
        &edit::KEEP_FINISHED_CHOICES,
        &settings.downloads.keep_finished,
    ));
    window.set_file_action_rows(ModelRc::new(VecModel::from(
        settings
            .downloads
            .file_actions
            .iter()
            .map(|rule| FileActionRow {
                mime: rule.mime.clone().into(),
                action_index: index_of(&edit::FILE_ACTION_CHOICES, &rule.action),
            })
            .collect::<Vec<_>>(),
    )));

    window.set_offer_to_save_passwords(settings.passwords.offer_to_save);
    window.set_never_save_origins(strings(
        settings.passwords.never_save_origins.iter().cloned(),
    ));

    window.set_experimental_web_features(settings.web.experimental_web_features);
    window.set_gpu_canvas(settings.web.gpu_canvas);
    window.set_swipe_navigation(settings.web.swipe_navigation); // gestures
    super::site_settings_panel::fill(window); // site-settings
}

pub(crate) fn fill_text_fields(window: &SettingsWindow, settings: &Settings) {
    for name in edit::TEXT_FIELDS {
        set_text_field(window, name, edit::stored_text(settings, name).into());
    }
}

fn set_text_field(window: &SettingsWindow, name: &str, text: SharedString) {
    match name {
        "homepage" => window.set_homepage(text),
        "download-directory" => window.set_download_directory(text),
        "language" => window.set_language(text),
        _ => log::warn!("settings window: unknown field {name}"),
    }
}

fn set_problem(window: &SettingsWindow, name: &str, problem: SharedString) {
    match name {
        "homepage" => window.set_homepage_problem(problem),
        "download-directory" => window.set_download_directory_problem(problem),
        "language" => window.set_language_problem(problem),
        _ => log::warn!("settings window: unknown field {name}"),
    }
}

fn text_field(window: &SettingsWindow, name: &str) -> SharedString {
    match name {
        "homepage" => window.get_homepage(),
        "download-directory" => window.get_download_directory(),
        "language" => window.get_language(),
        _ => SharedString::new(),
    }
}

/// Commits every text field's current text (see `commit_text`).
pub(crate) fn commit_all_texts(handle: &SettingsHandle, window: &SettingsWindow) {
    for name in edit::TEXT_FIELDS {
        let text = text_field(window, name);
        commit_text(handle, window, name, &text);
    }
}

/// Applies a text field's value. Accepted, the field shows the form that was stored; refused,
/// it keeps the text and shows why.
fn commit_text(handle: &SettingsHandle, window: &SettingsWindow, name: &str, text: &str) {
    let mut result = Ok(());
    handle.update(|settings| result = edit::apply_text(settings, name, text));
    match result {
        Ok(()) => {
            set_text_field(
                window,
                name,
                edit::stored_text(&handle.settings(), name).into(),
            );
            set_problem(window, name, SharedString::new());
        }
        Err(problem) => set_problem(window, name, problem.into()),
    }
}

fn connect(window: &SettingsWindow, handle: Weak<SettingsHandle>) {
    // menus lane: reinstall Mercury's menu when this window becomes key
    #[cfg(target_os = "macos")]
    crate::menus::reinstall_when_key(window.window(), "the settings window became key");
    let toggled_handle = handle.clone();
    let toggled_window = window.as_weak();
    window.on_toggled(move |name, on| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        // macos-1: the login item is the system's; it is not a stored setting.
        if name == "open-at-login" {
            let service = crate::platform::services().login_item.clone();
            let outcome = set_login_item(&*service, on);
            match &outcome {
                crate::platform::login_item::LoginItemOutcome::Failed(message) => {
                    log::warn!("the login item was not changed: {message}");
                }
                _ => log::debug!("login item: {outcome:?}"),
            }
            if let Some(window) = toggled_window.upgrade() {
                fill_login_item(&window, &service.status());
            }
            return;
        }
        if let Some(handle) = toggled_handle.upgrade() {
            handle.update(|settings| {
                if !edit::apply_toggle(settings, &name, on) {
                    log::warn!("settings window: unknown check box {name}");
                }
            });
        }
    });

    let chosen_handle = handle.clone();
    window.on_chosen(move |name, index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(handle), Ok(index)) = (chosen_handle.upgrade(), usize::try_from(index)) else {
            return;
        };
        handle.update(|settings| {
            if !edit::apply_choice(settings, &name, index) {
                log::warn!("settings window: unknown choice {name} {index}");
            }
        });
    });

    // tab-organise-1: a saved group preset reopens around the browser's chosen tabs.
    let reopen_handle = handle.clone();
    window.on_reopen_saved_group(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(handle) = reopen_handle.upgrade() else {
            return;
        };
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let presets = handle.settings().tabs.saved_group_presets;
        let Some(controller) = handle.groups.controller() else {
            log::info!("saved groups: the browser is gone; the preset was not reopened");
            return;
        };
        let reopened = match controller.try_borrow_mut() {
            Ok(mut controller) => super::groups_panel::reopen_preset(
                &mut controller,
                &presets,
                index,
                std::time::SystemTime::now(),
            ),
            Err(_) => {
                log::info!("saved groups: the browser was busy; the preset was not reopened");
                return;
            }
        };
        match reopened {
            Ok(_) => {
                if let Some(main) = handle.main_window.borrow().upgrade() {
                    crate::ui_sync::sync_ui(&main, &controller.borrow());
                }
            }
            Err(error) => log::info!("saved groups: preset {index} did not reopen: {error}"),
        }
        refresh(&handle);
    });

    let text_handle = handle.clone();
    let text_window = window.as_weak();
    window.on_text_committed(move |name, text| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let (Some(handle), Some(window)) = (text_handle.upgrade(), text_window.upgrade()) {
            commit_text(&handle, &window, &name, &text);
        }
    });

    let commit_handle = handle.clone();
    let commit_window = window.as_weak();
    window.on_commit_texts(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let (Some(handle), Some(window)) = (commit_handle.upgrade(), commit_window.upgrade()) {
            commit_all_texts(&handle, &window);
        }
    });

    // The native close button: keep what was typed, then hide as usual.
    let close_request_handle = handle.clone();
    let close_request_window = window.as_weak();
    window.window().on_close_requested(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let (Some(handle), Some(window)) = (
            close_request_handle.upgrade(),
            close_request_window.upgrade(),
        ) {
            commit_all_texts(&handle, &window);
        }
        slint::CloseRequestResponse::HideWindow
    });

    let warning_window = window.as_weak();
    window.on_editor_url_edited(move |text| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = warning_window.upgrade() {
            window.set_editor_warning(edit::template_warning(&text).unwrap_or_default().into());
        }
    });

    window.on_quit_browser(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        // What the main window's quit shortcut does (`ShortcutAction::Quit`).
        if let Err(error) = slint::quit_event_loop() {
            log::warn!("could not quit: {error}");
        }
    });

    let reset_handle = handle.clone();
    window.on_reset_all_settings(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = reset_handle.upgrade() {
            handle.reset_to_defaults();
        }
    });

    let add_handle = handle.clone();
    let add_window = window.as_weak();
    window.on_add_engine(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(handle), Some(window)) = (add_handle.upgrade(), add_window.upgrade()) else {
            return;
        };
        *handle.window.editing.borrow_mut() = Some(None);
        open_editor(&window, "", "", "", "");
    });

    let edit_handle = handle.clone();
    let edit_window = window.as_weak();
    window.on_edit_engine(move |id| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(handle), Some(window)) = (edit_handle.upgrade(), edit_window.upgrade()) else {
            return;
        };
        let settings = handle.settings();
        let Some(engine) = settings
            .search
            .custom_engines
            .iter()
            .find(|engine| engine.id == id.as_str())
        else {
            return;
        };
        *handle.window.editing.borrow_mut() = Some(Some(engine.id.clone()));
        open_editor(
            &window,
            &engine.id,
            &engine.name,
            &engine.keyword,
            &engine.url_template,
        );
    });

    let remove_handle = handle.clone();
    window.on_remove_engine(move |id| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = remove_handle.upgrade() {
            handle.update(|settings| edit::remove_engine(settings, &id));
        }
    });

    let save_handle = handle.clone();
    let save_window = window.as_weak();
    window.on_save_engine(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(handle), Some(window)) = (save_handle.upgrade(), save_window.upgrade()) else {
            return;
        };
        let Some(editing) = handle.window.editing.borrow().clone() else {
            return;
        };
        let checked = edit::engine_from_form(
            &handle.settings(),
            editing.as_deref(),
            &window.get_editor_name(),
            &window.get_editor_keyword(),
            &window.get_editor_url(),
        );
        match checked {
            Ok(engine) => {
                handle.window.editing.borrow_mut().take();
                window.set_editor_open(false);
                window.set_editor_problem(SharedString::new());
                handle.update(|settings| edit::save_engine(settings, engine));
            }
            Err(problem) => window.set_editor_problem(problem.into()),
        }
    });

    let cancel_handle = handle.clone();
    let cancel_window = window.as_weak();
    window.on_cancel_engine(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = cancel_handle.upgrade() {
            handle.window.editing.borrow_mut().take();
        }
        if let Some(window) = cancel_window.upgrade() {
            window.set_editor_open(false);
            window.set_editor_problem(SharedString::new());
        }
    });

    // downloads-safety: the file-type table.
    let changed_handle = handle.clone();
    window.on_file_action_changed(move |index, action| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(handle), Ok(index), Ok(action)) = (
            changed_handle.upgrade(),
            usize::try_from(index),
            usize::try_from(action),
        ) else {
            return;
        };
        handle.update(|settings| {
            if !edit::set_file_action(settings, index, action) {
                log::warn!("settings window: no file-type row {index} or action {action}");
            }
        });
    });

    let remove_action_handle = handle.clone();
    window.on_remove_file_action(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(handle), Ok(index)) = (remove_action_handle.upgrade(), usize::try_from(index))
        else {
            return;
        };
        handle.update(|settings| {
            edit::remove_file_action(settings, index);
        });
    });

    let add_action_handle = handle.clone();
    let add_action_window = window.as_weak();
    window.on_add_file_action(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(handle), Some(window)) =
            (add_action_handle.upgrade(), add_action_window.upgrade())
        else {
            return;
        };
        let mime = window.get_new_file_action_mime().to_string();
        let Ok(action_index) = usize::try_from(window.get_new_file_action_index()) else {
            return;
        };
        let mut result = Ok(());
        handle.update(|settings| result = edit::add_file_action(settings, &mime, action_index));
        match result {
            Ok(()) => {
                window.set_new_file_action_mime(SharedString::new());
                window.set_file_action_problem(SharedString::new());
            }
            Err(problem) => window.set_file_action_problem(problem.into()),
        }
    });

    let never_save_handle = handle.clone();
    window.on_remove_never_save(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(handle), Ok(index)) = (never_save_handle.upgrade(), usize::try_from(index))
        else {
            return;
        };
        handle.update(|settings| {
            if index < settings.passwords.never_save_origins.len() {
                settings.passwords.never_save_origins.remove(index);
            }
        });
    });

    window.on_clear_browsing_data(clear_browsing_data);

    window.on_open_login_items_settings(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        system_settings::open_pane(SettingsPane::LoginItems);
    });

    // blocklists
    window.on_update_filter_lists_now(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        crate::filter_lists::update_now();
    });

    let close_handle = handle;
    window.on_close_settings(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let close_handle = close_handle.clone();
        // Dropping the window inside its own callback is not safe; do it right after.
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            let _slint = crate::callback_scope::InSlintCallback::enter();
            if let Some(handle) = close_handle.upgrade() {
                handle.close_settings_window();
            }
        });
    });
}

/// Shows the login item's state in the Settings row (macos-1).
fn fill_login_item(window: &SettingsWindow, status: &LoginItemStatus) {
    let LoginItemRow {
        checked,
        enabled,
        note,
        needs_approval_link,
    } = login_item::describe(status);
    window.set_open_at_login(checked);
    window.set_open_at_login_enabled(enabled);
    window.set_open_at_login_note(note.unwrap_or_default().into());
    window.set_open_at_login_needs_approval(needs_approval_link);
}

/// The history lane's seam: "Clear browsing data…" in the privacy section opens the browser
/// window's "Clear browsing data" dialog.
fn clear_browsing_data() {
    let _slint = crate::callback_scope::InSlintCallback::enter();
    crate::history_ui::show_clear_dialog();
}

fn open_editor(window: &SettingsWindow, id: &str, name: &str, keyword: &str, url: &str) {
    window.set_editor_id(id.into());
    window.set_editor_name(name.into());
    window.set_editor_keyword(keyword.into());
    window.set_editor_url(url.into());
    window.set_editor_problem(SharedString::new());
    window.set_editor_warning(edit::template_warning(url).unwrap_or_default().into());
    window.set_editor_open(true);
}

fn strings(values: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values.map(SharedString::from).collect::<Vec<_>>(),
    ))
}

fn index_of<T: PartialEq>(choices: &[T], value: &T) -> i32 {
    choices
        .iter()
        .position(|choice| choice == value)
        .map_or(0, to_i32)
}

fn to_i32(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

#[cfg(test)]
pub(super) mod tests {
    use i_slint_backend_testing::{AccessibleRole, ElementHandle};
    use mercury_settings::SearchEngine;
    use slint::platform::PointerEventButton;
    use std::rc::Rc;

    use super::super::tests::init_slint;
    use super::*;
    use crate::platform::login_item::LoginItemService;

    fn open(handle: &Rc<SettingsHandle>) -> SettingsWindow {
        // site-data: the window's Site data section reads the browser's controller.
        let controller = Rc::new(RefCell::new(BrowserController::default()));
        show(handle, &controller);
        let window = handle
            .window
            .window
            .borrow()
            .as_ref()
            .expect("the window is open")
            .clone_strong();
        window
            .window()
            .set_size(slint::LogicalSize::new(900.0, 1400.0));
        window
    }

    /// [`open`] for the other test modules of this crate's settings code.
    pub(crate) fn open_for_test(handle: &Rc<SettingsHandle>) -> SettingsWindow {
        open(handle)
    }

    /// The control labelled `label`; the text beside a control carries the same label.
    fn element(window: &SettingsWindow, label: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(window, label)
            .find(|element| element.accessible_role() != Some(AccessibleRole::Text))
            .unwrap_or_else(|| panic!("no control labelled {label:?}"))
    }

    #[test]
    fn a_check_box_follows_the_setting_after_the_user_has_clicked_it() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = open(&handle);
        element(&window, "Privacy and security").invoke_accessible_default_action();

        element(&window, "Block ads and trackers").mock_single_click(PointerEventButton::Left);
        assert!(!handle.settings().privacy.block_ads_and_trackers);
        assert_eq!(
            element(&window, "Block ads and trackers").accessible_checked(),
            Some(false)
        );

        handle.update(|settings| settings.privacy.block_ads_and_trackers = true);

        assert_eq!(
            element(&window, "Block ads and trackers").accessible_checked(),
            Some(true)
        );
    }

    #[test]
    fn the_engine_choice_follows_when_the_chosen_engine_is_removed() {
        init_slint();
        let handle = SettingsHandle::start(None);
        handle.update(|settings| {
            settings.search.custom_engines.push(SearchEngine {
                id: "custom-docs".to_owned(),
                name: "Docs".to_owned(),
                keyword: String::new(),
                url_template: "https://docs.test/?q={searchTerms}".to_owned(),
                suggest_template: None,
            });
            settings.search.default_engine = "custom-docs".to_owned();
        });
        let window = open(&handle);
        assert_eq!(
            element(&window, "Search engine")
                .accessible_value()
                .as_deref(),
            Some("Docs")
        );

        element(&window, "Remove Docs").mock_single_click(PointerEventButton::Left);

        assert_eq!(handle.settings().search.default_engine, "duckduckgo");
        assert_eq!(
            element(&window, "Search engine")
                .accessible_value()
                .as_deref(),
            Some("DuckDuckGo")
        );
    }

    #[test]
    fn a_typed_home_page_survives_a_section_change_in_its_stored_form() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = open(&handle);

        element(&window, "Home page").set_accessible_value("example.org");
        assert_eq!(
            handle.settings().homepage,
            "",
            "nothing is saved while typing"
        );
        element(&window, "Appearance").mock_single_click(PointerEventButton::Left);
        element(&window, "General").mock_single_click(PointerEventButton::Left);

        assert_eq!(handle.settings().homepage, "https://example.org/");
        assert_eq!(
            element(&window, "Home page").accessible_value().as_deref(),
            Some("https://example.org/")
        );
        assert_eq!(window.get_homepage_problem(), "");
    }

    #[test]
    fn a_refused_home_page_keeps_its_text_and_says_why() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = open(&handle);

        element(&window, "Home page").set_accessible_value("ftp://files.test/");
        element(&window, "Appearance").invoke_accessible_default_action();
        element(&window, "General").invoke_accessible_default_action();

        assert_eq!(handle.settings().homepage, "");
        assert_eq!(
            element(&window, "Home page").accessible_value().as_deref(),
            Some("ftp://files.test/")
        );
        assert_ne!(window.get_homepage_problem(), "");
    }

    #[test]
    fn sections_are_tabs_reachable_by_their_names() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = open(&handle);
        let downloads = element(&window, "Downloads");

        assert_eq!(downloads.accessible_role(), Some(AccessibleRole::Tab));
        downloads.invoke_accessible_default_action();

        assert_eq!(
            window.get_section(),
            mercury_ui::settings_sections::section::DOWNLOADS
        );
        assert_eq!(downloads.accessible_item_selected(), Some(true));
    }

    #[test]
    fn typed_text_is_kept_when_the_browser_window_closes_the_settings() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = open(&handle);
        element(&window, "Home page").set_accessible_value("example.org");

        handle.close_settings_window();

        assert_eq!(handle.settings().homepage, "https://example.org/");
        assert!(handle.window.window.borrow().is_none());
    }

    #[test]
    fn typed_text_is_kept_when_the_native_close_button_is_used() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = open(&handle);
        element(&window, "Home page").set_accessible_value("example.org");

        window
            .window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);

        assert_eq!(handle.settings().homepage, "https://example.org/");
        assert!(!window.window().is_visible());
    }

    #[test]
    fn typed_text_is_saved_at_quit() {
        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        let handle = SettingsHandle::start(Some(directory.path()));
        let window = open(&handle);
        element(&window, "Advanced").invoke_accessible_default_action();
        element(&window, "Language").set_accessible_value("pt-BR");
        drop(window);

        handle.finish_run(std::time::Instant::now() + crate::post_run::FINAL_SAVES_BUDGET);

        let saved = std::fs::read_to_string(directory.path().join("settings.json"))
            .expect("a settings file");
        assert!(saved.contains(r#""language": "pt-BR""#), "{saved}");
    }

    #[test]
    fn the_settings_window_takes_the_chrome_theme_and_follows_it() {
        init_slint();
        let handle = SettingsHandle::start(None);
        handle.update(|settings| settings.appearance.theme = mercury_settings::Theme::Light);
        let window = open(&handle);
        let theme =
            |window: &SettingsWindow| window.global::<mercury_ui::ChromePalette>().get_theme();
        assert_eq!(theme(&window), mercury_ui::ChromeTheme::Light);

        handle.update(|settings| settings.appearance.theme = mercury_settings::Theme::Dark);

        assert_eq!(theme(&window), mercury_ui::ChromeTheme::Dark);
    }

    // blocklists
    #[test]
    fn the_filter_list_switch_follows_the_setting_and_the_status_is_shown() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = open(&handle);
        element(&window, "Privacy and security").invoke_accessible_default_action();

        element(&window, "Update filter lists automatically")
            .mock_single_click(PointerEventButton::Left);
        assert!(!handle.settings().privacy.update_filter_lists);

        handle.update(|settings| settings.privacy.update_filter_lists = true);
        assert_eq!(
            element(&window, "Update filter lists automatically").accessible_checked(),
            Some(true)
        );
        // No service runs in this test: nothing is known yet, and "Update now" is offered.
        assert!(
            window
                .get_filter_lists_status()
                .starts_with("Not updated yet")
        );
        assert!(window.get_filter_lists_can_update());
    }

    /// Presses and releases `text` on the window, as the keyboard does.
    fn type_text(window: &SettingsWindow, text: &str) {
        use slint::platform::WindowEvent;
        let text = SharedString::from(text);
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }

    fn group_keys(controller: &Rc<RefCell<talaria_core::BrowserController>>) -> Vec<Option<char>> {
        controller
            .borrow()
            .groups()
            .iter()
            .map(|group| group.key.map(talaria_core::GroupKey::letter))
            .collect()
    }

    #[test]
    fn the_connected_sections_edit_the_browsers_groups_through_a_real_window() {
        use mercury_ui::TabGroupsUi;
        use mercury_ui::settings_sections::section;
        use slint::Model;
        use talaria_core::BrowserController;

        init_slint();
        let handle = SettingsHandle::start(None);
        let controller = Rc::new(RefCell::new(BrowserController::default()));
        let make_group = |name: &str, at: u64| {
            let mut controller = controller.borrow_mut();
            let tab = if at == 0 {
                controller.active_tab_id()
            } else {
                controller.open_tab()
            };
            controller
                .create_group(
                    &[tab],
                    Some(name),
                    None,
                    std::time::UNIX_EPOCH + std::time::Duration::from_secs(at),
                )
                .expect("a group");
        };
        make_group("Group 1", 0);
        make_group("Group 2", 1);
        handle.groups.set_controller(&controller);
        let window = open(&handle);
        let rows = |window: &SettingsWindow| window.global::<TabGroupsUi>().get_rows().row_count();
        assert_eq!(rows(&window), 2, "the window was filled when it opened");

        // A group made while the settings window was open appears when the section is opened:
        // choosing it fires `opened()`, which starts a fresh panel and refreshes it.
        make_group("Group 3", 2);
        assert_eq!(rows(&window), 2);
        window.set_section(section::TAB_GROUPS);
        element(&window, "Key for Group 3");
        assert_eq!(rows(&window), 3);
        assert_eq!(group_keys(&controller), [Some('A'), Some('S'), Some('D')]);

        // A letter another group holds: nothing changes, the row says so.
        element(&window, "Key for Group 3").mock_single_click(PointerEventButton::Left);
        type_text(&window, "a");
        assert_eq!(group_keys(&controller), [Some('A'), Some('S'), Some('D')]);
        assert_eq!(
            element(&window, "Key for Group 3")
                .accessible_description()
                .map(String::from),
            Some("A is already Group 1's key.".to_owned())
        );

        // Swap goes to the controller, and the table shows the new keys.
        element(&window, "Swap keys for Group 3").invoke_accessible_default_action();
        assert_eq!(group_keys(&controller), [Some('D'), Some('S'), Some('A')]);
        let letters: Vec<String> = window
            .global::<TabGroupsUi>()
            .get_rows()
            .iter()
            .map(|row| row.letter.to_string())
            .collect();
        assert_eq!(letters, ["D", "S", "A"]);

        // The keyboard focus stayed in the cap through both refreshes: the next key lands there.
        type_text(&window, "z");
        assert_eq!(group_keys(&controller), [Some('D'), Some('S'), Some('Z')]);

        // A key setting of the section goes through the settings, not the controller.
        element(&window, "Show keys beside names").invoke_accessible_default_action();
        assert!(
            !handle
                .settings()
                .appearance
                .tab_groups
                .keys
                .show_beside_names
        );

        // And an Appearance choice: Classic.
        window.set_section(section::APPEARANCE);
        element(&window, "Classic").invoke_accessible_default_action();
        assert_eq!(
            handle.settings().appearance.layout,
            mercury_settings::LAYOUT_CLASSIC
        );
    }

    #[test]
    fn a_saved_group_preset_reopens_from_the_settings_window() {
        use mercury_ui::settings_sections::section;
        use talaria_core::BrowserController;

        init_slint();
        let handle = SettingsHandle::start(None);
        handle.update(|settings| {
            settings
                .tabs
                .saved_group_presets
                .push(mercury_settings::SavedGroupPreset {
                    name: "Work".to_owned(),
                    colour: "mint".to_owned(),
                    key: Some("A".to_owned()),
                });
        });
        let controller = Rc::new(RefCell::new(BrowserController::default()));
        handle.groups.set_controller(&controller);
        let window = open(&handle);
        window.set_section(section::TABS);

        element(&window, "Reopen saved group Work").invoke_accessible_default_action();

        let controller = controller.borrow();
        let group = controller
            .groups()
            .first()
            .expect("the preset made a group");
        assert_eq!(group.name, "Work");
        assert_eq!(group.colour.to_name(), "mint");
        assert_eq!(group.key.map(talaria_core::GroupKey::letter), Some('A'));
        assert_eq!(
            controller.group_tabs(group.id),
            [controller.active_tab_id()]
        );
    }
    fn install_services(services: &crate::platform::PlatformServices) {
        crate::platform::attach_services(Rc::new(crate::platform::PlatformServices {
            login_item: services.login_item.clone(),
            ..crate::platform::PlatformServices::fakes().0
        }));
    }

    #[test]
    fn the_login_check_box_registers_through_the_fake() {
        init_slint();
        let fake = Rc::new(crate::platform::login_item::FakeLoginItem::new(
            crate::platform::login_item::LoginItemStatus::NotRegistered,
        ));
        crate::platform::attach_services(Rc::new(crate::platform::PlatformServices {
            login_item: fake.clone(),
            ..crate::platform::PlatformServices::fakes().0
        }));
        let handle = SettingsHandle::start(None);
        let settings_before = handle.settings();
        let window = open(&handle);

        element(&window, "Open Mercury Browser at login")
            .mock_single_click(PointerEventButton::Left);

        assert_eq!(fake.calls(), vec!["register"]);
        assert_eq!(
            fake.status(),
            crate::platform::login_item::LoginItemStatus::Enabled
        );
        assert!(window.get_open_at_login());
        // The setting is not stored: the settings are unchanged.
        assert_eq!(handle.settings(), settings_before);
    }

    #[test]
    fn the_login_check_box_is_disabled_when_unavailable() {
        init_slint();
        let fake = Rc::new(crate::platform::login_item::FakeLoginItem::new(
            crate::platform::login_item::LoginItemStatus::Unavailable("automated run"),
        ));
        crate::platform::attach_services(Rc::new(crate::platform::PlatformServices {
            login_item: fake.clone(),
            ..crate::platform::PlatformServices::fakes().0
        }));
        let handle = SettingsHandle::start(None);
        let window = open(&handle);

        let check_box = element(&window, "Open Mercury Browser at login");
        assert_eq!(check_box.accessible_role(), Some(AccessibleRole::Checkbox));
        check_box.mock_single_click(PointerEventButton::Left);

        assert!(fake.calls().is_empty());
        assert_eq!(window.get_open_at_login_note(), "automated run");
    }
}
