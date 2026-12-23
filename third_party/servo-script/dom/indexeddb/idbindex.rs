/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file carries upstream code, hand-ported onto Servo 0.8, from LunarWerxs/servo, branch
// pr/indexeddb (author L0garithmic, MPL-2.0; the branch is AI-written, Co-Authored-By Claude Fable 5.1):
//   4b07849e2 "indexeddb: implement IDBIndex queries, and fix an index cursor losing its position"
//   098e8a02c "indexeddb: do not copy stored values into index records that never read them"
//   c609fcd06 "indexeddb: require a key for index get/getKey, and log failed requests at the source"
// (IDBIndex.get, getKey, getAll, getAllKeys and count, the records of an index derived in script, the
// index cursor that keeps asking through its index, no value copies for key-only queries, and `get` and
// `getKey` requiring a key). Mercury's other changes to this file are marked `Mercury:` where they are.
use std::cell::Cell;
use std::sync::Arc;

use dom_struct::dom_struct;
use js::context::JSContext;
use js::conversions::ToJSValConvertible;
use js::gc::MutableHandleValue;
use js::jsapi::Heap;
use js::jsval::{DoubleValue, JSVal, UndefinedValue};
use js::rust::HandleValue;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::IDBIndexBinding::IDBIndexMethods;
use script_bindings::codegen::GenericBindings::IDBTransactionBinding::IDBTransactionMode;
use script_bindings::domstring::TracedDOMString;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::reflector::{Reflector, reflect_dom_object};
use script_bindings::str::DOMString;
use storage_traits::indexeddb::{
    AsyncOperation, AsyncReadOnlyOperation, AsyncSchemaOperation, IndexBackfillEntry, IndexKeys,
    IndexedDBKeyRange, IndexedDBKeyType, IndexedDBRecord, record_hash,
};

use crate::dom::bindings::codegen::Bindings::IDBCursorBinding::IDBCursorDirection;
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::structuredclone;
use crate::dom::globalscope::GlobalScope;
use crate::dom::idbobjectstore::KeyPath;
use crate::dom::indexeddb::idbcursor::{IDBCursor, IterationParam, ObjectStoreOrIndex};
use crate::dom::indexeddb::idbcursorwithvalue::IDBCursorWithValue;
use crate::dom::indexeddb::idbobjectstore::IDBObjectStore;
use crate::dom::indexeddb::idbrequest::{IDBRequest, RequestSource};
use crate::dom::indexeddb::key::{
    ExtractionResult, clear_pending_exception, convert_value_to_key_range, extract_key,
    index_keys_of, key_type_to_jsval,
};

/// Operations of one index that were made while its backfill was queued and must reach the
/// backend after it (STO-1b review M1). The operation is built (with its reply callback) when the
/// query is made; only the send waits, so the reply is handled exactly as if it had been sent.
pub(crate) struct DeferredIndexOperations<T>(Vec<(u64, T)>);

impl<T> Default for DeferredIndexOperations<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> DeferredIndexOperations<T> {
    fn push(&mut self, request_id: u64, operation: T) {
        self.0.push((request_id, operation));
    }

    fn take(&mut self) -> Vec<(u64, T)> {
        std::mem::take(&mut self.0)
    }
}

#[dom_struct]
pub(crate) struct IDBIndex {
    reflector_: Reflector,
    object_store: Dom<IDBObjectStore>,
    name: DomRefCell<TracedDOMString>,
    multi_entry: bool,
    unique: bool,
    key_path: KeyPath,
    // Mercury: a backfill of this index is queued (createIndex, or the migration of an existing
    // database); queries made meanwhile wait for it (STO-1b review M1).
    backfill_pending: Cell<bool>,
    #[no_trace]
    #[ignore_malloc_size_of = "queued index operations"]
    deferred_operations: DomRefCell<DeferredIndexOperations<AsyncOperation>>,
    #[ignore_malloc_size_of = "mozjs"]
    cached_key_path: Heap<JSVal>,
}

