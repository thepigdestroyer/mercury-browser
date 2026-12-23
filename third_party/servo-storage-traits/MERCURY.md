# Patched servo-storage-traits 0.9.0

This directory vendors `servo-storage-traits` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`97f4e7f57e434f65c07a0f284614501f76faa070c4e3c903a7e8c6213ccd3a17`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/shared/storage`,
plus Mercury's changes in `third_party/patches/servo-storage-traits.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-storage-traits` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

`client_storage.rs` and `lib.rs` expose `ListOrigins` for a single storage identifier. It lets
Settings and clear-on-exit find sites with client storage alone. Tested by `make test-servo-storage`;
replace with the upstream site listing once it includes these databases.

Changes made by lane net-1 (Web Locks, ED4) and lane STO-1b (IndexedDB index rows and queries, the ED3 remainder).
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

### The keys of a record in its indexes, index-backed queries and backfill (ED3 remainder, STO-1b) — `indexeddb.rs`

- **What:** `UniqueIndexKeys` became `IndexKeys` (`{ index_name, keys }`, the same shape, now for
  every index of the store, not only the unique ones) and `AsyncReadWriteOperation::PutItem`'s field
  `unique_index_keys` became `index_keys: Vec<IndexKeys>` (0.8.0 lines about 280 and 334; net-1
  added the original). New `IndexBackfillEntry { primary_key, keys, value_hash }` and
  `record_hash` (FNV-1a 64, shared by script and backend so a backfill can tell whether a record
  changed since it was scanned). New `AsyncReadOnlyOperation::IterateIndex` (the records of one
  index in a key range, in index order, optionally with the stored values and a count) and
  `CountIndex`, and `AsyncSchemaOperation::BackfillIndex`.
- **Why:** the backend stores values as opaque structured-clone blobs and cannot evaluate a key
  path, so the script computes the keys; keeping them for every index lets the backend answer index
  queries from its own rows (they used to be derived in script from the whole object store) and
  lets a new index see the records that existed before it. Net-1 had started with unique indexes
  only (net-1 review, finding 3).
- **Tested by:** `servo-storage`'s `indexeddb/engines/sqlite/index_rows.rs` (rows, queries,
  backfill) and the unit tests of this crate (`record_hash`, the UTF-16 key order), which
  `make test-servo-storage` runs; `servo-script`'s IndexedDB tests.
- **One key order (STO-1b review M3):** `IndexedDBKeyType`'s string comparison compares
  `encode_utf16()` sequences, not Rust strings: the backend's key encoding serializes UTF-16 code
  units, so a range applied in SQL and the same range checked in script agree. They differ for an
  astral character against a BMP code unit above U+D7FF ("😀" is a surrogate pair D83D DE00,
  *less* than U+E000 in UTF-16 but greater in code point order).
- **`record_hash` is a heuristic, not a security boundary:** FNV-1a 64 is fast and dependency-free;
  the backfill uses it only to notice that a record changed between the scan and the backfill. A
  collision (about 2^-64 per pair) would let a stale key set be applied, or a fresh one skipped,
  for one record until its next put rewrites the rows. Nothing is trusted on it and no page data
  decides it.
- **Drop when:** Servo maintains real index rows itself (servo#47893's gaps).

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-storage-traits.patch` and this directory
once Mercury no longer needs to change the crate.
