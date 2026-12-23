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

/// What the console says when the server could not start: its fixed port is taken (M2).
pub const FAILED_LINE: &str = "Remote debugging could not start: another program is using \
                               127.0.0.1:7000. Quit it and restart Mercury Browser.";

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
    /// The server could not start (its port is taken, say); the browser tells the user once.
    start_failure: Cell<bool>,
    /// The developer setting is on. Turning it off refuses every client from then on (M3).
    enabled: Cell<bool>,
    /// The connection requests waiting for the user, by id, oldest first.
    pending: RefCell<BTreeMap<PageRequestId, ConnectionAnswer>>,
    /// Something changed since the browser last looked.
    changed: Cell<bool>,
    /// Stops the running devtools server; the runtime sets it when the engine starts.
    shutdown: RefCell<Option<Box<dyn Fn()>>>,
}

impl Default for DevtoolsShared {
    fn default() -> Self {
        Self {
            server: Cell::new(None),
            start_failure: Cell::new(false),
            enabled: Cell::new(true),
            pending: RefCell::new(BTreeMap::new()),
            changed: Cell::new(false),
            shutdown: RefCell::new(None),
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

    /// The devtools server could not start (its port is taken): the browser shows why (M2).
    pub(crate) fn server_failed(&self) {
        self.shared.server.set(None);
        self.shared.start_failure.set(true);
        self.shared.changed.set(true);
    }

    /// Whether the server failed to start since the browser last looked (M2).
    pub fn take_start_failure(&self) -> bool {
        self.shared.start_failure.replace(false)
    }

    /// Stops the server when the engine goes away, if it was started (M3).
    pub(crate) fn set_shutdown(&self, shutdown: impl Fn() + 'static) {
        *self.shared.shutdown.borrow_mut() = Some(Box::new(shutdown));
    }

    /// The developer setting was turned off: refuses the clients waiting now, every client
    /// later, and stops the running server (which disconnects the ones it allowed) at once,
    /// not at the next start (M3).
    pub fn disable(&self) {
        if !self.shared.enabled.replace(false) {
            return;
        }
        let pending = std::mem::take(&mut *self.shared.pending.borrow_mut());
        for (_, answer) in pending {
            answer(false);
        }
        if let Some(shutdown) = self.shared.shutdown.borrow().as_ref() {
            shutdown();
        }
        self.shared.server.set(None);
        self.shared.changed.set(true);
    }

    /// A client asks to connect: keeps its answer for the user, or refuses it at once when
    /// remote debugging is off.
    pub(crate) fn ask(&self, answer: impl FnOnce(bool) + 'static) {
        if !self.shared.enabled.get() {
            answer(false);
            return;
        }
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
    fn disabling_refuses_the_waiting_and_later_requests_and_stops_the_server_once() {
        let handle = DevtoolsHandle::default();
        let answers = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&answers);
        handle.ask(move |allow| log.borrow_mut().push(allow));
        let stopped = Rc::new(RefCell::new(0_u32));
        let count = Rc::clone(&stopped);
        handle.set_shutdown(move || *count.borrow_mut() += 1);

        handle.disable();

        // The waiting client is refused, and nothing waits.
        assert_eq!(*answers.borrow(), [false]);
        assert_eq!(handle.pending_id(), None);
        assert_eq!(*stopped.borrow(), 1);
        // A later client is refused at once, without waiting for the user.
        let later = Rc::clone(&answers);
        handle.ask(move |allow| later.borrow_mut().push(allow));
        assert_eq!(*answers.borrow(), [false, false]);
        assert_eq!(handle.pending_id(), None);
        // Disabling again stops nothing twice.
        handle.disable();
        assert_eq!(*stopped.borrow(), 1);
    }

    #[test]
    fn a_server_that_fails_to_start_is_reported_once() {
        let handle = DevtoolsHandle::default();
        handle.server_started(Some(7000));
        assert!(handle.take_changed());
        assert!(!handle.take_start_failure());

        handle.server_failed();

        assert_eq!(handle.server_port(), None);
        assert!(handle.take_changed());
        assert!(handle.take_start_failure());
        assert!(!handle.take_start_failure(), "the browser is told once");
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
