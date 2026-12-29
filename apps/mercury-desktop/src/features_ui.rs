// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Unified desktop window controller for Mercury Tools (`FeaturesWindow`):
//! Workspaces, Containers, Toolbar Customisation, Reading List, Boosts & Page Extras,
//! Autofill, Backup & Profiles & Web Apps, and Passkeys & Extensions & Spotlight.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use mercury_containers::{ContainerColor, ContainerIcon, ContainerId};
use mercury_ui::{
    AutofillProfileRowUi, BookmarkletRowUi, BoostRowUi, BrowserProfileRowUi, ContainerItemUi,
    ExtensionRowUi, FeaturesWindow, PageNoteUi, PageWatchRowUi, PasskeyRowUi, ReadingListRowUi,
    ToolbarItemUi, WebAppRowUi, WorkspaceItemUi,
};
use mercury_workspaces::{WorkspaceIcon, WorkspaceId};
use slint::{Color, ComponentHandle, ModelRc, VecModel};
use talaria_core::{BrowserController, TabActivation};

use crate::autofill::AutofillProfile;
use crate::callback_scope::InSlintCallback;

pub(crate) mod section {
    pub(crate) const WORKSPACES: i32 = 0;
    pub(crate) const READING_LIST: i32 = 1;
    pub(crate) const BOOSTS_EXTRAS: i32 = 2;
    pub(crate) const AUTOFILL: i32 = 3;
    pub(crate) const BACKUP_PROFILES: i32 = 4;
    pub(crate) const PASSKEYS_EXTENSIONS: i32 = 5;
    pub(crate) const SECURITY_SERVICES: i32 = 6;
}

struct WindowHost {
    controller: Rc<RefCell<BrowserController>>,
    profile_root: Option<PathBuf>,
    window: Option<FeaturesWindow>,
}

thread_local! {
    static HOST: RefCell<Option<WindowHost>> = const { RefCell::new(None) };
}

pub(crate) fn install(controller: Rc<RefCell<BrowserController>>, profile_root: Option<PathBuf>) {
    HOST.with(|slot| {
        *slot.borrow_mut() = Some(WindowHost {
            controller,
            profile_root,
            window: None,
        });
    });
}

pub(crate) fn show(target_section: i32) {
    HOST.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(host) = borrow.as_mut() else {
            return;
        };
        let window = match host.window.as_ref() {
            Some(existing) => existing.clone_strong(),
            None => match FeaturesWindow::new() {
                Ok(created) => {
                    connect(
                        &created,
                        Rc::clone(&host.controller),
                        host.profile_root.clone(),
                    );
                    let handle = created.clone_strong();
                    host.window = Some(created);
                    handle
                }
                Err(error) => {
                    log::warn!("features_ui: cannot create Mercury Tools window: {error}");
                    return;
                }
            },
        };
        let controller = Rc::clone(&host.controller);
        let profile_root = host.profile_root.clone();
        drop(borrow);

        // Its own copy of `ChromePalette`. Set each time it is shown, as the setting may have changed.
        crate::settings::apply_chrome_theme(&window);
        window.set_section(target_section);
        fill_all(&window, &controller.borrow(), profile_root.as_deref());
        let _ = window.show();
    });
}

pub(crate) fn main_window_closing() {
    HOST.with(|slot| {
        if let Some(host) = slot.borrow_mut().as_mut()
            && let Some(window) = host.window.take()
        {
            let _ = window.hide();
        }
    });
}

fn fill_all(
    window: &FeaturesWindow,
    controller: &BrowserController,
    profile_root: Option<&std::path::Path>,
) {
    fill_workspaces_and_containers(window);
    fill_reading_list(window, controller);
    fill_boosts_and_extras(window);
    fill_autofill(window);
    fill_backup_and_profiles(window, profile_root);
    fill_passkeys_extensions_spotlight(window);
    fill_security_and_services(window);
}

fn fill_security_and_services(window: &FeaturesWindow) {
    let phish = crate::phishing::status();
    window.set_phishing_enabled(phish.enabled);
    window.set_phishing_status(
        if phish.url_count > 0 {
            format!(
                "Loaded {} phishing/malware URL(s) and {} host rule(s) locally.",
                phish.url_count, phish.host_count
            )
        } else {
            "Local feed cache is empty; click Refresh Feeds to download OpenPhish + URLhaus."
                .to_owned()
        }
        .into(),
    );

    window.set_search_suggestions_enabled(crate::search_suggestions::setting_enabled());
    window.set_search_suggestions_status(
        if crate::search_suggestions::is_enabled() {
            "DuckDuckGo search suggestions are active for non-URL queries.".to_owned()
        } else if crate::search_suggestions::setting_enabled() {
            "Enabled in settings, paused in private/automated windows.".to_owned()
        } else {
            "Off by default — no keystrokes leave your device.".to_owned()
        }
        .into(),
    );

    let tcfg = crate::translate::config();
    window.set_translate_endpoint(tcfg.endpoint.into());
    window.set_translate_target_lang(tcfg.target_lang.into());
    window.set_translate_api_key(tcfg.api_key.into());
}

