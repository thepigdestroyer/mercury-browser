// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The Page Info window (Cmd+I, site-data lane): what the browser knows about the active
//! tab - address, title, connection, permissions, site data - the two per-site data rules
//! as check boxes, and one button that clears the site's cookies and storage. Reached from
//! the View menu, the shortcut and the site-information popover.

use std::cell::RefCell;
use std::rc::Rc;

use mercury_ui::{MainWindow, PageInfoWindow, SitePermissionRow};
use slint::{ComponentHandle, ModelRc, VecModel};
use talaria_core::{BrowserController, PagePermission, PermissionDecision, display_origin};
use url::Url;

thread_local! {
    static PAGE_INFO: RefCell<Option<PageInfoWindow>> = const { RefCell::new(None) };
}

/// Which per-site rule list a check box edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    KeepOnExit,
    ForgetOnClose,
}

/// Adds `origin` to a rule list once, or removes every copy of it.
pub(crate) fn rule_entry_toggle(entries: &mut Vec<String>, origin: &str, on: bool) {
    if on {
        if !entries.iter().any(|entry| entry == origin) {
            entries.push(origin.to_owned());
        }
    } else {
        entries.retain(|entry| entry != origin);
    }
}

/// Shows the Page Info window for the active tab, creating it the first time.
pub(crate) fn show(_main_window: &MainWindow, controller: &Rc<RefCell<BrowserController>>) {
    let existing = PAGE_INFO.with(|slot| slot.borrow().as_ref().map(ComponentHandle::clone_strong));
    let window = match existing {
        Some(window) => window,
        None => match create(controller) {
            Ok(window) => {
                PAGE_INFO.with(|slot| slot.replace(Some(window.clone_strong())));
                window
            }
            Err(error) => {
                log::warn!("could not open the Page Info window: {error}");
                return;
            }
        },
    };
    fill(&window, controller);
    if let Err(error) = window.show() {
        log::warn!("could not show the Page Info window: {error}");
    }
}

pub(crate) fn hide() {
    let window = PAGE_INFO.with(|slot| slot.borrow().as_ref().map(ComponentHandle::clone_strong));
    if let Some(window) = window
        && let Err(error) = window.hide()
    {
        log::warn!("could not close the Page Info window: {error}");
    }
}

/// Drops the window before the engine and the browser window go away.
pub(crate) fn release() {
    PAGE_INFO.with(|slot| slot.take());
}

fn create(
    controller: &Rc<RefCell<BrowserController>>,
) -> Result<PageInfoWindow, slint::PlatformError> {
    let window = PageInfoWindow::new()?;
    // Its own copy of `ChromePalette`, following the appearance setting.
    crate::settings::apply_chrome_theme(&window);
    window.on_close_page_info(hide);
    connect(&window, controller);
    #[cfg(target_os = "macos")]
    crate::menus::reinstall_when_key(window.window(), "the Page Info window became key");
    Ok(window)
}

fn connect(window: &PageInfoWindow, controller: &Rc<RefCell<BrowserController>>) {
    let clear_window = window.as_weak();
    let clear_controller = Rc::clone(controller);
    window.on_clear_site_data(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(window) = clear_window.upgrade() else {
            return;
        };
        let url = clear_controller.borrow().active_state().url().to_owned();
        if let Ok(url) = Url::parse(&url) {
            crate::engine::with_runtime(|runtime| {
                runtime.clear_data_for_site(&url);
            });
        }
        fill(&window, &clear_controller);
    });

    let keep_window = window.as_weak();
    let keep_controller = Rc::clone(controller);
    window.on_toggle_keep_on_exit(move |on| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        set_rule(Rule::KeepOnExit, on, &keep_window, &keep_controller);
    });

    let forget_window = window.as_weak();
    let forget_controller = Rc::clone(controller);
    window.on_toggle_forget_on_close(move |on| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        set_rule(Rule::ForgetOnClose, on, &forget_window, &forget_controller);
    });
}

