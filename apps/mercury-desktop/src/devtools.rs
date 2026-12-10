// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Remote debugging (the Develop menu, MJ01): the server's notice and the prompt for every
//! client that connects.
//!
//! The engine keeps the request in a [`DevtoolsHandle`] (in `talaria-servo`); this module reads
//! it after each event-loop spin and shows the prompt as a page-request sheet. The user's
//! answer goes back to the handle, never to a tab. The server listens on the loopback
//! interface only and its address is fixed by the engine.

use std::cell::{Cell, RefCell};

use mercury_ui::{PageRequestStyle, PageRequestView};
use talaria_core::PageRequestId;
use talaria_servo::DevtoolsHandle;

thread_local! {
    static HANDLE: RefCell<Option<DevtoolsHandle>> = const { RefCell::new(None) };
    /// The port the console was told about, so the notice is written once.
    static NOTICED_PORT: Cell<Option<u16>> = const { Cell::new(None) };
}

/// Keeps the engine's handle for this run.
pub(crate) fn set_handle(handle: DevtoolsHandle) {
    HANDLE.with(|current| current.replace(Some(handle)));
}

fn pending_id() -> Option<PageRequestId> {
    HANDLE.with(|handle| {
        handle
            .borrow()
            .as_ref()
            .and_then(DevtoolsHandle::pending_id)
    })
}

/// The prompt of the oldest waiting connection request, if one waits.
pub(crate) fn connection_prompt() -> Option<PageRequestView> {
    pending_id().map(connection_view)
}

/// What the sheet shows for a connection request: no site, since no page asked, and what the
/// client would be able to do.
pub(crate) fn connection_view(id: PageRequestId) -> PageRequestView {
    PageRequestView {
        // Ids outside `int` cannot be answered; they would need 2^31 requests in one run.
        id: i32::try_from(id.value()).unwrap_or(-1),
        style: PageRequestStyle::Devtools,
        heading: "Allow remote debugging connection?".into(),
        message: "A developer tools client wants to connect to Mercury Browser. Once connected, \
                  it can inspect and change the pages you have open."
            .into(),
        detail: "Only allow this while you are debugging with Firefox's developer tools.".into(),
        accept_label: "Allow".into(),
        decline_label: "Deny".into(),
        ..PageRequestView::default()
    }
}

/// Answers the connection request `id` if it is the one waiting: an allow lets the client
/// connect. Returns whether it was the waiting request.
pub(crate) fn answer(id: PageRequestId, allow: bool) -> bool {
    HANDLE.with(|handle| {
        handle
            .borrow()
            .as_ref()
            .is_some_and(|handle| handle.answer(id, allow))
    })
}

/// Reads what the handle has to say after an engine spin: whether the server started (its
/// address is written once to the console) or a client waits. Returns whether the UI should
/// sync. `active_tab` is where the server's notice goes.
pub(crate) fn poll(active_tab: talaria_core::TabId) -> bool {
    let changed = HANDLE.with(|handle| {
        handle
            .borrow()
            .as_ref()
            .is_some_and(DevtoolsHandle::take_changed)
    });
    if !changed {
        return false;
    }
    let port = HANDLE.with(|handle| {
        handle
            .borrow()
            .as_ref()
            .and_then(DevtoolsHandle::server_port)
    });
    if let Some(port) = port
        && NOTICED_PORT.with(|noticed| noticed.replace(Some(port))) != Some(port)
    {
        crate::console::record(
            active_tab,
            talaria_core::ConsoleLevel::Info,
            talaria_servo::server_line(port),
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_names_no_site_and_says_what_it_allows() {
        let view = connection_view(PageRequestId::new(7));

        assert_eq!(view.id, 7);
        assert_eq!(view.style, PageRequestStyle::Devtools);
        assert_eq!(view.heading, "Allow remote debugging connection?");
        assert!(
            view.message.contains("inspect and change"),
            "{}",
            view.message
        );
        assert_eq!(view.accept_label, "Allow");
        assert_eq!(view.decline_label, "Deny");
        // No page asked, so nothing is filled in for one.
        assert_eq!(view.value, "");
        assert_eq!(view.secret, "");
        assert_eq!(view.choice_label, "");
    }

    #[test]
    fn an_id_beyond_int_cannot_be_answered() {
        let view = connection_view(PageRequestId::new(u64::from(i32::MAX as u32) + 1));
        assert_eq!(view.id, -1);
    }

    #[test]
    fn without_an_engine_no_request_is_answered_or_shown() {
        // No handle is set in this test process's thread.
        assert_eq!(pending_id(), None);
        assert!(!answer(PageRequestId::new(1), true));
        assert!(!poll(talaria_core::TabId::new(1)));
    }
}
