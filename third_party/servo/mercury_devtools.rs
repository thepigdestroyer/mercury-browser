/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file is Mercury's own (devtools-source, M3). It gives the embedder a handle to
// stop the remote-debugging devtools server while the engine runs, so that turning the
// developer setting off disconnects the clients it allowed instead of waiting for a restart.
// Nothing in upstream Servo refers to it except the field and method in `servo.rs`.

//! A handle to stop the devtools server.

#[cfg(feature = "devtools")]
use devtools::DevtoolsServer;

/// Stops the devtools server: its acceptor stops listening and its clients are disconnected.
/// Cheap to clone.
#[derive(Clone)]
pub struct DevtoolsShutdown {
    #[cfg(feature = "devtools")]
    server: DevtoolsServer,
}

impl DevtoolsShutdown {
    #[cfg(feature = "devtools")]
    pub(crate) fn new(server: DevtoolsServer) -> Self {
        Self { server }
    }

    /// Stops the server: the port is freed and every active client is disconnected.
    pub fn shutdown(&self) {
        #[cfg(feature = "devtools")]
        self.server.stop();
    }
}
