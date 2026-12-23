// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Web apps asking to handle a protocol scheme (`navigator.registerProtocolHandler`,
//! `unregisterProtocolHandler`): the engine's request is answered by the browser at once, and
//! the handler is stored for the page's own origin only. A registered handler is never used
//! until the user makes it the default in Settings, so no prompt is needed.

use std::cell::RefCell;

use mercury_site_settings::Origin;
use talaria_core::{
    BrowserController, PageRequestAnswer, PageRequestKind, PageRequestReply, TabId,
};

use super::{SiteSettingsHandle, now_ms};
use talaria_servo::page_request_clock;

impl SiteSettingsHandle {
    /// Registers or removes `origin`'s handler for `scheme`. Returns whether the model took
    /// it (the engine's request is allowed only then).
    fn decide_protocol_handler(
        &self,
        scheme: &str,
        origin: &Origin,
        url: &str,
        register: bool,
    ) -> bool {
        let took = std::cell::Cell::new(false);
        self.edit(|model| {
            let result = if register {
                model.register_handler(scheme, origin, url, origin.host(), now_ms())
            } else if model.remove_handler(scheme, origin) {
                Ok(())
            } else {
                // Nothing of that origin is registered: the engine's request is refused.
                return;
            };
            match result {
                Ok(()) => took.set(true),
                Err(error) => log::debug!("site settings: {scheme} handler not stored: {error}"),
            }
        });
        took.get()
    }
}

/// Answers the protocol-handler requests waiting in any tab: allowed when the handler was
/// stored for the page's own origin, denied otherwise (a page registers for itself only).
pub(crate) fn answer_pending(controller: &RefCell<BrowserController>) {
    let Some(site) = super::handle() else {
        return;
    };
    let tab_ids: Vec<TabId> = controller.borrow().tabs().map(|tab| tab.id()).collect();
    for tab_id in tab_ids {
        let Some(pending) = controller.borrow().pending_page_request(tab_id) else {
            continue;
        };
        let PageRequestKind::ProtocolHandler {
            scheme,
            url,
            register,
        } = pending.kind()
        else {
            continue;
        };
        let (scheme, url, register) = (scheme.clone(), url.clone(), *register);
        let took = pending
            .origin()
            .key()
            .and_then(|key| Origin::parse(key).ok())
            .is_some_and(|origin| site.decide_protocol_handler(&scheme, &origin, &url, register));
        if !took {
            log::debug!(
                "refused {}'s {scheme} handler",
                talaria_core::strip_user_info(url.as_str())
            );
        }
        let answer = if took {
            PageRequestAnswer::Accept
        } else {
            PageRequestAnswer::Decline
        };
        controller.borrow_mut().answer_page_request(
            tab_id,
            pending.id(),
            PageRequestReply::new(answer),
            page_request_clock(),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use mercury_site_settings::SiteSettings;

    use super::*;
    use crate::site_settings::SiteSettingsHandle;

    fn handle() -> Rc<SiteSettingsHandle> {
        Rc::new_cyclic(|this| SiteSettingsHandle {
            this: this.clone(),
            model: RefCell::new(SiteSettings::new()),
            tabs: RefCell::default(),
            applied_tab: Cell::new(None),
            last_sweep: Cell::new(0),
        })
    }

    #[test]
    fn a_registration_from_the_owning_origin_is_stored() {
        let handle = handle();
        let origin = Origin::parse("https://mail.a.test").expect("an origin");

        assert!(handle.decide_protocol_handler(
            "mailto",
            &origin,
            "https://mail.a.test/compose?to=%s",
            true
        ));
        let handlers = handle.model.borrow().handlers_for("mailto");
        assert_eq!(
            handlers
                .first()
                .map(|handler| handler.url_template.as_str()),
            Some("https://mail.a.test/compose?to=%s")
        );
        assert!(
            !handlers[0].is_default,
            "registering does not make it the default"
        );
    }

    #[test]
    fn a_registration_for_another_origin_is_refused() {
        let handle = handle();
        let origin = Origin::parse("https://mail.a.test").expect("an origin");

        assert!(!handle.decide_protocol_handler(
            "mailto",
            &origin,
            "https://evil.test/compose?to=%s",
            true
        ));
        assert_eq!(handle.model.borrow().handler_count(), 0);
    }

    #[test]
    fn an_unregistrable_scheme_is_refused() {
        let handle = handle();
        let origin = Origin::parse("https://a.test").expect("an origin");

        assert!(!handle.decide_protocol_handler(
            "javascript",
            &origin,
            "https://a.test/?x=%s",
            true
        ));
        assert_eq!(handle.model.borrow().handler_count(), 0);
    }

    #[test]
    fn an_unregistration_removes_the_handler() {
        let handle = handle();
        let origin = Origin::parse("https://mail.a.test").expect("an origin");
        assert!(handle.decide_protocol_handler(
            "mailto",
            &origin,
            "https://mail.a.test/compose?to=%s",
            true
        ));

        assert!(handle.decide_protocol_handler("mailto", &origin, "", false));
        assert_eq!(handle.model.borrow().handler_count(), 0);
        assert!(!handle.decide_protocol_handler("mailto", &origin, "", false));
    }
}
