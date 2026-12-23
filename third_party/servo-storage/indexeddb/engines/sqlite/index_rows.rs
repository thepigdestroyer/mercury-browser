// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: the rows of the indexes of an object store (net-1 review, finding 3; all indexes and
// index-backed queries since STO-1b). A new Mercury file; nothing in it is copied from Servo or
// another project. The hooks are in `../sqlite.rs`; `servo-storage/MERCURY.md` lists them.

//! The rows of the indexes of an object store.
//!
//! Servo 0.8's SQLite backend creates the tables `index_data` and `unique_index_data` but writes
//! neither: it stores values as opaque structured-clone blobs and cannot evaluate a key path, so
//! the keys have to come from the script. A unique index cannot be enforced in script either,
//! because a put has to be refused when it is executed, in order with the other requests of its
//! transaction.
//!
//! So the script sends the keys of the record in each index of the store with the put
//! ([`IndexKeys`]), and this module keeps them: non-unique indexes in `index_data` (primary key
//! `(index_id, value, object_data_key)`: several records may share a key), unique indexes in
//! `unique_index_data` (primary key `(index_id, value)`: a second record with the same key is a
//! constraint violation). The rows are replaced when a record is put again and removed when a
//! record, a store or an index goes. Index queries ([`get_records`], [`count_records`]) read these
//! rows in key order instead of scanning the object store, and [`backfill`] fills the rows of an
//! index that was created after its records.
//!
//! An index created before this change (or before `backfill` existed) has no rows until it is
//! migrated: the script scans the store on the next upgrade and sends them ([`backfill`] with
//! `only_if_empty`), because only the script can derive its keys (the backend cannot evaluate a
//! key path). A violation is reported as the SQLite error text `ConstraintViolation`, which the
//! script turns into a `ConstraintError`.

use std::collections::HashSet;

use rusqlite::types::{Type, Value};
use rusqlite::{Connection, Error, OptionalExtension, Row, params, params_from_iter};
use storage_traits::indexeddb::{
    IndexBackfillEntry, IndexKeys, IndexedDBKeyRange, IndexedDBKeyType, IndexedDBRecord,
    PutItemResult, record_hash,
};

use super::{SqliteEngine, encoding, object_store_model};

/// One index of an object store, as the row tables need it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct IndexRow {
    id: i64,
    unique: bool,
}

impl IndexRow {
    fn lookup(
        connection: &Connection,
        store_id: i32,
        index_name: &str,
    ) -> Result<Option<IndexRow>, Error> {
        connection
            .query_row(
                "SELECT id, unique_index FROM object_store_index \
                 WHERE object_store_id = ? AND name = ?",
                params![store_id, index_name],
                |row| {
                    Ok(IndexRow {
                        id: row.get(0)?,
                        unique: row.get(1)?,
                    })
                },
            )
            .optional()
    }

    fn table(&self) -> &'static str {
        if self.unique {
            "unique_index_data"
        } else {
            "index_data"
        }
    }

    /// Inserts one row for `value` (already serialized) of the record `record` (already
    /// serialized).
    fn insert(
        &self,
        connection: &Connection,
        store_id: i32,
        value: &[u8],
        record: &[u8],
    ) -> Result<(), Error> {
        if self.unique {
            connection.execute(
                "INSERT INTO unique_index_data (index_id, value, object_store_id, object_data_key) \
                 VALUES (?, ?, ?, ?)",
                params![self.id, value, store_id, record],
            )?;
        } else {
            connection.execute(
                "INSERT INTO index_data (index_id, value, object_data_key, object_store_id) \
                 VALUES (?, ?, ?, ?)",
                params![self.id, value, record, store_id],
            )?;
        }
        Ok(())
    }
}

/// Whether the store has an index at all: only then are there rows to keep, and only then is a
/// delete or a clear worth the extra work.
pub(super) fn store_has_index(connection: &Connection, store_id: i32) -> Result<bool, Error> {
    connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM object_store_index WHERE object_store_id = ?)",
        params![store_id],
        |row| row.get(0),
    )
}

/// `SqliteEngine::put_item` inside one savepoint, so that a put that an index refuses leaves nothing
/// behind: not the record, not a row, not the key generator's number. Without keys to keep there is
/// nothing to refuse, and the put is exactly Servo's.
pub(super) fn put_item_atomically(
    connection: &Connection,
    store: object_store_model::Model,
    key: IndexedDBKeyType,
    value: Vec<u8>,
    should_overwrite: bool,
    key_generator_current_number: Option<i64>,
    index_keys: &[IndexKeys],
) -> Result<PutItemResult, Error> {
    if index_keys.is_empty() {
        return SqliteEngine::put_item(
            connection,
            store,
            key,
            value,
            should_overwrite,
            key_generator_current_number,
            index_keys,
        );
    }
    connection.execute_batch("SAVEPOINT mercury_put")?;
    let result = SqliteEngine::put_item(
        connection,
        store,
        key,
        value,
        should_overwrite,
        key_generator_current_number,
        index_keys,
    );
    if result.is_ok() {
        connection.execute_batch("RELEASE mercury_put")?;
    } else {
        // Undo, then release the savepoint itself; the put's own error is what the caller reports.
        let _ = connection.execute_batch("ROLLBACK TO mercury_put; RELEASE mercury_put");
    }
    result
}