impl IDBIndex {
    pub fn new_inherited(
        object_store: &IDBObjectStore,
        name: DOMString,
        multi_entry: bool,
        unique: bool,
        key_path: KeyPath,
    ) -> IDBIndex {
        IDBIndex {
            reflector_: Reflector::new(),
            object_store: Dom::from_ref(object_store),
            name: DomRefCell::new(name.traced()),
            multi_entry,
            unique,
            key_path,
            backfill_pending: Cell::new(false),
            deferred_operations: DomRefCell::new(DeferredIndexOperations::default()),
            cached_key_path: Heap::default(),
        }
    }

    pub fn new(
        cx: &mut JSContext,
        global: &GlobalScope,
        object_store: &IDBObjectStore,
        name: DOMString,
        multi_entry: bool,
        unique: bool,
        key_path: KeyPath,
    ) -> DomRoot<IDBIndex> {
        reflect_dom_object(
            cx,
            Box::new(IDBIndex::new_inherited(
                object_store,
                name,
                multi_entry,
                unique,
                key_path,
            )),
            global,
        )
    }

    pub(crate) fn object_store(&self) -> DomRoot<IDBObjectStore> {
        DomRoot::from_ref(&self.object_store)
    }

    /// The name of this index, as the backend knows it.
    ///
    /// Mercury: for callers outside this module, where the generated `Name()` method's trait is
    /// not in scope (STO-1b).
    pub(crate) fn index_name(&self) -> String {
        self.Name().to_string()
    }

    // Mercury: a backfill of this index is queued (STO-1b review M1).

    /// Marks that the index has a queued backfill: its queries wait behind it.
    pub(crate) fn set_backfill_pending(&self) {
        self.backfill_pending.set(true);
    }

    pub(crate) fn backfill_pending(&self) -> bool {
        self.backfill_pending.get()
    }

    /// Keeps a built operation until the backfill has been sent.
    pub(crate) fn defer_operation(&self, request_id: u64, operation: AsyncOperation) {
        self.deferred_operations
            .borrow_mut()
            .push(request_id, operation);
    }

    /// Sends the operations that waited for this index's backfill, in the order they were made.
    /// Called right after the backfill operation was sent, so the backend queues it first.
    pub(crate) fn release_after_backfill(&self) {
        self.backfill_pending.set(false);
        let transaction = self.object_store.transaction();
        let operations = self.deferred_operations.borrow_mut().take();
        if transaction.is_finished() || !transaction.is_usable() {
            // The transaction was aborted meanwhile: its requests will never run, like any other
            // request of an aborted transaction.
            return;
        }
        for (request_id, operation) in operations {
            if let Err(error) =
                IDBRequest::send_indexed_operation(&self.object_store, request_id, operation)
            {
                warn!("indexeddb: a deferred index operation was not sent: {error:?}");
            }
        }
    }

    pub(crate) fn verify_not_deleted(&self) -> ErrorResult {
        let stored_name = self.name.borrow().clone().root();
        let transaction = self.object_store.transaction();
        if !self.object_store.has_index(&stored_name) ||
            !transaction
                .get_db()
                .object_store_exists(&self.object_store.get_name())
        {
            return Err(Error::InvalidState(Some(
                "Index or its object store has been deleted".to_owned(),
            )));
        }
        Ok(())
    }

    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-opencursor>
    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-openkeycursor>
    fn open_cursor(
        &self,
        cx: &mut JSContext,
        query: HandleValue,
        direction: IDBCursorDirection,
        key_only: bool,
    ) -> Fallible<DomRoot<IDBRequest>> {
        // Step 1. Let transaction be this’s object store's transaction.
        let transaction = self.object_store.transaction();

        // Step 2. If index or its object store has been deleted, throw an "InvalidStateError" DOMException.
        self.verify_not_deleted()?;

        // Step 3. If transaction is not active, throw a "TransactionInactiveError" DOMException.
        if !transaction.is_active() || !transaction.is_usable() {
            return Err(Error::TransactionInactive(Some(
                "Transaction is not active".to_owned(),
            )));
        }

        // Step 4. Let range be the result of running the steps to convert a value to a key range with query.
        let range = convert_value_to_key_range(cx, query, Some(false))?;

        // Step 5. Let cursor be a new cursor with transaction, direction, source: Index, range.
        let cursor = if key_only {
            IDBCursor::new(
                cx,
                &self.global(),
                &transaction,
                direction,
                false,
                ObjectStoreOrIndex::Index(Dom::from_ref(self)),
                range.clone(),
                key_only,
            )
        } else {
            DomRoot::upcast(IDBCursorWithValue::new(
                cx,
                &self.global(),
                &transaction,
                direction,
                false,
                ObjectStoreOrIndex::Index(Dom::from_ref(self)),
                range.clone(),
                key_only,
            ))
        };

        // Step 6. Asynchronously execute a request with iteration_param.
        let iteration_param = IterationParam {
            cursor: Trusted::new(&cursor),
            key: None,
            primary_key: None,
            count: None,
        };

        // Mercury: the records of an index come from the index's own rows in the backend (STO-1b),
        // in index order and already in `range`; the reply handler keeps them for the later steps
        // of the cursor (see `IDBCursor`).
        let index_param = IndexQueryParam {
            index: Trusted::new(self),
            range: range.clone(),
            count: None,
            kind: IndexQueryKind::Cursor,
            generation: self.object_store.write_generation(),
            snapshot: None,
        };

        IDBRequest::execute_async_indexed_behind_backfill(
            cx,
            &self.object_store,
            self,
            |callback| {
                AsyncOperation::ReadOnly(AsyncReadOnlyOperation::IterateIndex {
                    callback,
                    index_name: self.Name().to_string(),
                    key_range: range,
                    count: None,
                    needs_values: !key_only,
                })
            },
            None,
            Some(iteration_param),
            Some(index_param),
        )
        .inspect(|request| {
            // Mercury: the source of the request is this index.
            request.set_source(Some(RequestSource::Index(Dom::from_ref(self))));
            cursor.set_request(request)
        })
    }

