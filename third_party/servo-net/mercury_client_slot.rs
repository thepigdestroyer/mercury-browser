// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: the HTTP client of the resource thread, replaceable at run time (EC27, net-2 lane). A new Mercury
// file, written from the net-2 spec; nothing in it is copied from Servo or another project. The hooks are in
// `http_loader.rs`, `resource_thread.rs`, `certificate_exceptions.rs` and `lib.rs`; `MERCURY.md` lists them.

//! A `ServoClient` behind a lock, with the factory that builds a fresh one.
//!
//! Revoking a certificate exception must drop the connections that were opened under it: `hyper` keeps
//! them in the client's pool (HTTP/1 keep-alive, HTTP/2), and offers no per-host eviction. The only way to
//! drop them is to replace the whole client, so [`HttpState`](crate::http_loader::HttpState) holds a
//! [`ClientSlot`] instead of the client: a request takes one clone from [`ClientSlot::get`] at its start,
//! and a revoke calls [`ClientSlot::rebuild`]. A request that is already in flight keeps the client it
//! took, so it finishes on the old connections while the next request uses the new client.

use parking_lot::RwLock;

use crate::connector::ServoClient;

/// A `ServoClient` that can be replaced by a newly built one.
pub struct ClientSlot {
    client: RwLock<ServoClient>,
    factory: Box<dyn Fn() -> ServoClient + Send + Sync>,
}

impl ClientSlot {
    /// Creates the slot, building the first client with `factory`.
    pub fn new(factory: Box<dyn Fn() -> ServoClient + Send + Sync>) -> Self {
        let client = factory();
        ClientSlot {
            client: RwLock::new(client),
            factory,
        }
    }

    /// A clone of the current client. A request keeps it for its whole life, so a later rebuild does not
    /// change its connections.
    pub fn get(&self) -> ServoClient {
        self.client.read().clone()
    }

    /// Replaces the client with a newly built one, dropping the pooled connections of the old one (except
    /// those a request in flight still holds).
    pub fn rebuild(&self) {
        *self.client.write() = (self.factory)();
    }
}
