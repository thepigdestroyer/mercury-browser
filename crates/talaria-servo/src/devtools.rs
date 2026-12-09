// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Remote debugging (the Develop menu): Servo's devtools server, which Firefox's developer
//! tools connect to, and the user's answer to every client that connects.
//!
//! The server is compiled into Servo and starts with the engine when the developer setting is
//! on. It listens on the loopback interface only, so no other machine can reach it. A client
//! that connects without the start-up token asks the browser first
//! (`RequestDevtoolsConnection`); this module keeps that request until the user answers, and
//! the desktop reads it after each event-loop spin.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use talaria_core::PageRequestId;

/// The address the devtools server listens on: the loopback interface only, never every
/// interface. Servo's devtools read it from `devtools_server_listen_address`.
pub const DEVTOOLS_LOOPBACK_ADDRESS: &str = "127.0.0.1:7000";

/// The preferences that start the devtools server, if the developer setting asks for it.
pub(crate) fn apply_preferences(preferences: &mut servo::Preferences, enabled: bool) {
    if !enabled {
        return;
    }
    preferences.devtools_server_enabled = true;
    preferences.devtools_server_listen_address = DEVTOOLS_LOOPBACK_ADDRESS.to_owned();
}

/// What the console says once the server listens: where a Firefox developer tools client
/// connects. `port` is the one the engine reported.
pub fn server_line(port: u16) -> String {
    format!("Remote debugging is listening on 127.0.0.1:{port}.")
}

/// The answer to one connection request: allow the client or deny it. Runs exactly once.
type ConnectionAnswer = Box<dyn FnOnce(bool)>;

/// What the devtools server has to tell the browser: the port it listens on and the clients
/// waiting for an answer. Shared by the engine's delegate, which receives them, and the
/// desktop, which shows and answers them; cheap to clone.
#[derive(Clone, Default)]
pub struct DevtoolsHandle {
    shared: Rc<DevtoolsShared>,
}

struct DevtoolsShared {
    /// The port the server listens on, once it has started.
    server: Cell<Option<u16>>,
    /// The connection requests waiting for the user, by id, oldest first.
    pending: RefCell<BTreeMap<PageRequestId, ConnectionAnswer>>,
    /// Something changed since the browser last looked.
    changed: Cell<bool>,
}

impl Default for DevtoolsShared {
    fn default() -> Self {
        Self {
            server: Cell::new(None),
            pending: RefCell::new(BTreeMap::new()),
            changed: Cell::new(false),
        }
    }
}

impl Drop for DevtoolsShared {
    fn drop(&mut self) {
        // The browser goes away with requests unanswered: the engine's default is to refuse,
        // so no client is left waiting for a prompt that will never come.
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        for (_, answer) in pending {
            answer(false);
        }
    }
}

impl DevtoolsHandle {
    /// The port the server listens on, once it has started.
    pub fn server_port(&self) -> Option<u16> {
        self.shared.server.get()
    }

    /// The oldest connection request waiting for the user, if any.
    pub fn pending_id(&self) -> Option<PageRequestId> {
        self.shared.pending.borrow().keys().next().copied()
    }

    /// Answers the connection request `id`: an allow lets the client connect. Returns false if
    /// it is not waiting (already answered, or never was).
    pub fn answer(&self, id: PageRequestId, allow: bool) -> bool {
        let Some(answer) = self.shared.pending.borrow_mut().remove(&id) else {
            return false;
        };
        self.shared.changed.set(true);
        answer(allow);
        true
    }

    /// Takes the "something changed" flag: the browser re-reads this handle when it is true.
    pub fn take_changed(&self) -> bool {
        self.shared.changed.replace(false)
    }

    /// The devtools server started (or failed to: `port` is then `None`).
    pub(crate) fn server_started(&self, port: Option<u16>) {
        self.shared.server.set(port);
        self.shared.changed.set(true);
    }

    /// A client asks to connect: keeps its answer for the user.
    pub(crate) fn ask(&self, answer: impl FnOnce(bool) + 'static) {
        let id = crate::page_requests::new_page_request_id();
        self.shared
            .pending
            .borrow_mut()
            .insert(id, Box::new(answer));
        self.shared.changed.set(true);
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use super::*;

    #[test]
    fn the_devtools_address_is_the_loopback_interface_only() {
        let address: SocketAddr = DEVTOOLS_LOOPBACK_ADDRESS
            .parse()
            .expect("the devtools address is a socket address");

        assert!(address.ip().is_loopback(), "{address}");
        assert!(!address.ip().is_unspecified(), "never every interface");
        assert_eq!(address.port(), 7000);
    }

    #[test]
    fn the_devtools_preferences_follow_the_setting() {
        let mut off = servo::Preferences::default();
        apply_preferences(&mut off, false);
        assert!(!off.devtools_server_enabled);
        assert_eq!(off.devtools_server_listen_address, "");

        let mut on = servo::Preferences::default();
        apply_preferences(&mut on, true);
        assert!(on.devtools_server_enabled);
        assert_eq!(on.devtools_server_listen_address, DEVTOOLS_LOOPBACK_ADDRESS);
    }

    #[test]
    fn the_server_line_names_the_loopback_address() {
        assert_eq!(
            server_line(7000),
            "Remote debugging is listening on 127.0.0.1:7000."
        );
    }

    #[test]
    fn a_connection_request_is_answered_once() {
        let handle = DevtoolsHandle::default();
        let answers = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&answers);
        handle.ask(move |allow| log.borrow_mut().push(allow));
        assert!(handle.take_changed());

        let id = handle.pending_id().expect("a waiting request");
        assert!(handle.answer(id, true));
        assert_eq!(*answers.borrow(), [true]);
        assert_eq!(handle.pending_id(), None);
        assert!(handle.take_changed());

        // The same request is not answered twice.
        assert!(!handle.answer(id, false));
        assert_eq!(*answers.borrow(), [true]);
    }

    #[test]
    fn a_waiting_request_is_denied_when_the_browser_goes_away() {
        let handle = DevtoolsHandle::default();
        let answered = Rc::new(RefCell::new(None));
        let answer = Rc::clone(&answered);
        handle.ask(move |allow| *answer.borrow_mut() = Some(allow));

        drop(handle);

        assert_eq!(*answered.borrow(), Some(false));
    }

    #[test]
    fn the_server_port_is_reported_once() {
        let handle = DevtoolsHandle::default();
        assert_eq!(handle.server_port(), None);
        assert!(!handle.take_changed());

        handle.server_started(Some(7000));
        assert_eq!(handle.server_port(), Some(7000));
        assert!(handle.take_changed());
        assert!(!handle.take_changed());
    }
}