    /// The checks every index query makes before it creates a request.
    ///
    /// Mercury: shared by get, getKey, getAll, getAllKeys and count.
    fn check_usable(&self) -> ErrorResult {
        // Step: If index or its object store has been deleted, throw an "InvalidStateError" DOMException.
        self.verify_not_deleted()?;

        // Step: If transaction is not active, throw a "TransactionInactiveError" DOMException.
        let transaction = self.object_store.transaction();
        if !transaction.is_active() || !transaction.is_usable() {
            return Err(Error::TransactionInactive(Some(
                "Transaction is not active".to_owned(),
            )));
        }
        Ok(())
    }

    /// Runs an index query that is not a cursor: get, getKey, getAll, getAllKeys and count.
    ///
    /// Mercury: the backend keeps the rows of every index and answers the query from them
    /// (STO-1b): the key range and the count are applied in SQL, and the reply handler answers
    /// with the records it gets. It used to ask for the whole object store and derive the index
    /// in script, which was linear in the size of the store.
    fn query(
        &self,
        cx: &mut JSContext,
        query: HandleValue,
        kind: IndexQueryKind,
        count: Option<u32>,
        needs_values: bool,
    ) -> Fallible<DomRoot<IDBRequest>> {
        self.check_usable()?;

        // The range applies to the keys of this index, not to those of the object store. get() and
        // getKey() ask for one record and so require a key (a "DataError" DOMException otherwise);
        // the others treat an absent query as the whole index.
        let null_disallowed = matches!(kind, IndexQueryKind::Get | IndexQueryKind::GetKey);
        let range = convert_value_to_key_range(cx, query, Some(null_disallowed))?;

        let index_param = IndexQueryParam {
            index: Trusted::new(self),
            range: range.clone(),
            count,
            kind,
            generation: self.object_store.write_generation(),
            snapshot: None,
        };

        // get() and getKey() want one record: the backend can stop after the first.
        let backend_count = match kind {
            IndexQueryKind::Get | IndexQueryKind::GetKey => Some(1),
            _ => count,
        };

        if kind == IndexQueryKind::Count {
            return IDBRequest::execute_async_indexed_behind_backfill(
                cx,
                &self.object_store,
                self,
                |callback| {
                    AsyncOperation::ReadOnly(AsyncReadOnlyOperation::CountIndex {
                        callback,
                        index_name: self.Name().to_string(),
                        key_range: range,
                    })
                },
                None,
                None,
                Some(index_param),
            )
            .inspect(|request| {
                request.set_source(Some(RequestSource::Index(Dom::from_ref(self))));
            });
        }

        IDBRequest::execute_async_indexed_behind_backfill(
            cx,
            &self.object_store,
            self,
            |callback| {
                AsyncOperation::ReadOnly(AsyncReadOnlyOperation::IterateIndex {
                    callback,
                    index_name: self.Name().to_string(),
                    key_range: range,
                    count: backend_count,
                    needs_values,
                })
            },
            None,
            None,
            Some(index_param),
        )
        .inspect(|request| {
            // Mercury: the source of the request is this index.
            request.set_source(Some(RequestSource::Index(Dom::from_ref(self))));
        })
    }