fn fill_workspaces_and_containers(window: &FeaturesWindow) {
    let workspaces: Vec<WorkspaceItemUi> = crate::workspaces::list()
        .into_iter()
        .map(|ws| WorkspaceItemUi {
            id: ws.id.value() as i32,
            name: ws.name.into(),
            icon: format!("{:?}", ws.icon).into(),
            tab_count: ws.tab_count as i32,
            active: ws.is_active,
        })
        .collect();
    window.set_workspaces(ModelRc::new(VecModel::from(workspaces)));

    let containers: Vec<ContainerItemUi> = crate::containers::containers()
        .into_iter()
        .map(|c| {
            let (r, g, b) = crate::containers::color_rgb(c.color);
            ContainerItemUi {
                id: c.id.value() as i32,
                name: c.name.into(),
                icon: format!("{:?}", c.icon).into(),
                colour: Color::from_rgb_u8(r, g, b),
                is_default: c.is_default,
                tab_count: c.tab_count as i32,
            }
        })
        .collect();
    window.set_containers(ModelRc::new(VecModel::from(containers)));

    let toolbar: Vec<ToolbarItemUi> = crate::toolbar_customise::items()
        .into_iter()
        .map(|item| ToolbarItemUi {
            id: item.id.into(),
            label: item.label.into(),
            region: item
                .region
                .map(|r| format!("{r:?}"))
                .unwrap_or_else(|| "Hidden".to_owned())
                .into(),
            visible: item.visible,
            removable: item.removable,
        })
        .collect();
    window.set_toolbar_items(ModelRc::new(VecModel::from(toolbar)));
}

fn fill_reading_list(window: &FeaturesWindow, controller: &BrowserController) {
    let unread_only = window.get_reading_unread_only();
    let items: Vec<ReadingListRowUi> = crate::reading::list_reading_items(unread_only)
        .into_iter()
        .map(|item| ReadingListRowUi {
            url: item.url.into(),
            title: item.title.into(),
            excerpt: item.excerpt.into(),
            read: item.read,
        })
        .collect();
    window.set_reading_items(ModelRc::new(VecModel::from(items)));
    let current_url = controller.active_state().url();
    let can_add = current_url.starts_with("http://") || current_url.starts_with("https://");
    window.set_reading_can_add_current(can_add);
}

fn fill_boosts_and_extras(window: &FeaturesWindow) {
    let boosts: Vec<BoostRowUi> = crate::boosts::list_boosts()
        .into_iter()
        .map(|b| BoostRowUi {
            host: b.host.into(),
            css: b.css.into(),
            js: b.js.into(),
            enabled: b.enabled,
        })
        .collect();
    window.set_boosts(ModelRc::new(VecModel::from(boosts)));

    let notes: Vec<PageNoteUi> = crate::page_extras::list_notes()
        .into_iter()
        .map(|n| PageNoteUi {
            url: n.url.into(),
            title: n.title.into(),
            text: n.text.into(),
        })
        .collect();
    window.set_notes(ModelRc::new(VecModel::from(notes)));

    let bookmarklets: Vec<BookmarkletRowUi> = crate::page_extras::bookmarklets()
        .into_iter()
        .map(|b| BookmarkletRowUi {
            name: b.name.into(),
            source: b.source.into(),
        })
        .collect();
    window.set_bookmarklets(ModelRc::new(VecModel::from(bookmarklets)));

    let watches: Vec<PageWatchRowUi> = crate::page_extras::watches()
        .into_iter()
        .map(|w| PageWatchRowUi {
            url: w.url.into(),
            title: w.title.into(),
            changed: w.changed,
        })
        .collect();
    window.set_watches(ModelRc::new(VecModel::from(watches)));
}

fn fill_autofill(window: &FeaturesWindow) {
    let profiles: Vec<AutofillProfileRowUi> = crate::autofill::list_profiles()
        .into_iter()
        .map(|p| {
            let summary = [p.street, p.city, p.region, p.postal_code, p.country]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
            AutofillProfileRowUi {
                id: p.id.into(),
                label: p.label.into(),
                full_name: p.full_name.into(),
                email: p.email.into(),
                phone: p.phone.into(),
                address_summary: summary.into(),
            }
        })
        .collect();
    window.set_autofill_profiles(ModelRc::new(VecModel::from(profiles)));
}