/// Writes one rule list from a check box: the controller's copy (read by the close path)
/// and the settings (persisted), then shows the result again.
fn set_rule(
    rule: Rule,
    on: bool,
    window: &slint::Weak<PageInfoWindow>,
    controller: &Rc<RefCell<BrowserController>>,
) {
    let Some(window) = window.upgrade() else {
        return;
    };
    let url = controller.borrow().active_state().url().to_owned();
    let Some(origin) = display_origin(&url) else {
        return;
    };
    let rules = controller.borrow().site_data_rules().clone();
    let (mut keep, mut forget) = (rules.keep_on_exit, rules.forget_on_close);
    match rule {
        Rule::KeepOnExit => rule_entry_toggle(&mut keep, &origin, on),
        Rule::ForgetOnClose => rule_entry_toggle(&mut forget, &origin, on),
    }
    controller
        .borrow_mut()
        .set_site_data_rules(keep.clone(), forget.clone());
    if let Some(handle) = crate::settings::current_handle() {
        handle.update(|settings| {
            settings.privacy.site_data_keep_on_exit = keep;
            settings.privacy.site_data_forget_on_close = forget;
        });
    }
    fill(&window, controller);
}

fn permission_rows(permissions: &[(PagePermission, PermissionDecision)]) -> Vec<SitePermissionRow> {
    permissions
        .iter()
        .map(|(permission, decision)| {
            let mut name = permission.description().to_owned();
            if let Some(first) = name.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            SitePermissionRow {
                name: name.into(),
                state: match decision {
                    PermissionDecision::Allow => "Allowed",
                    PermissionDecision::Block => "Blocked",
                }
                .into(),
            }
        })
        .collect()
}

fn fill(window: &PageInfoWindow, controller: &Rc<RefCell<BrowserController>>) {
    let controller = controller.borrow();
    let tab_id = controller.active_tab_id();
    let state = controller.active_state();
    let url = state.url().to_owned();
    let indicator = controller.security_indicator(tab_id);

    window.set_address(url.clone().into());
    window.set_page_title(state.page_title().into());
    window.set_security_heading(indicator.label().into());
    window.set_security_detail(crate::site_security::connection_detail(indicator).into());

    let origin = display_origin(&url);
    window.set_permissions(ModelRc::new(VecModel::from(permission_rows(
        &origin
            .as_deref()
            .map(|origin| controller.site_permissions(origin))
            .unwrap_or_default(),
    ))));

    let parsed = Url::parse(&url).ok();
    let mut summary = None;
    let answered = match &parsed {
        Some(parsed) => crate::engine::with_runtime(|runtime| {
            summary = Some(runtime.site_data_summary(parsed));
        }),
        None => true,
    };
    window.set_site_data(crate::site_security::site_data_text(summary).into());
    window.set_can_clear_site_data(summary.is_some_and(|summary| !summary.is_empty()));
    window.set_status(
        if answered {
            String::new()
        } else {
            "The engine is not answering.".to_owned()
        }
        .into(),
    );

    let host = parsed
        .as_ref()
        .and_then(|parsed| parsed.host_str())
        .map(str::to_owned);
    let rules = controller.site_data_rules();
    window.set_keep_on_exit(
        host.as_deref()
            .is_some_and(|host| rules.keeps_on_exit(host)),
    );
    window.set_forget_on_close(
        host.as_deref()
            .is_some_and(|host| rules.forgets_on_close(host)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_toggles_once() {
        let mut entries = vec!["https://a.test".to_owned()];

        rule_entry_toggle(&mut entries, "https://b.test", true);
        rule_entry_toggle(&mut entries, "https://b.test", true);
        assert_eq!(entries, vec!["https://a.test", "https://b.test"]);

        rule_entry_toggle(&mut entries, "https://a.test", false);
        rule_entry_toggle(&mut entries, "https://a.test", false);
        assert_eq!(entries, vec!["https://b.test"]);
    }
}
