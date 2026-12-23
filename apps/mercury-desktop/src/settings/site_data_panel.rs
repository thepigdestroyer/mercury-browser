// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The "Site data" section of the settings window (site-data lane): every site the engine
//! holds cookies or web storage for (searchable, each removable), the HSTS hosts, the
//! certificate exceptions, and the two per-site rule lists. The engine calls run on the UI
//! thread and are guarded; a dead engine shows a status line instead of panicking.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use mercury_settings::Settings;
use mercury_ui::{HostRow, SettingsWindow, SiteDataRow};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use talaria_core::BrowserController;
use talaria_servo::SiteDataEntry;

use super::SettingsHandle;
use crate::callback_scope::InSlintCallback;

type Controller = Rc<RefCell<BrowserController>>;

/// The sites shown are always a filtered view of the last full list; the section's search
/// field filters it.
type Sites = Rc<RefCell<Vec<SiteDataRow>>>;

/// The rows of `rows` whose site contains `search` (case-insensitive); an empty search keeps
/// every row.
pub(crate) fn filtered(rows: &[SiteDataRow], search: &str) -> Vec<SiteDataRow> {
    let search = search.trim().to_lowercase();
    rows.iter()
        .filter(|row| search.is_empty() || row.site.to_lowercase().contains(&search))
        .cloned()
        .collect()
}

fn site_rows(entries: &[SiteDataEntry]) -> Vec<SiteDataRow> {
    entries
        .iter()
        .map(|entry| SiteDataRow {
            site: entry.site.clone().into(),
            kinds: entry.kinds().into(),
        })
        .collect()
}

fn host_rows(hosts: &[String]) -> Vec<HostRow> {
    hosts
        .iter()
        .map(|host| HostRow {
            host: host.clone().into(),
        })
        .collect()
}

fn show_sites(window: &SettingsWindow, sites: &[SiteDataRow], search: &str) {
    window.set_site_data_sites(ModelRc::new(VecModel::from(filtered(sites, search))));
}

/// Shows the two rule lists.
pub(crate) fn fill_rules(window: &SettingsWindow, settings: &Settings) {
    window.set_site_data_keep_on_exit(ModelRc::new(VecModel::from(host_rows(
        &settings.privacy.site_data_keep_on_exit,
    ))));
    window.set_site_data_forget_on_close(ModelRc::new(VecModel::from(host_rows(
        &settings.privacy.site_data_forget_on_close,
    ))));
}

/// Reads the stored sites, HSTS hosts and certificate exceptions and shows them. Returns
/// whether the engine answered.
pub(crate) fn fill_engine_data(
    window: &SettingsWindow,
    sites: &Sites,
    controller: &Controller,
) -> bool {
    let mut entries = Vec::new();
    let mut hsts = Vec::new();
    let answered = crate::engine::with_runtime(|runtime| {
        entries = runtime.site_data_entries();
        hsts = runtime.hsts_hosts();
    });
    *sites.borrow_mut() = site_rows(&entries);
    show_sites(
        window,
        sites.borrow().as_slice(),
        &window.get_site_data_search(),
    );
    window.set_site_data_hsts_hosts(ModelRc::new(VecModel::from(host_rows(&hsts))));
    window.set_site_data_certificate_exceptions(ModelRc::new(VecModel::from(host_rows(
        &controller.borrow().certificate_exceptions(),
    ))));
    window.set_site_data_status(
        if answered {
            String::new()
        } else {
            "The engine is not answering.".to_owned()
        }
        .into(),
    );
    answered
}