fn fill_backup_and_profiles(window: &FeaturesWindow, profile_root: Option<&std::path::Path>) {
    let profiles: Vec<BrowserProfileRowUi> = crate::profiles::list_profiles()
        .into_iter()
        .map(|p| {
            let is_active = profile_root.is_some_and(|root| root == p.directory.as_path());
            BrowserProfileRowUi {
                id: p.id.into(),
                name: p.name.into(),
                colour: p.colour.into(),
                directory: p.directory.display().to_string().into(),
                is_default: p.is_default,
                is_active,
            }
        })
        .collect();
    window.set_browser_profiles(ModelRc::new(VecModel::from(profiles)));

    let apps: Vec<WebAppRowUi> = crate::web_apps::list_web_apps()
        .into_iter()
        .map(|a| WebAppRowUi {
            id: a.id.into(),
            name: a.name.into(),
            url: a.url.into(),
            launcher_path: a.launcher_path.display().to_string().into(),
        })
        .collect();
    window.set_web_apps(ModelRc::new(VecModel::from(apps)));
}

fn fill_passkeys_extensions_spotlight(window: &FeaturesWindow) {
    let note = if crate::passkeys::is_persistent() {
        "Stored in your macOS Keychain."
    } else {
        "In-memory session store (private window or non-macOS)."
    };
    window.set_passkeys_storage_note(note.into());

    match crate::passkeys::list_passkeys() {
        Ok(list) => {
            let rows: Vec<PasskeyRowUi> = list
                .into_iter()
                .map(|pk| PasskeyRowUi {
                    rp_id: pk.rp_id.into(),
                    user_name: pk.user_name.into(),
                    display_name: pk.display_name.into(),
                    created_at: pk.created_at.into(),
                    credential_id_hex: pk.credential_id_hex.into(),
                })
                .collect();
            window.set_passkeys(ModelRc::new(VecModel::from(rows)));
        }
        Err(error) => {
            window.set_passkeys_status(error.into());
        }
    }

    let extensions: Vec<ExtensionRowUi> = crate::extensions::list_extensions()
        .into_iter()
        .map(|ext| ExtensionRowUi {
            id: ext.id.into(),
            name: ext.name.into(),
            version: ext.version.into(),
            description: ext.description.into(),
            enabled: ext.enabled,
            permissions_note: ext.permission_labels.join(", ").into(),
        })
        .collect();
    window.set_extensions(ModelRc::new(VecModel::from(extensions)));
    window.set_spotlight_enabled(crate::spotlight::is_enabled());
    window.set_spotlight_available(cfg!(target_os = "macos"));
}

fn parse_workspace_icon(label: &str) -> WorkspaceIcon {
    match label.to_ascii_lowercase().as_str() {
        "briefcase" => WorkspaceIcon::Briefcase,
        "cart" => WorkspaceIcon::Cart,
        "code" => WorkspaceIcon::Code,
        "gamepad" => WorkspaceIcon::Gamepad,
        "music" => WorkspaceIcon::Music,
        "plane" => WorkspaceIcon::Plane,
        "star" => WorkspaceIcon::Star,
        "home" => WorkspaceIcon::Home,
        _ => WorkspaceIcon::Circle,
    }
}

fn parse_container_color(label: &str) -> ContainerColor {
    match label.to_ascii_lowercase().as_str() {
        "amber" => ContainerColor::Amber,
        "rose" => ContainerColor::Rose,
        "green" => ContainerColor::Green,
        "orchid" => ContainerColor::Orchid,
        "mint" => ContainerColor::Mint,
        "teal" => ContainerColor::Teal,
        "plum" => ContainerColor::Plum,
        "lime" => ContainerColor::Lime,
        "slate" => ContainerColor::Slate,
        _ => ContainerColor::Blue,
    }
}

fn parse_container_icon(label: &str) -> ContainerIcon {
    match label.to_ascii_lowercase().as_str() {
        "briefcase" => ContainerIcon::Briefcase,
        "cart" => ContainerIcon::Cart,
        "bank" => ContainerIcon::Bank,
        "globe" => ContainerIcon::Globe,
        "code" => ContainerIcon::Code,
        "shield" => ContainerIcon::Shield,
        "heart" => ContainerIcon::Heart,
        "book" => ContainerIcon::Book,
        "key" => ContainerIcon::Key,
        _ => ContainerIcon::Fingerprint,
    }
}

