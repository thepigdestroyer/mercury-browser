# Patched servo-storage 0.9.0

This directory vendors `servo-storage` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`2fc6c232d334f194f9f0bfbea355182a8c0b38348feee0ffdf6f526aeb8982df`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/storage`,
plus Mercury's changes in `third_party/patches/servo-storage.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-storage` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

`client_storage.rs` keeps the temporary directory alive on the storage thread and gives the
in-memory fallback a private directory for its backing files. The profile-less storage and
temporary cleanup tests check that it never writes databases to the working directory.

`client_storage.rs` handles `ListOrigins` through `mercury_clear.rs`. The query joins the database
registry to the requested endpoint, avoiding false positives from empty bottles. The test
`client_storage_origins_follow_database_creation_and_site_clearing` checks the listing before and
after a database is created and cleared. Drop this hook when upstream lists client storage.

Changes made by lane net-1 (Web Locks, ED4; the IndexedDB schema facts, ED3) and lane STO-1b (the
IndexedDB index rows and queries, the ED3 remainder).
Changes made by lane net-1 (Web Locks, ED4; the IndexedDB schema facts, ED3) and lane net-2.

### Storage keys for third-party contexts (EC8) and complete clearing (EC11) — `lib.rs`, `webstorage/mod.rs`, new `mercury_clear.rs`

- **What:** `mercury_clear.rs` (new, PolyForm) matches a stored origin descriptor to a site: by the site of its
  host, or by a partition key (`storage_traits::mercury_partition`) either keyed by the site or holding it as the
  embedded host, with an IP host as its own site. `webstorage/mod.rs`'s `take_origins_for_sites` uses it instead of `ServoUrl::parse(..).expect(..)`
  + `registered_domain_name`, so a partition descriptor is clearable and a corrupt one is skipped with a `warn!`
  instead of panicking. `lib.rs` has `pub(crate) mod mercury_clear;`.
- **Why:** EC8 keeps a third party's web storage under a synthetic partition origin; EC11 clears it when the
  site is cleared. Review focus 5 of the net-2 plan.
- **Tested by:** `servo-storage/tests/webstorage.rs` (`clear_data_for_sites_removes_partitions_keyed_by_the_site_and_hosted_on_it`,
  `list_origins_after_a_restart_still_clears_the_partition`) and `tests/mercury_partition.rs`.
- **Drop when:** never (Mercury's own storage partitioning).

### The Web Locks thread — `lib.rs`, `storage_thread.rs`, new `weblocks/mod.rs`

- **What:** `weblocks/mod.rs` (new, MPL-2.0, carries upstream code) is the lock manager and its thread: exclusive and
  shared locks per origin and name, a queue, `ifAvailable`, `steal`, abort, `query()`, and release of everything a client
  holds when it goes away. `lib.rs` has `mod weblocks;` and `pub use weblocks::WebLocksThreadFactory;` (public so the
  integration test can start the thread). `storage_thread.rs` starts the thread beside the others and passes its sender as
  the fifth argument of `StorageThreads::new` (0.8.0 lines about 12, 14, 34, 38 and 44).
- **How a held lock is released when its window, worker or process goes away:** (1) the `LockManager` in the content
  process sends `ClientGone` when it is finalized; (2) while a request waits, the thread probes every second and a client
  whose global is closed answers `ClientGone`; (3) a failed `GenericCallback::send` (the receiving process died) counts as
  "client gone" at any moment. No edit of `servo-constellation`.
- **Why:** `navigator.locks`, servo/servo#47893.
- **Source:** servo/servo#47981 (xbwwj, draft, MPL-2.0, head `a900121b`) for the storage-thread design; LunarWerxs
  `pr/web-locks` commit `23583d753` (MPL-2.0, written with an AI assistant) for the idea that a lock lives as long as the
  promise of its callback and for the scenarios of the tests, rewritten here. The draft did not work as written (a lock was
  never released, `ifAvailable` was inverted, `steal` told nobody, the argument checks never all ran); the differences are
  listed in the lane's notes and the module comment.
- **`query()` probes first:** `LockManager::snapshot_lock_state` probes every client that holds a lock or has a request queued
  and drops the ones that cannot be reached, so a lock whose holder died is not listed (the periodic probe runs only while
  somebody waits, which a `query()` alone does not) (net-1 review, finding 4).
- **Tested by:** unit tests in `weblocks/mod.rs` (with a fake client that becomes unreachable, among them
  `the_snapshot_does_not_list_the_locks_of_a_client_that_cannot_be_reached`) and 13 thread tests in `tests/weblocks.rs`; and
  `tests/weblocks_ipc.rs`, which runs the thread with a **real** `GenericCallback` (an `ipc_channel` pair, `opts.force_ipc`, a
  test target of its own with `servo-base`'s `multiprocess` feature as a dev-dependency): the receiving end of a holder's callback
  is dropped and the lock is released (the waiter is granted), and `query()` stops listing the dead holder's lock. A real content
  process killed while it holds a lock (`--multiprocess`, in a window) is still an open item, and `dom_web_locks_enabled` stays off.
  Run with `make test-servo-storage` (the crate has dev-dependencies, so cargo runs it on its own manifest, with
  `servo-storage-traits` patched in).
- **Drop when:** the Servo bump that contains PR #47981.

### Indexes (ED3) — `indexeddb/engines/sqlite.rs`, new `indexeddb/engines/sqlite/index_rows.rs`

- **What:** the script sends the keys of the record in each index of its store with the put
  (`IndexKeys`, from `servo-storage-traits`), and `index_rows.rs` keeps them: a non-unique index in
  `index_data` (primary key `(index_id, value, object_data_key)`, so records may share a key), a
  unique index in `unique_index_data` (primary key `(index_id, value)`, so a second record with the
  same key is a SQLite constraint violation, which the script reports as a `ConstraintError`). A put
  runs in one savepoint, so a refused put leaves nothing behind (not the record, not a row, not the
  key generator's number); a put again of a record replaces its rows; `delete_item`, `clear`,
  `delete_index` and `delete_store` remove them. The delete of a record's old rows before a
  backfill writes new ones is by `(index_id, object_store_id, object_data_key)`: without
  `object_store_id` it could not use the record lookup index and scanned the table once per
  record, quadratic in a backfill (STO-1b review M2). `index_data_by_record` (created with the tables,
  and once when an older database is opened, like `unique_index_data_by_record`) keeps the delete
  of a record's rows from being a table scan. 0.8.0 lines about 237 (`put_item`), 280 and 294
  (`delete_item`, `clear`), 432 (`delete_index`), 551 (the `PutItem` arm). Net-1 started this with
  the unique indexes only; STO-1b finished it.
- **Index-backed queries (STO-1b):** `AsyncReadOnlyOperation::IterateIndex` reads the rows of one
  index in a key range in index order (`value`, then `object_data_key`), joined with `object_data`
  for the stored value only when it is asked for, with `LIMIT` for a count; `CountIndex` is a SQL
  `COUNT(*)`. Before, the script asked for the whole object store and derived and sorted the index
  in script: linear in the size of the store. A queued request for an index that is gone answers
  nothing.
- **Backfill (STO-1b):** `AsyncSchemaOperation::BackfillIndex` fills the rows of an index created on
  a store that already has records. The script scans the store after `createIndex`, extracts the
  keys of each value and sends them with the hash of the stored bytes; an entry is applied only
  while the record still has those bytes, so a write that ran between the scan and the backfill is
  not overwritten with stale keys. A duplicate in a unique index aborts the upgrade with a
  `ConstraintError`. The inserts of one backfill run in one savepoint.
- **Migration of existing databases (STO-1b review H1):** a database written before this change is
  migrated when it is upgraded. For each index of each existing store, the upgrade asks the
  backend whether the index has rows; an index with none is scanned by the script (which extracts
  its keys) and backfilled, an index that has rows is left alone (`BackfillIndex.only_if_empty`).
  A query on an index whose backfill is queued waits for it (the backend gets the backfill first,
  STO-1b review M1), so a query in the upgrade handler sees the migrated rows. A backfill whose
  store was deleted in the same upgrade does nothing (the upgrade is not aborted). A unique index
  whose stored data has duplicates still aborts the upgrade, as creating it would.
- **Limits:** key extraction stays in script (the backend cannot evaluate key paths). The
  migration fills an index only when it has no rows at all: a partly-filled index (net-1 wrote
  unique rows, older records have none) is not detected.
- **Why:** Dexie-style schemas silently stored duplicates (net-1 review, finding 3), and every
  index query read and sorted the whole store (STO-1b).
- **Tested by:** the unit tests of `index_rows.rs` (rows of both tables, multiEntry, update, range
  delete, clear, delete-index, range and count queries with ordering, bounds, count and value
  choice, backfill and its guards, a unique refusal); they put records through the engine's own
  `put_item`, `delete_item`, `clear` and `delete_index` on an in-memory database made with the
  engine's own `create_tables`. `tests/indexeddb_schema_facts.rs` pins facts about SQLite and
  Servo's schema by hand-written SQL, calls no Mercury code and is **not** evidence for ED3.
- **Drop when:** Servo maintains real index rows and index queries (servo#47893's gaps).

### rusqlite 0.41 (`Cargo.toml`)

- **What:** the crate asks for `rusqlite` 0.41 instead of 0.38. No source file changes for it.
- **Why:** the SQLite that 0.38 bundles can deadlock when two connections close at the same moment, and
  IndexedDB opens a connection for every transaction. The unit tests of `indexeddb/engines/sqlite.rs`
  hung this way in CI, about once in 140 runs. See `third_party/sea-query-rusqlite/MERCURY.md`.
- **Tested by:** `crates/mercury-store/tests/close_together.rs`, and those unit tests.
- **Drop when:** Servo uses `rusqlite` 0.41 or later.

`Cargo.lock` of this crate is changed the same way (`servo-storage-traits` and `sea-query-rusqlite` as path packages, and `rusqlite` 0.41; listed as `unmarked` in `third_party/vendor.toml`), so that `make test-servo-storage` runs against the vendored crates.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-storage.patch` and this directory
once Mercury no longer needs to change the crate.