/// Connects the section's callbacks. `controller` is the browser's, shared with the main
/// window: the certificate exceptions live there.
pub(crate) fn connect(
    window: &SettingsWindow,
    handle: &Weak<SettingsHandle>,
    controller: &Rc<RefCell<BrowserController>>,
) -> Rc<RefCell<Vec<SiteDataRow>>> {
    let sites: Sites = Rc::new(RefCell::new(Vec::new()));

    let search_window = window.as_weak();
    let search_sites = Rc::clone(&sites);
    window.on_site_data_search_edited(move |text| {
        let _slint = InSlintCallback::enter();
        let Some(window) = search_window.upgrade() else {
            return;
        };
        show_sites(&window, search_sites.borrow().as_slice(), &text);
    });

    let remove_window = window.as_weak();
    let remove_controller = Rc::clone(controller);
    let remove_sites = Rc::clone(&sites);
    window.on_site_data_remove_site(move |index| {
        let _slint = InSlintCallback::enter();
        let Some(window) = remove_window.upgrade() else {
            return;
        };
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let Some(row) = window.get_site_data_sites().row_data(index) else {
            return;
        };
        let site = row.site.to_string();
        crate::engine::with_runtime(|runtime| {
            runtime.clear_sites(std::slice::from_ref(&site));
        });
        fill_engine_data(&window, &remove_sites, &remove_controller);
    });

    let hsts_window = window.as_weak();
    let hsts_controller = Rc::clone(controller);
    let hsts_sites = Rc::clone(&sites);
    window.on_site_data_remove_hsts_host(move |index| {
        let _slint = InSlintCallback::enter();
        let Some(window) = hsts_window.upgrade() else {
            return;
        };
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let Some(row) = window.get_site_data_hsts_hosts().row_data(index) else {
            return;
        };
        let host = row.host.to_string();
        crate::engine::with_runtime(|runtime| {
            runtime.clear_hsts_host(&host);
        });
        fill_engine_data(&window, &hsts_sites, &hsts_controller);
    });

    let all_window = window.as_weak();
    let all_controller = Rc::clone(controller);
    let all_sites = Rc::clone(&sites);
    window.on_site_data_clear_hsts_hosts(move || {
        let _slint = InSlintCallback::enter();
        let Some(window) = all_window.upgrade() else {
            return;
        };
        crate::engine::with_runtime(|runtime| {
            runtime.clear_hsts_hosts();
        });
        fill_engine_data(&window, &all_sites, &all_controller);
    });

    let cert_window = window.as_weak();
    let cert_controller = Rc::clone(controller);
    let cert_sites = Rc::clone(&sites);
    window.on_site_data_remove_certificate_exception(move |index| {
        let _slint = InSlintCallback::enter();
        let Some(window) = cert_window.upgrade() else {
            return;
        };
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let Some(row) = window
            .get_site_data_certificate_exceptions()
            .row_data(index)
        else {
            return;
        };
        let host = row.host.to_string();
        cert_controller
            .borrow_mut()
            .remove_certificate_exception(&host);
        crate::engine::with_runtime(|runtime| {
            runtime.revoke_certificate_exception(&host);
        });
        fill_engine_data(&window, &cert_sites, &cert_controller);
    });

    let keep_handle = handle.clone();
    window.on_site_data_remove_keep_on_exit(move |index| {
        let _slint = InSlintCallback::enter();
        let (Some(handle), Ok(index)) = (keep_handle.upgrade(), usize::try_from(index)) else {
            return;
        };
        handle.update(|settings| {
            if index < settings.privacy.site_data_keep_on_exit.len() {
                settings.privacy.site_data_keep_on_exit.remove(index);
            }
        });
    });

    let forget_handle = handle.clone();
    window.on_site_data_remove_forget_on_close(move |index| {
        let _slint = InSlintCallback::enter();
        let (Some(handle), Ok(index)) = (forget_handle.upgrade(), usize::try_from(index)) else {
            return;
        };
        handle.update(|settings| {
            if index < settings.privacy.site_data_forget_on_close.len() {
                settings.privacy.site_data_forget_on_close.remove(index);
            }
        });
    });

    sites
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(site: &str) -> SiteDataRow {
        SiteDataRow {
            site: site.into(),
            kinds: "Cookies".into(),
        }
    }

    #[test]
    fn the_search_filters_sites_case_insensitively() {
        let rows = vec![row("example.com"), row("shop.example.org"), row("a.test")];

        assert_eq!(filtered(&rows, ""), rows);
        assert_eq!(
            filtered(&rows, "EXAMPLE")
                .iter()
                .map(|row| row.site.to_string())
                .collect::<Vec<_>>(),
            vec!["example.com".to_owned(), "shop.example.org".to_owned()]
        );
        assert!(filtered(&rows, "nothing").is_empty());
    }
}
