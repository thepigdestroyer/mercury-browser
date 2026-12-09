/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

mod cache_storage;
mod client_storage;
// Mercury: facts about the index tables of the IndexedDB store (tests/indexeddb_schema_facts.rs, item 4).
mod indexeddb_schema_facts;
// Mercury: the storage key encoding for third-party contexts (tests/mercury_partition.rs).
mod mercury_partition;
mod storage_thread;
// Mercury: Web Locks (tests/weblocks.rs).
mod weblocks;
mod webstorage;