    // Mercury: the keys that `value` has in this index (net-1 review, finding 3; every index since
    // STO-1b): one key, one per member of a multiEntry key, or none when the value has no valid key
    // for it. A value whose key extraction throws has none either (the exception is not the put's).
    pub(crate) fn index_keys_of(&self, cx: &mut JSContext, value: HandleValue) -> IndexKeys {
        let keys = match extract_key(cx, value, &self.key_path, Some(self.multi_entry)) {
            Ok(ExtractionResult::Key(key)) => index_keys_of(key, self.multi_entry),
            Ok(ExtractionResult::Invalid | ExtractionResult::Failure) => Vec::new(),
            Err(_) => {
                clear_pending_exception(cx);
                Vec::new()
            },
        };
        IndexKeys {
            index_name: self.Name().to_string(),
            keys,
        }
    }

    /// The keys of each stored record in this index: the key path is evaluated over the record's
    /// value, a record whose value has no valid key for the index is not in it, and a multiEntry key
    /// gives one key per member. Read by a backfill (`backfill`), which needs the keys of records
    /// that existed before the index.
    fn extracted_entries(
        &self,
        cx: &mut JSContext,
        global: &GlobalScope,
        store_records: Vec<IndexedDBRecord>,
    ) -> Vec<(IndexedDBRecord, Vec<IndexedDBKeyType>)> {
        let mut entries = Vec::with_capacity(store_records.len());

        for record in store_records {
            rooted!(&in(cx) let mut value = UndefinedValue());
            let read = postcard::from_bytes(&record.value)
                .map_err(|_| ())
                .and_then(|data| {
                    structuredclone::read(cx, global, data, value.handle_mut()).map_err(|_| ())
                });
            if read.is_err() {
                warn!("indexeddb: a stored value could not be read to build an index");
                clear_pending_exception(cx);
                continue;
            }

            // If extracting the key throws, or the key is invalid, or the value has none, the record
            // is not in the index (the exception does not propagate).
            let extracted = extract_key(cx, value.handle(), &self.key_path, Some(self.multi_entry));
            let keys = match extracted {
                Ok(ExtractionResult::Key(key)) => index_keys_of(key, self.multi_entry),
                Ok(ExtractionResult::Invalid | ExtractionResult::Failure) => continue,
                Err(_) => {
                    clear_pending_exception(cx);
                    continue;
                },
            };
            entries.push((record, keys));
        }

        entries
    }

    /// Fills the rows of this index for records that existed before it was created (STO-1b): the
    /// keys of each stored record, with the hash of the stored bytes they came from, are sent to the
    /// backend, which applies an entry only while the record still has those bytes.
    ///
    /// Mercury: called by the reply handler of the upgrade scan that `createIndex` queues.
    pub(crate) fn backfill(
        &self,
        cx: &mut JSContext,
        global: &GlobalScope,
        store_records: Vec<IndexedDBRecord>,
        // Mercury: the migration of an existing database fills only an index with no rows
        // (STO-1b review H1).
        only_if_empty: bool,
    ) -> Result<(), Error> {
        // The index was deleted (and maybe another one took its name) since the scan was queued.
        if !self.object_store.current_index_instance_is(self) {
            return Ok(());
        }
        let entries = backfill_entries_from(self.extracted_entries(cx, global, store_records));
        let callback = self.object_store.transaction().create_abort_callback()?;
        self.object_store
            .send_schema_operation(AsyncSchemaOperation::BackfillIndex {
                callback,
                index_name: self.Name().to_string(),
                entries,
                only_if_empty,
            })
    }
}

