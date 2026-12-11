# Patched servo-devtools 0.8.0

This directory vendors `servo-devtools` 0.8.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`6ba7f336b4c90414dd61faa71e259a829b11e3135efcdd172f6bc72ab521d6cf`), built from https://github.com/servo/servo at commit
`4e136d8ef31b7c4748fbfac606ca463f3efd7537`, path `components/devtools`,
plus Mercury's changes in `third_party/patches/servo-devtools.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-devtools` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

Changes made by lane devtools-source (10 Dec 2026), for the Develop menu's remote debugging (M3).

### The server can be stopped while it runs — `lib.rs`, `protocol.rs`

- **What:** `start_server` returns `(Sender<DevtoolsControlMsg>, DevtoolsServer)` instead of the
  sender alone. `DevtoolsServer::stop()` sends the acceptor thread a stop signal and the control
  loop the existing `ServerExitMsg`. The acceptor loop in `DevtoolsInstance::create` is now a
  non-blocking `accept` loop (50 ms sleep on `WouldBlock`) that exits on the signal, so its
  `TcpListener` is dropped and port 7000 is free again; a failed `AddClient` send ends it too.
  `DevtoolsConnection::shutdown` calls `TcpStream::shutdown` through the writer's handle: the
  reader can be blocked in `read` holding its mutex, which made the old shutdown deadlock and
  leave the client connected.
- **Why:** Mercury's developer setting can be turned off while the browser runs. Before this,
  the listener stayed bound until the process exited and an allowed client kept full devtools
  access; `ServerExitMsg` alone hung on the reader's lock.
- **Upstream:** `lib.rs` `start_server` (line 121) and `create`'s acceptor thread (line 235);
  `protocol.rs` `DevtoolsConnection::shutdown` (line 70).
- **Tested by:** `crates/talaria-servo/tests/devtools_engine.rs`
  (`a_client_connection_is_asked_about_and_denied_or_allowed`, ignored, real engine): after
  `DevtoolsHandle::disable()` the allowed client's socket is closed; the same test's next
  connection finds no listener (the port is free).
- **Drop when:** upstream gives the embedder a way to stop the devtools server.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-devtools.patch` and this directory
once Mercury no longer needs to change the crate.