/// Replaces the rows of the record `serialized_key` of store `store_id` with the keys it has now, in
/// each index the put names. On a constraint violation the error is returned and the caller rolls
/// the put back (see `put_item`).
pub(super) fn replace_rows(
    connection: &Connection,
    store_id: i32,
    serialized_key: &[u8],
    index_keys: &[IndexKeys],
) -> Result<(), Error> {
    if index_keys.is_empty() {
        // A store with no index (or an old caller) has no rows to keep or to replace.
        return Ok(());
    }
    remove_rows_of_record(connection, store_id, serialized_key)?;
    for entry in index_keys {
        // An index that is gone has nothing to check.
        let Some(index) = IndexRow::lookup(connection, store_id, &entry.index_name)? else {
            continue;
        };
        // The members of a multiEntry key are distinct, but a caller that repeats one must not
        // collide with itself (the primary keys of both tables include the value).
        let mut written: HashSet<Vec<u8>> = HashSet::new();
        for key in &entry.keys {
            let serialized = encoding::serialize(key);
            if !written.insert(serialized.clone()) {
                continue;
            }
            index.insert(connection, store_id, &serialized, serialized_key)?;
        }
    }
    Ok(())
}

/// Removes the rows of one record from both row tables.
///
/// Mercury: `object_store_id` is part of the WHERE of the backfill deletes as well (STO-1b review
/// M2): `index_data_by_record` is `(object_store_id, object_data_key)`, so a delete without it is
/// a scan of the table per record (quadratic in a backfill).
pub(super) const DELETE_ROWS_OF_RECORD_INDEX_DATA: &str =
    "DELETE FROM index_data WHERE index_id = ? AND object_store_id = ? AND object_data_key = ?";
pub(super) const DELETE_ROWS_OF_RECORD_UNIQUE_INDEX_DATA: &str = "DELETE FROM unique_index_data \
     WHERE index_id = ? AND object_store_id = ? AND object_data_key = ?";

fn remove_rows_of_record(
    connection: &Connection,
    store_id: i32,
    serialized_key: &[u8],
) -> Result<(), Error> {
    connection.execute(
        "DELETE FROM index_data WHERE object_store_id = ? AND object_data_key = ?",
        params![store_id, serialized_key],
    )?;
    connection.execute(
        "DELETE FROM unique_index_data WHERE object_store_id = ? AND object_data_key = ?",
        params![store_id, serialized_key],
    )?;
    Ok(())
}

/// Removes the rows of the records `serialized_keys` of store `store_id` (records that are deleted).
pub(super) fn remove_rows_of_records(
    connection: &Connection,
    store_id: i32,
    serialized_keys: &[Vec<u8>],
) -> Result<(), Error> {
    if serialized_keys.is_empty() {
        return Ok(());
    }
    let mut index_statement = connection
        .prepare("DELETE FROM index_data WHERE object_store_id = ? AND object_data_key = ?")?;
    let mut unique_statement = connection.prepare(
        "DELETE FROM unique_index_data WHERE object_store_id = ? AND object_data_key = ?",
    )?;
    for key in serialized_keys {
        index_statement.execute(params![store_id, key])?;
        unique_statement.execute(params![store_id, key])?;
    }
    Ok(())
}

/// Removes every row of store `store_id` (`clear`).
pub(super) fn remove_rows_of_store(connection: &Connection, store_id: i32) -> Result<(), Error> {
    connection.execute(
        "DELETE FROM index_data WHERE object_store_id = ?",
        params![store_id],
    )?;
    connection.execute(
        "DELETE FROM unique_index_data WHERE object_store_id = ?",
        params![store_id],
    )?;
    Ok(())
}

/// Removes the rows of the index `index_name` of store `store_id` (the index is deleted).
pub(super) fn remove_rows_of_index(
    connection: &Connection,
    store_id: i32,
    index_name: &str,
) -> Result<(), Error> {
    for table in ["index_data", "unique_index_data"] {
        connection.execute(
            &format!(
                "DELETE FROM {table} WHERE index_id IN \
                 (SELECT id FROM object_store_index WHERE object_store_id = ? AND name = ?)"
            ),
            params![store_id, index_name],
        )?;
    }
    Ok(())
}