/// The backfill entries of one index from the extracted keys of each stored record. Pure, so that
/// it can be tested without a JavaScript context.
fn backfill_entries_from(
    entries: Vec<(IndexedDBRecord, Vec<IndexedDBKeyType>)>,
) -> Vec<IndexBackfillEntry> {
    entries
        .into_iter()
        .map(|(record, keys)| IndexBackfillEntry {
            primary_key: record.primary_key,
            keys,
            value_hash: record_hash(&record.value),
        })
        .collect()
}

/// What an index query hands back once the records of the index have been derived.
///
/// Mercury: from LunarWerxs pr/indexeddb 4b07849e2.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum IndexQueryKind {
    /// The referenced value of the first record in the range.
    Get,
    /// The primary key of the first record in the range.
    GetKey,
    /// The referenced value of every record in the range.
    GetAll,
    /// The primary key of every record in the range.
    GetAllKeys,
    /// How many records are in the range.
    Count,
    /// The records go to a cursor instead of being the answer.
    Cursor,
    /// The records are the object store's, scanned to fill a new index's rows (STO-1b).
    Backfill,
    /// The count says whether an index of an existing database has no rows; if it has none, a
    /// scan and a backfill are queued (the migration of an existing database, STO-1b review H1).
    MigrationCheck,
    /// Like [`Self::Backfill`], for the migration: the index is only filled while it has no rows.
    MigrationBackfill,
}

/// Everything the reply handler of an `IDBRequest` needs to turn the scan of an object store into
/// the answer to one index query (or into the records one cursor step chooses from).
///
/// Mercury: from LunarWerxs pr/indexeddb 4b07849e2 and 098e8a02c.
#[derive(Clone)]
pub(crate) struct IndexQueryParam {
    pub(crate) index: Trusted<IDBIndex>,
    pub(crate) range: IndexedDBKeyRange,
    pub(crate) count: Option<u32>,
    pub(crate) kind: IndexQueryKind,
    /// The write generation of the object store when the request was made (see
    /// `IDBObjectStore::write_generation`).
    ///
    /// Mercury: net-1 review, finding 3.
    pub(crate) generation: u64,
    /// For a cursor step: the records of the index that the cursor derived at the generation above, when
    /// it has them. The step then asks the backend for nothing (see `execute_iteration`) and reads them
    /// instead of deriving the index again from the whole object store.
    pub(crate) snapshot: Option<Arc<Vec<IndexedDBRecord>>>,
}

impl IndexQueryParam {
    /// Builds the answer of a query that is not a cursor from the records of the index that are in
    /// its range, honouring the `count` limit.
    pub(crate) fn answer(
        &self,
        cx: &mut JSContext,
        global: &GlobalScope,
        records: &[IndexedDBRecord],
        mut answer: MutableHandleValue,
    ) -> Result<(), Error> {
        let limit = match self.count {
            Some(0) | None => records.len(),
            Some(count) => (count as usize).min(records.len()),
        };

        match self.kind {
            IndexQueryKind::Get => match records.first() {
                Some(record) => read_value(cx, global, record, answer)?,
                // A query that matches nothing resolves with undefined, not with an error.
                None => answer.set(UndefinedValue()),
            },
            IndexQueryKind::GetKey => match records.first() {
                Some(record) => key_type_to_jsval(cx, &record.primary_key, answer),
                None => answer.set(UndefinedValue()),
            },
            IndexQueryKind::GetAll => {
                rooted!(&in(cx) let mut values = vec![JSVal::default(); limit]);
                for (i, record) in records.iter().take(limit).enumerate() {
                    read_value(cx, global, record, values.handle_mut_at(i))?;
                }
                values.to_jsval(cx, answer);
            },
            IndexQueryKind::GetAllKeys => {
                rooted!(&in(cx) let mut keys = vec![JSVal::default(); limit]);
                for (i, record) in records.iter().take(limit).enumerate() {
                    key_type_to_jsval(cx, &record.primary_key, keys.handle_mut_at(i));
                }
                keys.to_jsval(cx, answer);
            },
            IndexQueryKind::Count => answer.set(DoubleValue(records.len() as f64)),
            IndexQueryKind::Cursor |
            IndexQueryKind::Backfill |
            IndexQueryKind::MigrationCheck |
            IndexQueryKind::MigrationBackfill => {
                return Err(Error::InvalidState(Some(
                    "A cursor or backfill query does not answer directly".to_owned(),
                )));
            },
        }
        Ok(())
    }
}

