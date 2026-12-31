// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! SQLite 3.51.0 and 3.51.1 can deadlock when connections to one WAL database close at the same
//! moment, see `third_party/sea-query-rusqlite/MERCURY.md`.
mod common;

use std::sync::{Arc, Barrier, mpsc};
use std::time::Duration;

use common::TempDir;
use rusqlite::Connection;

const THREADS: usize = 4;
const ROUNDS: usize = 2_000;

#[test]
fn connections_to_one_database_can_close_at_the_same_moment() {
    let dir = TempDir::new("close-together");
    let db = dir.db();
    Connection::open(&db)
        .unwrap()
        .execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t (n INTEGER);")
        .unwrap();

    let barrier = Arc::new(Barrier::new(THREADS));
    let (done, finished) = mpsc::channel();
    for _ in 0..THREADS {
        let (db, barrier, done) = (db.clone(), barrier.clone(), done.clone());
        std::thread::spawn(move || {
            for _ in 0..ROUNDS {
                let connection = Connection::open(&db).unwrap();
                connection
                    .query_row("SELECT count(*) FROM t", [], |row| row.get::<_, i64>(0))
                    .unwrap();
                barrier.wait();
                drop(connection);
            }
            done.send(()).unwrap();
        });
    }
    drop(done);
    for _ in 0..THREADS {
        finished
            .recv_timeout(Duration::from_secs(120))
            .expect("the connections close instead of waiting for each other");
    }
}
