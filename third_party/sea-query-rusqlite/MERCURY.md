# Patched sea-query-rusqlite 0.8.0

This directory vendors `sea-query-rusqlite` 0.8.0 under its own licence (`MIT OR Apache-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`1ec6038023c8517c623e5bf9606b3c54d40bc8296bb6b2986040428dd84deddd`), built from https://github.com/SeaQL/sea-query at commit
`f4f75ea470ce25572f3d3c856d6ebf1b10d6f62f`, path `sea-query-rusqlite`,
plus Mercury's changes in `third_party/patches/sea-query-rusqlite.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff sea-query-rusqlite` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

### rusqlite 0.41 (`Cargo.toml`)

- **What:** the crate asks for `rusqlite` 0.41 instead of 0.38. Its source is unchanged.
- **Why:** `rusqlite` 0.38 bundles SQLite 3.51.1, which can deadlock when two connections to one WAL
  database close at the same moment. One connection holds the lock of the file and waits for SQLite's
  global lock, the other holds the global lock and waits for the lock of the file. After that every
  SQLite call in the process that needs the global lock waits too. IndexedDB opens a connection for
  every transaction, so a page can reach this. SQLite fixed it in 3.51.2. 3.51.1 also has
  RUSTSEC-2026-0459, fixed in 3.54.0. `rusqlite` 0.41 bundles SQLite 3.54.1.
- **Why the crate is vendored for it:** a program can link only one `libsqlite3-sys`, so Mercury,
  `servo-net`, `servo-storage` and this crate must agree on one `rusqlite`. 0.8.0 is the newest
  release of this crate and asks for 0.38.
- **Tested by:** `crates/mercury-store/tests/close_together.rs` (it deadlocks with SQLite 3.51.1),
  `make test-servo-net` and `make test-servo-storage`.
- **Drop when:** a release of `sea-query-rusqlite` accepts `rusqlite` 0.41 or later.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/sea-query-rusqlite.patch` and this directory
once Mercury no longer needs to change the crate.