/// Reads the stored value of a record into a JavaScript value.
fn read_value(
    cx: &mut JSContext,
    global: &GlobalScope,
    record: &IndexedDBRecord,
    answer: MutableHandleValue,
) -> Result<(), Error> {
    let data = postcard::from_bytes(&record.value).map_err(|_| {
        warn!(
            "indexeddb: index record value failed to decode ({} bytes)",
            record.value.len()
        );
        Error::Data(None)
    })?;
    structuredclone::read(cx, global, data, answer)
        .map(|_ports| ())
        .inspect_err(|_| warn!("indexeddb: index record value failed structured deserialize"))
}

impl IDBIndexMethods<crate::DomTypeHolder> for IDBIndex {
    /// <https://www.w3.org/TR/IndexedDB/#dom-idbindex-name>
    fn Name(&self) -> DOMString {
        self.name.borrow().clone().root()
    }

    /// <https://www.w3.org/TR/IndexedDB/#ref-for-dom-idbindex-name%E2%91%A2>
    fn SetName(&self, name: DOMString) -> ErrorResult {
        // Step 1: Let name be the given value.
        // Step 2: Let transaction be this’s transaction.
        let transaction = self.object_store.transaction();

        // Step 3: Let index be this’s index.
        // We do not have an explicit object representing the underlying index.

        // Step 4: If transaction is not an upgrade transaction, throw an "InvalidStateError" DOMException.
        if transaction.get_mode() != IDBTransactionMode::Versionchange {
            return Err(Error::InvalidState(Some(
                "Transaction is not an upgrade transaction".to_owned(),
            )));
        }

        // Step 5: If transaction’s state is not active, then throw a "TransactionInactiveError" DOMException.
        if !transaction.is_active() {
            return Err(Error::TransactionInactive(Some(
                "Transaction is not active while updating index name".to_owned(),
            )));
        }

        // Step 6: If index or index’s object store has been deleted, throw an "InvalidStateError" DOMException.
        let mut stored_name = self.name.borrow_mut();
        if !self.object_store.has_index(&stored_name) ||
            !transaction
                .get_db()
                .object_store_exists(&self.object_store.get_name())
        {
            return Err(Error::InvalidState(Some(
                "Index or its object store has been deleted".to_owned(),
            )));
        }

        // Step 7: If index’s name is equal to name, terminate these steps.
        if *stored_name == *name {
            return Ok(());
        }

        // Step 8: If an index named name already exists in index’s object store, throw a "ConstraintError" DOMException.
        if self.object_store.has_index(&name) {
            return Err(Error::Constraint(Some(
                "An index with the given name already exists".to_owned(),
            )));
        }

        // Step 9: Set index’s name to name.
        // Mercury: `?`: the rename can fail now, with nothing changed, instead of going on locally.
        self.object_store.rename_index(&stored_name, &name)?;

        // Step 10: Set this’s name to name.
        *stored_name = name.traced();
        Ok(())
    }

    /// <https://www.w3.org/TR/IndexedDB/#dom-idbindex-objectstore>
    fn ObjectStore(&self) -> DomRoot<IDBObjectStore> {
        self.object_store.as_rooted()
    }

    /// <https://www.w3.org/TR/IndexedDB/#dom-idbindex-multientry>
    fn MultiEntry(&self) -> bool {
        self.multi_entry
    }

    /// <https://www.w3.org/TR/IndexedDB/#dom-idbindex-unique>
    fn Unique(&self) -> bool {
        self.unique
    }

