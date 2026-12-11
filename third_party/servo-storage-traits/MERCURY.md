# Patched servo-storage-traits 0.8.0

This directory vendors `servo-storage-traits` 0.8.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`e74add8ac3dcd4bd29c91f6f06e4aaeb9d047e903d74d3324d4dbfe8d3447640`), built from https://github.com/servo/servo at commit
`4e136d8ef31b7c4748fbfac606ca463f3efd7537`, path `components/shared/storage`,
plus Mercury's changes in `third_party/patches/servo-storage-traits.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-storage-traits` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

Changes made by lane net-1 (Web Locks, ED4) and lane net-2 (storage keys, EC8).

### Storage keys for third-party contexts (EC8) — `lib.rs`, new `mercury_partition.rs`

- **What:** `mercury_partition.rs` (new, PolyForm) encodes the storage key of a third-party context as the synthetic
  origin `scheme://<len>.<top-level site>.<host>.partition.invalid:port`, decodes it and answers whether an origin
  belongs to a site (for clearing). `site_of_host` gives a host's site with IP literals as their own site (the PSL alone
  calls `127.0.0.1` `"0.1"`), and `listed_site_of_origin` names the site a stored origin is listed under (a partition is
  listed under the host it holds). `lib.rs` has `pub mod mercury_partition;`.
- **Why:** the storage code keys everything by `ImmutableOrigin`; a synthetic tuple origin partitions web storage,
  IndexedDB, Cache Storage, BroadcastChannel and SharedWorker without changing any protocol enum (decision N2-D5).
  `partition.invalid` is reserved (RFC 2606) and never resolves, so a page cannot forge a partition.
- **Design references:** Firefox `OriginAttributes.partitionKey` / `StoragePrincipalHelper` (MPL-2.0) and Chromium's
  storage key, as ideas only; no code copied.
- **Tested by:** `servo-storage/tests/mercury_partition.rs` and the thread tests in `servo-storage/tests/webstorage.rs`
  (`make test-servo-storage`).
- **Drop when:** never (Mercury's own storage partitioning).

### The Web Locks thread's messages — `lib.rs`, new `weblocks.rs`

- **What:** `weblocks.rs` (new, MPL-2.0 like the rest; it carries upstream code, see below) defines `WebLocksThreadMsg`, `LockRequest`,
  `LockEventMsg`, `LockMode` and the snapshot types. `lib.rs` has `pub mod weblocks;`, a fifth `StorageThreads` field
  `web_locks_thread` (and constructor argument) and `impl GenericSend<WebLocksThreadMsg> for StorageThreads` (0.8.0 lines about
  10, 14, 27, 37 and 150).
- **Why:** `navigator.locks` (WhatsApp Web hangs at "Loading your chats" without it, servo/servo#47893). The lock table has
  to live outside the content process so that locks span tabs and processes.
- **Source:** servo/servo#47981 "storages: implement Web Locks API" (draft, xbwwj, MPL-2.0), branch head `a900121b`, the
  storage-thread design; the file says so at its top.
- **Tested by:** `servo-storage/tests/weblocks.rs` and the unit tests in `servo-storage/weblocks/mod.rs` (`make test-servo-storage`).
- **Drop when:** the Servo bump that contains PR #47981 (or its successor).

### The keys of a record in its unique indexes — `indexeddb.rs`

- **What:** `AsyncReadWriteOperation::PutItem` gets `unique_index_keys: Vec<UniqueIndexKeys>` (new struct, `{ index_name, keys }`;
  0.8.0 lines about 280 and 334): the script computes the keys of the value in each unique index of the store and sends them
  with the put.
- **Why:** the backend stores values as opaque structured-clone blobs and cannot evaluate a key path, so a unique index could not
  be enforced (net-1 review, finding 3). The engine keeps the keys in `unique_index_data` (see `servo-storage/MERCURY.md`).
- **Tested by:** `servo-storage` `indexeddb/engines/sqlite/unique_index_rows.rs` (the engine) and `servo-script`'s IndexedDB code.
- **Drop when:** Servo maintains real index rows itself.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-storage-traits.patch` and this directory
once Mercury no longer needs to change the crate.