/// Fills the rows of the index `index_name` from records that existed before it. Each entry is
/// applied only if the record still has the bytes its keys were extracted from (`value_hash`): a
/// put that ran between the scan and this operation wrote its own rows and is not overwritten with
/// stale ones. A duplicate in a unique index is a constraint violation, which aborts the upgrade
/// transaction as the specification says.
pub(super) fn backfill(
    connection: &Connection,
    store_id: i32,
    index_name: &str,
    entries: &[IndexBackfillEntry],
    // Mercury: an index that already has rows is left alone (the migration of an existing
    // database, STO-1b review H1): its rows are the put's and may be complete already.
    only_if_empty: bool,
) -> Result<(), Error> {
    let Some(index) = IndexRow::lookup(connection, store_id, index_name)? else {
        // The index was deleted again before the backfill ran; its rows are gone with it.
        return Ok(());
    };
    if only_if_empty {
        let has_rows: bool = connection.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM {} WHERE index_id = ?)",
                index.table()
            ),
            params![index.id],
            |row| row.get(0),
        )?;
        if has_rows {
            return Ok(());
        }
    }
    connection.execute_batch("SAVEPOINT mercury_backfill")?;
    let result = (|| {
        let mut stored_data = connection
            .prepare("SELECT data FROM object_data WHERE object_store_id = ? AND key = ?")?;
        for entry in entries {
            let primary_key = encoding::serialize(&entry.primary_key);
            let data: Option<Vec<u8>> = stored_data
                .query_row(params![store_id, primary_key], |row| row.get(0))
                .optional()?;
            // The record is gone, or was written again since it was scanned.
            let Some(data) = data else {
                continue;
            };
            if record_hash(&data) != entry.value_hash {
                continue;
            }
            // Its rows for this index are the scanned ones (they may exist already: a put that
            // ran after the scan wrote the same keys, the hash says the value is the same).
            if index.unique {
                connection.execute(
                    DELETE_ROWS_OF_RECORD_UNIQUE_INDEX_DATA,
                    params![index.id, store_id, primary_key],
                )?;
            } else {
                connection.execute(
                    DELETE_ROWS_OF_RECORD_INDEX_DATA,
                    params![index.id, store_id, primary_key],
                )?;
            }
            let mut written: HashSet<Vec<u8>> = HashSet::new();
            for key in &entry.keys {
                let serialized = encoding::serialize(key);
                if !written.insert(serialized.clone()) {
                    continue;
                }
                index.insert(connection, store_id, &serialized, &primary_key)?;
            }
        }
        Ok(())
    })();
    if result.is_ok() {
        connection.execute_batch("RELEASE mercury_backfill")?;
    } else {
        let _ = connection.execute_batch("ROLLBACK TO mercury_backfill; RELEASE mercury_backfill");
    }
    result
}

/// Appends the key range to `sql`, on the column `value` of either row table, and pushes its bounds
/// to `values`.
fn push_range(sql: &mut String, values: &mut Vec<Value>, range: &IndexedDBKeyRange) {
    if let Some(lower) = range.lower.as_ref() {
        sql.push_str(if range.lower_open {
            " AND value > ?"
        } else {
            " AND value >= ?"
        });
        values.push(encoding::serialize(lower).into());
    }
    if let Some(upper) = range.upper.as_ref() {
        sql.push_str(if range.upper_open {
            " AND value < ?"
        } else {
            " AND value <= ?"
        });
        values.push(encoding::serialize(upper).into());
    }
}

fn record_from_row(row: &Row<'_>, needs_values: bool) -> Result<IndexedDBRecord, Error> {
    let key: Vec<u8> = row.get(0)?;
    let primary_key: Vec<u8> = row.get(1)?;
    let value: Vec<u8> = if needs_values {
        row.get(2)?
    } else {
        Vec::new()
    };
    let key = encoding::deserialize(&key)
        .ok_or_else(|| Error::FromSqlConversionFailure(0, Type::Blob, "index key".into()))?;
    let primary_key = encoding::deserialize(&primary_key)
        .ok_or_else(|| Error::FromSqlConversionFailure(1, Type::Blob, "object store key".into()))?;
    Ok(IndexedDBRecord {
        key,
        primary_key,
        value,
    })
}