    /// <https://www.w3.org/TR/IndexedDB/#dom-idbindex-keypath>
    fn KeyPath(&self, cx: &mut JSContext, mut retval: MutableHandleValue) {
        if self.cached_key_path.get().is_undefined() {
            match &self.key_path {
                KeyPath::String(string) => string.to_jsval(cx, retval.reborrow()),
                KeyPath::StringSequence(sequence) => sequence.to_jsval(cx, retval.reborrow()),
            }
            self.cached_key_path.set(retval.get());
        } else {
            retval.set(self.cached_key_path.get());
        }
    }

    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-get>
    fn Get(&self, cx: &mut JSContext, query: HandleValue) -> Fallible<DomRoot<IDBRequest>> {
        self.query(cx, query, IndexQueryKind::Get, None, true)
    }

    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-getkey>
    fn GetKey(&self, cx: &mut JSContext, query: HandleValue) -> Fallible<DomRoot<IDBRequest>> {
        self.query(cx, query, IndexQueryKind::GetKey, None, false)
    }

    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-getall>
    fn GetAll(
        &self,
        cx: &mut JSContext,
        query: HandleValue,
        count: Option<u32>,
    ) -> Fallible<DomRoot<IDBRequest>> {
        self.query(cx, query, IndexQueryKind::GetAll, count, true)
    }

    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-getallkeys>
    fn GetAllKeys(
        &self,
        cx: &mut JSContext,
        query: HandleValue,
        count: Option<u32>,
    ) -> Fallible<DomRoot<IDBRequest>> {
        self.query(cx, query, IndexQueryKind::GetAllKeys, count, false)
    }

    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-count>
    fn Count(&self, cx: &mut JSContext, query: HandleValue) -> Fallible<DomRoot<IDBRequest>> {
        self.query(cx, query, IndexQueryKind::Count, None, false)
    }

    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-opencursor>
    fn OpenCursor(
        &self,
        cx: &mut JSContext,
        query: HandleValue,
        direction: IDBCursorDirection,
    ) -> Fallible<DomRoot<IDBRequest>> {
        self.open_cursor(cx, query, direction, false)
    }

    /// <https://www.w3.org/TR/IndexedDB-3/#dom-idbindex-openkeycursor>
    fn OpenKeyCursor(
        &self,
        cx: &mut JSContext,
        query: HandleValue,
        direction: IDBCursorDirection,
    ) -> Fallible<DomRoot<IDBRequest>> {
        self.open_cursor(cx, query, direction, true)
    }
}

// Mercury: tests for the pure part of a backfill (no JavaScript context).
#[cfg(test)]
mod tests {
    use storage_traits::indexeddb::{IndexedDBKeyType, IndexedDBRecord, record_hash};

    use super::{DeferredIndexOperations, backfill_entries_from};

    fn number(n: f64) -> IndexedDBKeyType {
        IndexedDBKeyType::Number(n)
    }

    fn string(s: &str) -> IndexedDBKeyType {
        IndexedDBKeyType::String(s.to_owned())
    }

    /// A stored record with primary key `id` whose stored bytes are `value`.
    fn stored(id: u8, value: Vec<u8>) -> IndexedDBRecord {
        IndexedDBRecord {
            key: number(f64::from(id)),
            primary_key: number(f64::from(id)),
            value,
        }
    }

    #[test]
    fn each_record_becomes_one_entry_with_its_keys_and_the_hash_of_its_stored_bytes() {
        let entries = backfill_entries_from(vec![
            (stored(1, vec![10, 11]), vec![string("a"), string("b")]),
            (stored(2, vec![20]), vec![]),
        ]);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].primary_key, number(1.0));
        assert_eq!(entries[0].keys, vec![string("a"), string("b")]);
        assert_eq!(entries[0].value_hash, record_hash(&[10, 11]));
        assert_eq!(entries[1].primary_key, number(2.0));
        assert!(entries[1].keys.is_empty());
        assert_eq!(entries[1].value_hash, record_hash(&[20]));
    }

    #[test]
    fn an_empty_scan_gives_no_entries() {
        assert!(backfill_entries_from(vec![]).is_empty());
    }

    // Mercury: operations made while a backfill is queued are kept in order and released
    // together after it (STO-1b review M1), so the backend processes the backfill first.
    #[test]
    fn deferred_operations_keep_their_order_until_the_backfill_is_sent() {
        let mut deferred: DeferredIndexOperations<&str> = DeferredIndexOperations::default();
        deferred.push(1, "get");
        deferred.push(2, "getAll");
        deferred.push(3, "cursor");
        assert_eq!(
            deferred.take(),
            vec![(1, "get"), (2, "getAll"), (3, "cursor")]
        );
        assert!(deferred.take().is_empty());
    }
}