fn connect(
    window: &FeaturesWindow,
    controller: Rc<RefCell<BrowserController>>,
    profile_root: Option<PathBuf>,
) {
    // 0: Workspaces, Containers & Toolbar
    {
        let weak = window.as_weak();
        window.on_workspace_selected(move |id| {
            let _slint = InSlintCallback::enter();
            if let Ok(raw) = u64::try_from(id)
                && let Some(ws_id) = WorkspaceId::new(raw)
                && crate::workspaces::switch_to(ws_id)
                && let Some(w) = weak.upgrade()
            {
                w.set_workspace_status("Switched workspace.".into());
                fill_workspaces_and_containers(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_workspace_created(move |name, icon| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::workspaces::create(name.as_str(), parse_workspace_icon(icon.as_str())) {
                Ok(_) => {
                    w.set_new_workspace_name("".into());
                    w.set_workspace_problem("".into());
                    w.set_workspace_status("Workspace created.".into());
                    fill_workspaces_and_containers(&w);
                }
                Err(error) => w.set_workspace_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_workspace_deleted(move |id| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let Ok(raw) = u64::try_from(id) else {
                return;
            };
            let Some(ws_id) = WorkspaceId::new(raw) else {
                return;
            };
            match crate::workspaces::delete(ws_id) {
                Ok(()) => {
                    w.set_workspace_problem("".into());
                    w.set_workspace_status("Workspace deleted.".into());
                    fill_workspaces_and_containers(&w);
                }
                Err(error) => w.set_workspace_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_container_created(move |name, colour, icon| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::containers::create_container(
                name.as_str(),
                parse_container_color(colour.as_str()),
                parse_container_icon(icon.as_str()),
            ) {
                Ok(_) => {
                    w.set_new_container_name("".into());
                    w.set_container_problem("".into());
                    w.set_workspace_status("Container created.".into());
                    fill_workspaces_and_containers(&w);
                }
                Err(error) => w.set_container_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_container_deleted(move |id| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let Ok(raw) = u64::try_from(id) else {
                return;
            };
            match crate::containers::delete_container(ContainerId::new(raw)) {
                Ok(()) => {
                    w.set_container_problem("".into());
                    w.set_workspace_status("Container deleted.".into());
                    fill_workspaces_and_containers(&w);
                }
                Err(error) => w.set_container_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        window.on_container_tab_opened(move |id| {
            let _slint = InSlintCallback::enter();
            let Ok(raw) = u64::try_from(id) else {
                return;
            };
            let tab_id = ctrl
                .borrow_mut()
                .open_tab_with(None, TabActivation::Foreground);
            if let Ok(tab_id) = tab_id {
                crate::containers::assign_tab(tab_id.value(), Some(ContainerId::new(raw)));
                if let Some(w) = weak.upgrade() {
                    w.set_workspace_status("Opened new container tab.".into());
                    fill_workspaces_and_containers(&w);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_toolbar_item_toggled(move |id| {
            let _slint = InSlintCallback::enter();
            crate::toolbar_customise::toggle_item(id.as_str());
            if let Some(w) = weak.upgrade() {
                w.set_workspace_status("Toolbar updated.".into());
                fill_workspaces_and_containers(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_toolbar_item_moved(move |id, dir| {
            let _slint = InSlintCallback::enter();
            crate::toolbar_customise::move_item(id.as_str(), dir);
            if let Some(w) = weak.upgrade() {
                fill_workspaces_and_containers(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_toolbar_reset_requested(move || {
            let _slint = InSlintCallback::enter();
            crate::toolbar_customise::reset_defaults();
            if let Some(w) = weak.upgrade() {
                w.set_workspace_status("Toolbar reset to defaults.".into());
                fill_workspaces_and_containers(&w);
            }
        });
    }

    // 1: Reading List
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        window.on_reading_toggle_unread_only(move |_unread| {
            let _slint = InSlintCallback::enter();
            if let Some(w) = weak.upgrade() {
                fill_reading_list(&w, &ctrl.borrow());
            }
        });
    }
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        window.on_reading_add_current_page(move || {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let (url, title) = {
                let c = ctrl.borrow();
                let st = c.active_state();
                (st.url().to_owned(), st.page_title().to_owned())
            };
            match crate::reading::add_to_reading_list(&url, &title) {
                Ok(()) => {
                    w.set_reading_status("Added page to reading list.".into());
                    fill_reading_list(&w, &ctrl.borrow());
                }
                Err(error) => w.set_reading_status(error.into()),
            }
        });
    }
    {
        let ctrl = Rc::clone(&controller);
        window.on_reading_open_item(move |url| {
            let _slint = InSlintCallback::enter();
            let _ = ctrl
                .borrow_mut()
                .open_tab_with(Some(url.as_str()), TabActivation::Foreground);
        });
    }
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        window.on_reading_toggle_read(move |url, read| {
            let _slint = InSlintCallback::enter();
            let _ = crate::reading::mark_read(url.as_str(), read);
            if let Some(w) = weak.upgrade() {
                fill_reading_list(&w, &ctrl.borrow());
            }
        });
    }
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        window.on_reading_remove_item(move |url| {
            let _slint = InSlintCallback::enter();
            let _ = crate::reading::remove_from_reading_list(url.as_str());
            if let Some(w) = weak.upgrade() {
                fill_reading_list(&w, &ctrl.borrow());
            }
        });
    }

    // 2: Boosts & Page Extras
    {
        let weak = window.as_weak();
        window.on_save_boost(move |host, css, js, enabled| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::boosts::save_boost(host.as_str(), css.as_str(), js.as_str(), enabled) {
                Ok(()) => {
                    w.set_extras_status("Boost saved.".into());
                    fill_boosts_and_extras(&w);
                }
                Err(error) => w.set_extras_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_edit_boost(move |idx| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            if idx >= 0
                && let Some(b) = crate::boosts::list_boosts().get(idx as usize)
            {
                w.set_boost_host(b.host.clone().into());
                w.set_boost_css(b.css.clone().into());
                w.set_boost_js(b.js.clone().into());
                w.set_boost_enabled(b.enabled);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_toggle_boost(move |host, enabled| {
            let _slint = InSlintCallback::enter();
            let _ = crate::boosts::toggle_boost(host.as_str(), enabled);
            if let Some(w) = weak.upgrade() {
                fill_boosts_and_extras(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_remove_boost(move |host| {
            let _slint = InSlintCallback::enter();
            let _ = crate::boosts::remove_boost(host.as_str());
            if let Some(w) = weak.upgrade() {
                fill_boosts_and_extras(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_save_note(move |url, text| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::page_extras::save_note(url.as_str(), text.as_str()) {
                Ok(()) => {
                    w.set_extras_status("Note saved.".into());
                    fill_boosts_and_extras(&w);
                }
                Err(error) => w.set_extras_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_edit_note(move |idx| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            if idx >= 0
                && let Some(n) = crate::page_extras::list_notes().get(idx as usize)
            {
                w.set_note_url(n.url.clone().into());
                w.set_note_text(n.text.clone().into());
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_remove_note(move |url| {
            let _slint = InSlintCallback::enter();
            crate::page_extras::delete_note(url.as_str());
            if let Some(w) = weak.upgrade() {
                fill_boosts_and_extras(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_add_bookmarklet(move |name, source| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::page_extras::add_bookmarklet(name.as_str(), source.as_str()) {
                Ok(()) => {
                    w.set_bookmarklet_name("".into());
                    w.set_bookmarklet_source("".into());
                    w.set_extras_status("Bookmarklet added.".into());
                    fill_boosts_and_extras(&w);
                }
                Err(error) => w.set_extras_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        window.on_run_bookmarklet(move |name| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::page_extras::bookmarklet_click_script(name.as_str()) {
                Some(script) => {
                    let tab_id = ctrl.borrow().active_tab_id();
                    if crate::engine::evaluate_script_in_tab(tab_id, &script) {
                        w.set_extras_status("Ran bookmarklet on active tab.".into());
                    } else {
                        w.set_extras_status("No active web page to run bookmarklet on.".into());
                    }
                }
                None => w.set_extras_status("Bookmarklet not found.".into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_remove_bookmarklet(move |name| {
            let _slint = InSlintCallback::enter();
            crate::page_extras::remove_bookmarklet(name.as_str());
            if let Some(w) = weak.upgrade() {
                fill_boosts_and_extras(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_add_watch(move |url, title| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::page_extras::watch_url(url.as_str(), title.as_str()) {
                Ok(()) => {
                    w.set_watch_url("".into());
                    w.set_watch_title("".into());
                    w.set_extras_status("Page watch added.".into());
                    fill_boosts_and_extras(&w);
                }
                Err(error) => w.set_extras_status(error.into()),
            }
        });
    }
    {
        let ctrl = Rc::clone(&controller);
        window.on_open_watch(move |url| {
            let _slint = InSlintCallback::enter();
            let _ = ctrl
                .borrow_mut()
                .open_tab_with(Some(url.as_str()), TabActivation::Foreground);
        });
    }
    {
        let weak = window.as_weak();
        window.on_remove_watch(move |url| {
            let _slint = InSlintCallback::enter();
            crate::page_extras::unwatch_url(url.as_str());
            if let Some(w) = weak.upgrade() {
                fill_boosts_and_extras(&w);
            }
        });
    }

    // 3: Autofill
    {
        let weak = window.as_weak();
        window.on_autofill_open_editor(move || {
            let _slint = InSlintCallback::enter();
            if let Some(w) = weak.upgrade() {
                w.set_autofill_editor_open(true);
                w.set_autofill_problem("".into());
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_autofill_cancel_editor(move || {
            let _slint = InSlintCallback::enter();
            if let Some(w) = weak.upgrade() {
                w.set_autofill_editor_open(false);
                w.set_autofill_problem("".into());
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_autofill_save_profile(move || {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let profile = AutofillProfile {
                id: String::new(),
                label: w.get_autofill_draft_label().to_string(),
                full_name: w.get_autofill_draft_full_name().to_string(),
                email: w.get_autofill_draft_email().to_string(),
                phone: w.get_autofill_draft_phone().to_string(),
                street: w.get_autofill_draft_street().to_string(),
                city: w.get_autofill_draft_city().to_string(),
                region: w.get_autofill_draft_region().to_string(),
                postal_code: w.get_autofill_draft_postal_code().to_string(),
                country: w.get_autofill_draft_country().to_string(),
            };
            match crate::autofill::save_profile(profile) {
                Ok(_) => {
                    w.set_autofill_editor_open(false);
                    w.set_autofill_draft_label("".into());
                    w.set_autofill_draft_full_name("".into());
                    w.set_autofill_draft_email("".into());
                    w.set_autofill_draft_phone("".into());
                    w.set_autofill_draft_street("".into());
                    w.set_autofill_draft_city("".into());
                    w.set_autofill_draft_region("".into());
                    w.set_autofill_draft_postal_code("".into());
                    w.set_autofill_draft_country("".into());
                    w.set_autofill_problem("".into());
                    w.set_autofill_status("Autofill profile saved.".into());
                    fill_autofill(&w);
                }
                Err(error) => w.set_autofill_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_autofill_delete_profile(move |id| {
            let _slint = InSlintCallback::enter();
            crate::autofill::delete_profile(id.as_str());
            if let Some(w) = weak.upgrade() {
                w.set_autofill_status("Autofill profile removed.".into());
                fill_autofill(&w);
            }
        });
    }

    // 4: Backup, Profiles & Web Apps
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_create_backup(move || {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let Some(root) = root.as_ref() else {
                w.set_backup_problem("Backups are unavailable in private windows.".into());
                return;
            };
            let passphrase = w.get_backup_passphrase().to_string();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            let filename = crate::backup::default_backup_filename(now);
            let destination = root.parent().unwrap_or(root).join(&filename);
            w.set_backup_busy(true);
            match crate::backup::create_encrypted_backup(root, &destination, &passphrase) {
                Ok(_) => {
                    w.set_backup_passphrase("".into());
                    w.set_backup_problem("".into());
                    w.set_backup_status(
                        format!("Encrypted backup saved to {}", destination.display()).into(),
                    );
                }
                Err(error) => w.set_backup_problem(error.into()),
            }
            w.set_backup_busy(false);
        });
    }
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_restore_backup(move || {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let Some(root) = root.as_ref() else {
                w.set_backup_problem("Restore is unavailable in private windows.".into());
                return;
            };
            let passphrase = w.get_backup_passphrase().to_string();
            let parent = root.parent().unwrap_or(root);
            let latest = std::fs::read_dir(parent)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e == "mercurybackup")
                })
                .max();
            let Some(archive) = latest else {
                w.set_backup_problem(
                    format!("No .mercurybackup archive found in {}", parent.display()).into(),
                );
                return;
            };
            let restore_dir = parent.join("restored-profile");
            w.set_backup_busy(true);
            match crate::backup::restore_encrypted_backup(&archive, &restore_dir, &passphrase) {
                Ok(_) => {
                    w.set_backup_passphrase("".into());
                    w.set_backup_problem("".into());
                    w.set_backup_status(
                        format!("Restored backup to {}", restore_dir.display()).into(),
                    );
                }
                Err(error) => w.set_backup_problem(error.into()),
            }
            w.set_backup_busy(false);
        });
    }
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_create_browser_profile(move |name| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::profiles::create_profile(name.as_str()) {
                Ok(_) => {
                    w.set_new_profile_name("".into());
                    w.set_profile_problem("".into());
                    w.set_profile_status("Profile created.".into());
                    fill_backup_and_profiles(&w, root.as_deref());
                }
                Err(error) => w.set_profile_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_switch_browser_profile(move |id| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let target = crate::profiles::list_profiles()
                .into_iter()
                .find(|p| p.id == id.as_str());
            let Some(profile) = target else {
                w.set_profile_problem("Profile not found.".into());
                return;
            };
            match crate::profiles::open_profile_window(&profile.directory) {
                Ok(()) => {
                    w.set_profile_problem("".into());
                    w.set_profile_status(format!("Opened profile {}.", profile.name).into());
                }
                Err(error) => w.set_profile_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_delete_browser_profile(move |id| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::profiles::delete_profile(id.as_str()) {
                Ok(()) => {
                    w.set_profile_problem("".into());
                    w.set_profile_status("Profile deleted.".into());
                    fill_backup_and_profiles(&w, root.as_deref());
                }
                Err(error) => w.set_profile_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_install_web_app(move |name, url| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::web_apps::install_web_app(name.as_str(), url.as_str()) {
                Ok(app) => {
                    w.set_new_web_app_name("".into());
                    w.set_new_web_app_url("".into());
                    w.set_web_app_problem("".into());
                    w.set_web_app_status(
                        format!("Installed web app at {}", app.launcher_path.display()).into(),
                    );
                    fill_backup_and_profiles(&w, root.as_deref());
                }
                Err(error) => w.set_web_app_problem(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_uninstall_web_app(move |id| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::web_apps::uninstall_web_app(id.as_str()) {
                Ok(()) => {
                    w.set_web_app_problem("".into());
                    w.set_web_app_status("Web app removed.".into());
                    fill_backup_and_profiles(&w, root.as_deref());
                }
                Err(error) => w.set_web_app_problem(error.into()),
            }
        });
    }

    // 5: Passkeys, Extensions & Spotlight
    {
        let weak = window.as_weak();
        window.on_delete_passkey(move |rp, id| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::passkeys::delete_passkey(rp.as_str(), id.as_str()) {
                Ok(()) => {
                    w.set_passkeys_status("Passkey removed.".into());
                    fill_passkeys_extensions_spotlight(&w);
                }
                Err(error) => w.set_passkeys_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_export_passkeys(move || {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::passkeys::export_cxf() {
                Ok(json) => {
                    if let Some(root) = root.as_ref() {
                        let out = root.join("passkeys-export.cxf.json");
                        match std::fs::write(&out, json) {
                            Ok(()) => w.set_passkeys_status(
                                format!("Exported passkeys to {}", out.display()).into(),
                            ),
                            Err(error) => w.set_passkeys_status(error.to_string().into()),
                        }
                    } else {
                        w.set_passkeys_status("Export unavailable in private mode.".into());
                    }
                }
                Err(error) => w.set_passkeys_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_import_passkeys(move || {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let Some(root) = root.as_ref() else {
                w.set_passkeys_status("Import unavailable in private mode.".into());
                return;
            };
            let src = root.join("passkeys-export.cxf.json");
            match std::fs::read_to_string(&src)
                .and_then(|json| crate::passkeys::import_cxf(&json).map_err(std::io::Error::other))
            {
                Ok(count) => {
                    w.set_passkeys_status(format!("Imported {count} passkey(s).").into());
                    fill_passkeys_extensions_spotlight(&w);
                }
                Err(error) => w.set_passkeys_status(error.to_string().into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let root = profile_root.clone();
        window.on_load_unpacked_extension(move || {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let Some(root) = root.as_ref() else {
                w.set_extensions_status("Extensions cannot be loaded in private mode.".into());
                return;
            };
            let ext_dir = root.join("extensions").join("unpacked");
            match crate::extensions::load_unpacked(&ext_dir) {
                Ok(summary) => {
                    w.set_extensions_status(format!("Loaded extension {}.", summary.name).into());
                    fill_passkeys_extensions_spotlight(&w);
                }
                Err(error) => w.set_extensions_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_toggle_extension(move |id, enabled| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::extensions::set_enabled(id.as_str(), enabled) {
                Ok(()) => fill_passkeys_extensions_spotlight(&w),
                Err(error) => w.set_extensions_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_remove_extension(move |id| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::extensions::remove_extension(id.as_str()) {
                Ok(()) => {
                    w.set_extensions_status("Extension removed.".into());
                    fill_passkeys_extensions_spotlight(&w);
                }
                Err(error) => w.set_extensions_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_spotlight_toggled(move |enabled| {
            let _slint = InSlintCallback::enter();
            crate::spotlight::set_enabled(enabled);
            if let Some(w) = weak.upgrade() {
                w.set_spotlight_status(
                    if enabled {
                        "Spotlight indexing enabled."
                    } else {
                        "Spotlight indexing cleared and disabled."
                    }
                    .into(),
                );
            }
        });
    }
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        let root_for_spotlight = profile_root.clone();
        window.on_reindex_spotlight(move || {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            let tabs: Vec<(String, String)> = ctrl
                .borrow()
                .tabs()
                .filter_map(|tab| {
                    let url = tab.state().url();
                    if url.is_empty() {
                        return None;
                    }
                    let title = tab.state().page_title();
                    Some((url.to_owned(), title.to_owned()))
                })
                .collect();
            let pages: Vec<mercury_spotlight_model::Page<'_>> = tabs
                .iter()
                .map(|(url, title)| mercury_spotlight_model::Page {
                    url: url.as_str(),
                    title: (!title.is_empty()).then_some(title.as_str()),
                })
                .collect();
            let profile_key = mercury_spotlight_model::ProfileKey::of(
                &root_for_spotlight
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "default".to_owned()),
            );
            let snap = crate::spotlight::build_snapshot(&profile_key, &[], &[], &pages);
            crate::spotlight::sync_snapshot(&snap);
            w.set_spotlight_status(format!("Indexed {} item(s) in Spotlight.", pages.len()).into());
        });
    }

    // 6: Security & Services (Phishing Protection, Search Suggestions, Breach Check, Translation)
    {
        let weak = window.as_weak();
        window.on_phishing_toggled(move |enabled| {
            let _slint = InSlintCallback::enter();
            crate::phishing::set_enabled(enabled);
            if let Some(w) = weak.upgrade() {
                fill_security_and_services(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_phishing_refresh(move || {
            let _slint = InSlintCallback::enter();
            if let Some(w) = weak.upgrade() {
                w.set_phishing_status("Refreshing OpenPhish and URLhaus feeds…".into());
            }
            let weak_done = weak.clone();
            crate::phishing::refresh_in_background(move |result| {
                if let Some(w) = weak_done.upgrade() {
                    match result {
                        Ok(count) => {
                            fill_security_and_services(&w);
                            w.set_phishing_status(
                                format!("Updated local feeds ({count} URLs cached).").into(),
                            );
                        }
                        Err(error) => w.set_phishing_status(error.into()),
                    }
                }
            });
        });
    }
    {
        let weak = window.as_weak();
        window.on_search_suggestions_toggled(move |enabled| {
            let _slint = InSlintCallback::enter();
            crate::search_suggestions::set_enabled(enabled);
            if let Some(w) = weak.upgrade() {
                fill_security_and_services(&w);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_breach_check_requested(move |password| {
            let _slint = InSlintCallback::enter();
            if let Some(w) = weak.upgrade() {
                w.set_breach_status("Checking k-anonymity 5-char SHA-1 prefix via HIBP…".into());
            }
            let weak_done = weak.clone();
            crate::breach_check::check_password_async(password.to_string(), move |result| {
                if let Some(w) = weak_done.upgrade() {
                    let msg = match result {
                        crate::breach_check::BreachResult::Safe => {
                            "Safe: not found in known HIBP password breaches.".to_owned()
                        }
                        crate::breach_check::BreachResult::Breached { count } => {
                            format!(
                                "Warning: found in {count} known data breach(es). Consider changing this password."
                            )
                        }
                        crate::breach_check::BreachResult::Failed(reason) => {
                            format!("Breach check failed: {reason}")
                        }
                    };
                    w.set_breach_status(msg.into());
                }
            });
        });
    }
    {
        let weak = window.as_weak();
        window.on_translate_save_config(move |endpoint, lang, api_key| {
            let _slint = InSlintCallback::enter();
            let Some(w) = weak.upgrade() else { return };
            match crate::translate::save_config(endpoint.as_str(), lang.as_str(), api_key.as_str())
            {
                Ok(_) => w.set_translate_status("Saved translation endpoint settings.".into()),
                Err(error) => w.set_translate_status(error.into()),
            }
        });
    }
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        window.on_translate_active_page(move || {
            let _slint = InSlintCallback::enter();
            if let Some(w) = weak.upgrade() {
                w.set_translate_status("Translating active page…".into());
            }
            let weak_done = weak.clone();
            crate::engine::translate_active_tab(&ctrl, move |status| {
                if let Some(w) = weak_done.upgrade() {
                    w.set_translate_status(status.into());
                }
            });
        });
    }
    {
        let weak = window.as_weak();
        let ctrl = Rc::clone(&controller);
        window.on_translate_restore_page(move || {
            let _slint = InSlintCallback::enter();
            let restored = crate::engine::restore_active_tab_translation(&ctrl);
            if let Some(w) = weak.upgrade() {
                w.set_translate_status(
                    if restored {
                        "Restored original page text."
                    } else {
                        "No active web page to restore."
                    }
                    .into(),
                );
            }
        });
    }
}