/// The records of the index `index_name` of store `store_id` in `range`, in index order (key, then
/// primary key), at most `count` of them, with the stored value only when `needs_values`.
pub(super) fn get_records(
    connection: &Connection,
    store_id: i32,
    index_name: &str,
    range: IndexedDBKeyRange,
    count: Option<u32>,
    needs_values: bool,
) -> Result<Vec<IndexedDBRecord>, Error> {
    let Some(index) = IndexRow::lookup(connection, store_id, index_name)? else {
        return Ok(Vec::new());
    };
    let mut sql = String::from("SELECT i.value, i.object_data_key");
    if needs_values {
        sql.push_str(", o.data");
    }
    sql.push_str(&format!(
        " FROM {} i JOIN object_data o \
         ON o.object_store_id = i.object_store_id AND o.key = i.object_data_key \
         WHERE i.index_id = ?",
        index.table()
    ));
    let mut values: Vec<Value> = vec![index.id.into()];
    push_range(&mut sql, &mut values, &range);
    sql.push_str(" ORDER BY i.value, i.object_data_key");
    if let Some(count) = count {
        sql.push_str(" LIMIT ?");
        values.push(i64::from(count).into());
    }
    let mut statement = connection.prepare(&sql)?;
    let records = statement
        .query_map(params_from_iter(values), |row| {
            record_from_row(row, needs_values)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(records)
}

/// How many records of the index `index_name` of store `store_id` are in `range`.
pub(super) fn count_records(
    connection: &Connection,
    store_id: i32,
    index_name: &str,
    range: IndexedDBKeyRange,
) -> Result<u64, Error> {
    let Some(index) = IndexRow::lookup(connection, store_id, index_name)? else {
        return Ok(0);
    };
    let mut sql = format!("SELECT COUNT(*) FROM {} WHERE index_id = ?", index.table());
    let mut values: Vec<Value> = vec![index.id.into()];
    push_range(&mut sql, &mut values, &range);
    let count: i64 = connection.query_row(&sql, params_from_iter(values), |row| row.get(0))?;
    Ok(count as u64)
}

#[cfg(test)]
mod tests {
    use storage_traits::indexeddb::KeyPath;

    use super::super::create;
    use super::*;

    fn number(value: f64) -> IndexedDBKeyType {
        IndexedDBKeyType::Number(value)
    }

    fn text(value: &str) -> IndexedDBKeyType {
        IndexedDBKeyType::String(value.to_owned())
    }

    fn keys(index: &str, keys: Vec<IndexedDBKeyType>) -> Vec<IndexKeys> {
        vec![IndexKeys {
            index_name: index.to_owned(),
            keys,
        }]
    }

    /// An in-memory database with one store, `people`, a non-unique index `by_name` and a unique one
    /// `by_email`, made with the engine's own `create_tables`, `create_store` and `create_index`.
    fn database() -> (Connection, object_store_model::Model) {
        let connection = Connection::open_in_memory().unwrap();
        create::create_tables(&connection).unwrap();
        SqliteEngine::create_store(&connection, "people", None, false).unwrap();
        SqliteEngine::create_index(
            &connection,
            "people",
            "by_email".to_owned(),
            KeyPath::String("email".to_owned()),
            true,
            false,
        )
        .unwrap();
        SqliteEngine::create_index(
            &connection,
            "people",
            "by_name".to_owned(),
            KeyPath::String("name".to_owned()),
            false,
            false,
        )
        .unwrap();
        let store = SqliteEngine::object_store_by_name(&connection, "people").unwrap();
        (connection, store)
    }

    fn put(
        connection: &Connection,
        store: &object_store_model::Model,
        key: f64,
        value: u8,
        index_keys: &[IndexKeys],
    ) -> Result<PutItemResult, Error> {
        put_item_atomically(
            connection,
            store.clone(),
            number(key),
            vec![value],
            true,
            None,
            index_keys,
        )
    }

    fn records(connection: &Connection, store: &object_store_model::Model) -> Vec<Vec<u8>> {
        SqliteEngine::get_all_items(
            connection,
            store.clone(),
            IndexedDBKeyRange::default(),
            None,
        )
        .unwrap()
    }

    fn rows(connection: &Connection, table: &str) -> i64 {
        connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn is_constraint_violation(error: &Error) -> bool {
        // The text that the script maps to a ConstraintError is the Debug text of the SQLite error.
        format!("{error:?}").contains("ConstraintViolation")
    }

    fn all(
        connection: &Connection,
        store: &object_store_model::Model,
        index: &str,
    ) -> Vec<(IndexedDBKeyType, IndexedDBKeyType)> {
        get_records(
            connection,
            store.id,
            index,
            IndexedDBKeyRange::default(),
            None,
            false,
        )
        .unwrap()
        .into_iter()
        .map(|record| (record.key, record.primary_key))
        .collect()
    }

    #[test]
    fn a_put_writes_the_rows_of_every_index() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &[
                IndexKeys {
                    index_name: "by_email".to_owned(),
                    keys: vec![text("a@x")],
                },
                IndexKeys {
                    index_name: "by_name".to_owned(),
                    keys: vec![text("Ann")],
                },
            ],
        )
        .unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 1);
        assert_eq!(rows(&connection, "index_data"), 1);
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![(text("Ann"), number(1.0))]
        );
    }

    #[test]
    fn a_second_record_with_the_same_unique_key_is_a_constraint_violation_and_changes_nothing() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &keys("by_email", vec![text("a@x")]),
        )
        .unwrap();

        let error = put(
            &connection,
            &store,
            2.0,
            20,
            &keys("by_email", vec![text("a@x")]),
        )
        .expect_err("the key is taken");
        assert!(is_constraint_violation(&error), "{error:?}");

        // The refused put left no record behind (the object_data write was rolled back with it).
        assert_eq!(records(&connection, &store), vec![vec![10]]);
        assert_eq!(rows(&connection, "unique_index_data"), 1);
    }

    #[test]
    fn a_non_unique_index_allows_a_key_to_be_shared_and_orders_by_primary_key() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            2.0,
            20,
            &keys("by_name", vec![text("Ann")]),
        )
        .unwrap();
        put(
            &connection,
            &store,
            1.0,
            10,
            &keys("by_name", vec![text("Ann")]),
        )
        .unwrap();
        put(
            &connection,
            &store,
            3.0,
            30,
            &keys("by_name", vec![text("Bob")]),
        )
        .unwrap();
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![
                (text("Ann"), number(1.0)),
                (text("Ann"), number(2.0)),
                (text("Bob"), number(3.0)),
            ]
        );
    }

    #[test]
    fn putting_a_record_again_replaces_its_rows_in_both_tables() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &[
                IndexKeys {
                    index_name: "by_email".to_owned(),
                    keys: vec![text("a@x")],
                },
                IndexKeys {
                    index_name: "by_name".to_owned(),
                    keys: vec![text("Ann")],
                },
            ],
        )
        .unwrap();
        // The same record, the same keys: an update.
        put(
            &connection,
            &store,
            1.0,
            11,
            &[
                IndexKeys {
                    index_name: "by_email".to_owned(),
                    keys: vec![text("a@x")],
                },
                IndexKeys {
                    index_name: "by_name".to_owned(),
                    keys: vec![text("Ann")],
                },
            ],
        )
        .unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 1);
        assert_eq!(rows(&connection, "index_data"), 1);

        // The record changes its keys: the old ones are free for another record.
        put(
            &connection,
            &store,
            1.0,
            12,
            &[
                IndexKeys {
                    index_name: "by_email".to_owned(),
                    keys: vec![text("b@x")],
                },
                IndexKeys {
                    index_name: "by_name".to_owned(),
                    keys: vec![text("Bea")],
                },
            ],
        )
        .unwrap();
        put(
            &connection,
            &store,
            2.0,
            20,
            &keys("by_email", vec![text("a@x")]),
        )
        .unwrap();
        put(
            &connection,
            &store,
            3.0,
            30,
            &keys("by_name", vec![text("Ann")]),
        )
        .unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 2);
        assert_eq!(rows(&connection, "index_data"), 2);
    }

    #[test]
    fn multientry_members_are_distinct_rows_and_a_repeated_member_is_written_once() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &keys("by_name", vec![text("red"), text("green"), text("red")]),
        )
        .unwrap();
        assert_eq!(rows(&connection, "index_data"), 2);
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![(text("green"), number(1.0)), (text("red"), number(1.0))]
        );
    }

    #[test]
    fn a_record_with_no_key_in_an_index_writes_no_row() {
        let (connection, store) = database();
        put(&connection, &store, 1.0, 10, &keys("by_email", vec![])).unwrap();
        put(&connection, &store, 2.0, 20, &keys("by_email", vec![])).unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 0);
        assert_eq!(records(&connection, &store).len(), 2);
    }

    #[test]
    fn the_rows_go_when_the_record_is_deleted_or_the_store_is_cleared() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &[
                IndexKeys {
                    index_name: "by_email".to_owned(),
                    keys: vec![text("a@x")],
                },
                IndexKeys {
                    index_name: "by_name".to_owned(),
                    keys: vec![text("Ann")],
                },
            ],
        )
        .unwrap();
        put(
            &connection,
            &store,
            2.0,
            20,
            &[
                IndexKeys {
                    index_name: "by_email".to_owned(),
                    keys: vec![text("b@x")],
                },
                IndexKeys {
                    index_name: "by_name".to_owned(),
                    keys: vec![text("Bob")],
                },
            ],
        )
        .unwrap();

        SqliteEngine::delete_item(
            &connection,
            store.clone(),
            IndexedDBKeyRange::only(number(1.0)),
        )
        .unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 1);
        assert_eq!(rows(&connection, "index_data"), 1);
        put(
            &connection,
            &store,
            3.0,
            30,
            &keys("by_email", vec![text("a@x")]),
        )
        .unwrap();

        SqliteEngine::clear(&connection, store.clone()).unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 0);
        assert_eq!(rows(&connection, "index_data"), 0);
    }

    #[test]
    fn a_range_delete_removes_the_rows_of_every_record_in_the_range_and_only_those() {
        let (connection, store) = database();
        for n in 1..=5 {
            put(
                &connection,
                &store,
                f64::from(n),
                n as u8,
                &[
                    IndexKeys {
                        index_name: "by_email".to_owned(),
                        keys: vec![text(&format!("e{n}"))],
                    },
                    IndexKeys {
                        index_name: "by_name".to_owned(),
                        keys: vec![text(&format!("n{n}"))],
                    },
                ],
            )
            .unwrap();
        }
        SqliteEngine::delete_item(
            &connection,
            store.clone(),
            IndexedDBKeyRange::new(Some(number(2.0)), Some(number(4.0)), false, false),
        )
        .unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 2);
        assert_eq!(rows(&connection, "index_data"), 2);
        // e3 is free, e5 is not.
        put(
            &connection,
            &store,
            6.0,
            60,
            &keys("by_email", vec![text("e3")]),
        )
        .unwrap();
        assert!(
            put(
                &connection,
                &store,
                7.0,
                70,
                &keys("by_email", vec![text("e5")])
            )
            .is_err()
        );
    }

    #[test]
    fn deleting_the_index_drops_its_rows_and_a_put_for_a_deleted_index_checks_nothing() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &keys("by_email", vec![text("a@x")]),
        )
        .unwrap();
        put(
            &connection,
            &store,
            2.0,
            20,
            &keys("by_name", vec![text("Ann")]),
        )
        .unwrap();
        SqliteEngine::delete_index(&connection, "people", "by_email".to_owned()).unwrap();
        SqliteEngine::delete_index(&connection, "people", "by_name".to_owned()).unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 0);
        assert_eq!(rows(&connection, "index_data"), 0);
        // A put that still names the index (a request already in flight) is not an error and writes no row.
        put(
            &connection,
            &store,
            3.0,
            30,
            &keys("by_email", vec![text("a@x")]),
        )
        .unwrap();
        put(
            &connection,
            &store,
            4.0,
            40,
            &keys("by_email", vec![text("a@x")]),
        )
        .unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 0);
    }

    #[test]
    fn a_range_query_honours_bounds_openness_count_and_value_choice() {
        let (connection, store) = database();
        for n in 1..=5 {
            put(
                &connection,
                &store,
                f64::from(n),
                n as u8,
                &keys("by_name", vec![text(&format!("k{n}"))]),
            )
            .unwrap();
        }
        let range = || IndexedDBKeyRange::new(Some(text("k2")), Some(text("k4")), false, false);
        assert_eq!(
            get_records(&connection, store.id, "by_name", range(), None, false)
                .unwrap()
                .into_iter()
                .map(|r| r.primary_key)
                .collect::<Vec<_>>(),
            vec![number(2.0), number(3.0), number(4.0)]
        );
        // Open bounds exclude the ends.
        let open = IndexedDBKeyRange::new(Some(text("k2")), Some(text("k4")), true, true);
        assert_eq!(
            get_records(&connection, store.id, "by_name", open, None, false)
                .unwrap()
                .len(),
            1
        );
        // A count is a limit.
        assert_eq!(
            get_records(&connection, store.id, "by_name", range(), Some(2), true)
                .unwrap()
                .len(),
            2
        );
        // Values are returned only when asked for.
        let with_values =
            get_records(&connection, store.id, "by_name", range(), None, true).unwrap();
        assert_eq!(with_values[0].value, vec![2]);
        let without = get_records(&connection, store.id, "by_name", range(), None, false).unwrap();
        assert!(without.iter().all(|record| record.value.is_empty()));
        // A singleton range is exactly one key.
        let one = get_records(
            &connection,
            store.id,
            "by_name",
            IndexedDBKeyRange::only(text("k3")),
            None,
            false,
        )
        .unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].primary_key, number(3.0));
    }

    #[test]
    fn a_count_query_counts_only_the_range() {
        let (connection, store) = database();
        for n in 1..=5 {
            put(
                &connection,
                &store,
                f64::from(n),
                n as u8,
                &keys("by_name", vec![text(&format!("k{n}"))]),
            )
            .unwrap();
        }
        assert_eq!(
            count_records(
                &connection,
                store.id,
                "by_name",
                IndexedDBKeyRange::default()
            )
            .unwrap(),
            5
        );
        let range = IndexedDBKeyRange::new(Some(text("k2")), Some(text("k4")), true, false);
        assert_eq!(
            count_records(&connection, store.id, "by_name", range).unwrap(),
            2
        );
        // A missing index counts nothing.
        assert_eq!(
            count_records(&connection, store.id, "gone", IndexedDBKeyRange::default()).unwrap(),
            0
        );
    }

    #[test]
    fn a_multientry_query_has_one_record_per_member() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &keys("by_name", vec![text("a"), text("b")]),
        )
        .unwrap();
        put(
            &connection,
            &store,
            2.0,
            20,
            &keys("by_name", vec![text("b")]),
        )
        .unwrap();
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![
                (text("a"), number(1.0)),
                (text("b"), number(1.0)),
                (text("b"), number(2.0)),
            ]
        );
    }

    fn backfill_entry(key: f64, value: &[u8], keys: Vec<IndexedDBKeyType>) -> IndexBackfillEntry {
        IndexBackfillEntry {
            primary_key: number(key),
            keys,
            value_hash: record_hash(value),
        }
    }

    #[test]
    fn a_backfill_fills_the_rows_of_an_index_created_after_the_records() {
        let (connection, store) = database();
        // Records written before the index existed: no rows for it.
        put(&connection, &store, 1.0, 10, &[]).unwrap();
        put(&connection, &store, 2.0, 20, &[]).unwrap();
        put(&connection, &store, 3.0, 30, &[]).unwrap();
        backfill(
            &connection,
            store.id,
            "by_name",
            &[
                backfill_entry(1.0, &[10], vec![text("Ann")]),
                backfill_entry(2.0, &[20], vec![text("Ann"), text("Bob")]),
                backfill_entry(3.0, &[30], vec![text("Cid")]),
            ],
            false,
        )
        .unwrap();
        assert_eq!(rows(&connection, "index_data"), 4);
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![
                (text("Ann"), number(1.0)),
                (text("Ann"), number(2.0)),
                (text("Bob"), number(2.0)),
                (text("Cid"), number(3.0)),
            ]
        );
    }

    #[test]
    fn a_backfill_skips_a_record_that_is_gone_or_was_written_again() {
        let (connection, store) = database();
        put(&connection, &store, 1.0, 10, &[]).unwrap();
        put(&connection, &store, 2.0, 20, &[]).unwrap();
        // The scan saw (1, 10) and (2, 20); record 1 is deleted and record 2 is put again before it runs.
        SqliteEngine::delete_item(
            &connection,
            store.clone(),
            IndexedDBKeyRange::only(number(1.0)),
        )
        .unwrap();
        put(&connection, &store, 2.0, 21, &[]).unwrap();
        backfill(
            &connection,
            store.id,
            "by_name",
            &[
                backfill_entry(1.0, &[10], vec![text("Ann")]),
                backfill_entry(2.0, &[20], vec![text("Bob")]),
            ],
            false,
        )
        .unwrap();
        assert_eq!(rows(&connection, "index_data"), 0);
    }

    #[test]
    fn a_backfill_that_repeats_a_unique_key_fails_and_writes_nothing() {
        let (connection, store) = database();
        put(&connection, &store, 1.0, 10, &[]).unwrap();
        put(&connection, &store, 2.0, 20, &[]).unwrap();
        let error = backfill(
            &connection,
            store.id,
            "by_email",
            &[
                backfill_entry(1.0, &[10], vec![text("a@x")]),
                backfill_entry(2.0, &[20], vec![text("a@x")]),
            ],
            false,
        )
        .expect_err("the key is taken");
        assert!(is_constraint_violation(&error), "{error:?}");
        // The savepoint undid the first row too.
        assert_eq!(rows(&connection, "unique_index_data"), 0);
    }

    #[test]
    fn a_backfill_of_a_missing_index_does_nothing() {
        let (connection, store) = database();
        put(&connection, &store, 1.0, 10, &[]).unwrap();
        backfill(
            &connection,
            store.id,
            "gone",
            &[backfill_entry(1.0, &[10], vec![text("Ann")])],
            false,
        )
        .unwrap();
        assert_eq!(rows(&connection, "index_data"), 0);
    }

    #[test]
    fn the_query_of_an_index_with_no_rows_is_empty() {
        let (connection, store) = database();
        put(&connection, &store, 1.0, 10, &[]).unwrap();
        assert!(all(&connection, &store, "by_name").is_empty());
        assert_eq!(
            count_records(
                &connection,
                store.id,
                "by_name",
                IndexedDBKeyRange::default()
            )
            .unwrap(),
            0
        );
    }

    // Mercury: restored from net-1 (it was lost when `unique_index_rows.rs` became
    // `index_rows.rs`): the members of a multiEntry key of a unique index are unique across
    // records, and a member repeated in one record does not collide with itself (STO-1b review).
    #[test]
    fn multientry_members_are_unique_across_records_and_a_repeated_member_does_not_collide_with_itself()
    {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &keys("by_email", vec![text("red"), text("green"), text("red")]),
        )
        .unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 2);

        // Another record that shares one member is refused as a whole.
        let error = put(
            &connection,
            &store,
            2.0,
            20,
            &keys("by_email", vec![text("blue"), text("green")]),
        )
        .expect_err("`green` is taken");
        assert!(is_constraint_violation(&error), "{error:?}");
        assert_eq!(rows(&connection, "unique_index_data"), 2, "not even `blue` was kept");
        assert_eq!(records(&connection, &store), vec![vec![10]]);

        // A record with new members is fine.
        put(
            &connection,
            &store,
            3.0,
            30,
            &keys("by_email", vec![text("blue"), text("yellow")]),
        )
        .unwrap();
        assert_eq!(rows(&connection, "unique_index_data"), 4);
    }

    // Mercury: the migration of an existing database only fills an index that has no rows; a
    // put's rows (maybe complete already) are never rewritten by it (STO-1b review H1).
    #[test]
    fn a_backfill_that_may_only_fill_an_empty_index_leaves_existing_rows_alone() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &keys("by_name", vec![text("Ann")]),
        )
        .unwrap();
        backfill(
            &connection,
            store.id,
            "by_name",
            &[backfill_entry(1.0, &[10], vec![text("Other")])],
            true,
        )
        .unwrap();
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![(text("Ann"), number(1.0))]
        );

        // Once the index has no rows again, the migration fills it.
        connection.execute("DELETE FROM index_data", []).unwrap();
        backfill(
            &connection,
            store.id,
            "by_name",
            &[backfill_entry(1.0, &[10], vec![text("Other")])],
            true,
        )
        .unwrap();
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![(text("Other"), number(1.0))]
        );
    }

    // Mercury: the migration of an existing database (STO-1b review H1): an index whose table
    // is empty is filled from a scan, and a later run that finds rows leaves them alone.
    #[test]
    fn an_existing_index_with_no_rows_is_migrated_and_one_with_rows_is_not() {
        let (connection, store) = database();
        put(&connection, &store, 1.0, 10, &[]).unwrap();
        put(&connection, &store, 2.0, 20, &[]).unwrap();
        // The index existed before the rows were kept: its table is empty.
        assert_eq!(
            count_records(
                &connection,
                store.id,
                "by_name",
                IndexedDBKeyRange::default()
            )
            .unwrap(),
            0
        );
        backfill(
            &connection,
            store.id,
            "by_name",
            &[
                backfill_entry(1.0, &[10], vec![text("Ann")]),
                backfill_entry(2.0, &[20], vec![text("Bob")]),
            ],
            true,
        )
        .unwrap();
        assert_eq!(
            count_records(
                &connection,
                store.id,
                "by_name",
                IndexedDBKeyRange::default()
            )
            .unwrap(),
            2
        );

        // A second run finds rows: they are not rewritten.
        backfill(
            &connection,
            store.id,
            "by_name",
            &[backfill_entry(1.0, &[10], vec![text("Stale")])],
            true,
        )
        .unwrap();
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![(text("Ann"), number(1.0)), (text("Bob"), number(2.0))]
        );
    }

    // Mercury: a backfill deletes a record's old rows by (index_id, object_store_id,
    // object_data_key), which the record lookup index covers; without object_store_id the
    // delete is a table scan per record, quadratic in a backfill (STO-1b review M2).
    #[test]
    fn the_backfill_delete_uses_the_record_lookup_index() {
        let (connection, _store) = database();
        let plan = |sql: &str| -> Vec<String> {
            connection
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(params![0i64, 0i32, &[] as &[u8]], |row| {
                    row.get::<_, String>(3)
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        for (sql, lookup) in [
            (DELETE_ROWS_OF_RECORD_INDEX_DATA, "index_data_by_record"),
            (
                DELETE_ROWS_OF_RECORD_UNIQUE_INDEX_DATA,
                "unique_index_data_by_record",
            ),
        ] {
            let steps = plan(sql);
            assert!(
                steps.iter().any(|step| step.contains(lookup)),
                "{sql}: {steps:?}"
            );
        }
    }

    // Mercury: a backfill of many records writes one row per key, and the delete of each
    // record's old rows stays a lookup (STO-1b review M2).
    #[test]
    fn a_backfill_of_many_records_writes_one_row_per_key() {
        let (connection, store) = database();
        const RECORDS: u32 = 500;
        for n in 1..=RECORDS {
            put(&connection, &store, f64::from(n), n as u8, &[]).unwrap();
        }
        let entries: Vec<IndexBackfillEntry> = (1..=RECORDS)
            .map(|n| {
                backfill_entry(
                    f64::from(n),
                    &[n as u8],
                    vec![text(&format!("k{n}")), text(&format!("shared{}", n % 10))],
                )
            })
            .collect();
        backfill(&connection, store.id, "by_name", &entries, false).unwrap();
        assert_eq!(rows(&connection, "index_data"), i64::from(RECORDS) * 2);
    }

    // Mercury: the range applied in SQL (encoded keys, UTF-16 code unit order) and the range
    // checked in script (the same order now) agree on "😀" against "\u{E000}"; count and getAll
    // see the same records (STO-1b review M3).
    #[test]
    fn an_astral_key_and_a_bmp_key_are_ordered_the_same_way_by_a_range_count_and_getall() {
        let (connection, store) = database();
        put(
            &connection,
            &store,
            1.0,
            10,
            &keys("by_name", vec![text("😀")]),
        )
        .unwrap();
        put(
            &connection,
            &store,
            2.0,
            20,
            &keys("by_name", vec![text("\u{E000}")]),
        )
        .unwrap();

        // UTF-16 order: the surrogate pair of U+1F600 (D83D DE00) is less than U+E000.
        assert_eq!(
            all(&connection, &store, "by_name"),
            vec![(text("😀"), number(1.0)), (text("\u{E000}"), number(2.0))]
        );

        let up_to_emoji = IndexedDBKeyRange::new(None, Some(text("😀")), false, false);
        let records = get_records(
            &connection,
            store.id,
            "by_name",
            up_to_emoji.clone(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].primary_key, number(1.0));
        assert_eq!(
            count_records(&connection, store.id, "by_name", up_to_emoji).unwrap(),
            records.len() as u64,
            "count and getAll agree"
        );
    }
}
