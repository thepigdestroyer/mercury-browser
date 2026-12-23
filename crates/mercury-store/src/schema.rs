// SPDX-License-Identifier: MPL-2.0
//! Connection setup and the `PRAGMA user_version` migration ladder.
//!
//! Adapted in part from Zephium, <https://github.com/zephium-browser/Zephium>, commit
//! `9026a1fffad74d6e201ef97fe8c02c1b01403cd2`, `crates/zephium-store/src/migrations.rs:1944-1966`
//! (the FTS5 mirror and its insert/delete/update triggers), MPL-2.0.

use rusqlite::Connection;

use crate::error::{Result, StoreError};

/// Migration `n` (1-based) brings the schema from version `n - 1` to `n`.
const MIGRATIONS: &[&str] = &[
    // Version 1: the schema of research report R2 §7.3.
    "CREATE TABLE places (
        id            INTEGER PRIMARY KEY,
        url           TEXT NOT NULL UNIQUE,
        title         TEXT,
        visit_count   INTEGER NOT NULL DEFAULT 0,
        typed_count   INTEGER NOT NULL DEFAULT 0,
        last_visit_at INTEGER,
        frecency      INTEGER NOT NULL DEFAULT -1,
        hidden        INTEGER NOT NULL DEFAULT 0,
        url_key       TEXT NOT NULL,             -- see search::url_key
        frecency_at   INTEGER NOT NULL DEFAULT 0, -- when `frecency` was computed
        title_at      INTEGER                    -- when the visit that gave `title` happened
    ) STRICT;
    CREATE INDEX places_by_url_key  ON places(url_key);
    CREATE INDEX places_by_frecency ON places(frecency);
    CREATE INDEX places_frecency_by_id ON places(id, frecency);
    CREATE INDEX places_by_frecency_at ON places(frecency_at, frecency);

    CREATE TABLE visits (
        id         INTEGER PRIMARY KEY,
        place_id   INTEGER NOT NULL REFERENCES places(id) ON DELETE CASCADE,
        visited_at INTEGER NOT NULL,
        transition INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX visits_by_place ON visits(place_id, visited_at);
    CREATE INDEX visits_by_date  ON visits(visited_at);

    CREATE TABLE bookmarks (
        id          INTEGER PRIMARY KEY,
        guid        TEXT NOT NULL UNIQUE,
        kind        INTEGER NOT NULL,
        parent_id   INTEGER REFERENCES bookmarks(id) ON DELETE CASCADE,
        position    INTEGER NOT NULL,
        title       TEXT,
        place_id    INTEGER REFERENCES places(id),
        added_at    INTEGER NOT NULL,
        modified_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX bookmarks_by_parent ON bookmarks(parent_id, position);
    CREATE INDEX bookmarks_by_place  ON bookmarks(place_id);

    CREATE TABLE downloads (
        id             INTEGER PRIMARY KEY,
        guid           TEXT NOT NULL UNIQUE,
        url            TEXT NOT NULL,
        final_url      TEXT,
        referrer       TEXT,
        target_path    TEXT NOT NULL,
        temp_path      TEXT,
        mime_type      TEXT,
        total_bytes    INTEGER,
        received_bytes INTEGER NOT NULL DEFAULT 0,
        state          INTEGER NOT NULL,
        error          TEXT,
        etag           TEXT,
        last_modified  TEXT,
        started_at     INTEGER NOT NULL,
        ended_at       INTEGER
    ) STRICT;

    -- The page mirror indexes `url_key` (no scheme, user info or leading www.; Unicode host)
    -- rather than `url`, so that the first keystrokes of a URL are not words of every page.
    CREATE VIRTUAL TABLE places_fts USING fts5(
        url_key, title, content='places', content_rowid='id', prefix='1 2 3'
    );
    CREATE TRIGGER places_fts_ai AFTER INSERT ON places BEGIN
        INSERT INTO places_fts(rowid, url_key, title) VALUES (new.id, new.url_key, new.title);
    END;
    CREATE TRIGGER places_fts_ad AFTER DELETE ON places BEGIN
        INSERT INTO places_fts(places_fts, rowid, url_key, title)
        VALUES ('delete', old.id, old.url_key, old.title);
    END;
    CREATE TRIGGER places_fts_au AFTER UPDATE OF url_key, title ON places BEGIN
        INSERT INTO places_fts(places_fts, rowid, url_key, title)
        VALUES ('delete', old.id, old.url_key, old.title);
        INSERT INTO places_fts(rowid, url_key, title) VALUES (new.id, new.url_key, new.title);
    END;

    CREATE VIRTUAL TABLE bookmarks_fts USING fts5(
        title, content='bookmarks', content_rowid='id', prefix='1 2 3'
    );
    CREATE TRIGGER bookmarks_fts_ai AFTER INSERT ON bookmarks BEGIN
        INSERT INTO bookmarks_fts(rowid, title) VALUES (new.id, new.title);
    END;
    CREATE TRIGGER bookmarks_fts_ad AFTER DELETE ON bookmarks BEGIN
        INSERT INTO bookmarks_fts(bookmarks_fts, rowid, title) VALUES ('delete', old.id, old.title);
    END;
    CREATE TRIGGER bookmarks_fts_au AFTER UPDATE OF title ON bookmarks BEGIN
        INSERT INTO bookmarks_fts(bookmarks_fts, rowid, title) VALUES ('delete', old.id, old.title);
        INSERT INTO bookmarks_fts(rowid, title) VALUES (new.id, new.title);
    END;

    -- The roots, after the triggers so that the full-text mirror includes them.
    INSERT INTO bookmarks (guid, kind, parent_id, position, title, place_id, added_at, modified_at)
    VALUES ('toolbar_____', 2, NULL, 0, 'Bookmarks Bar', NULL, 0, 0),
           ('menu________', 2, NULL, 1, 'Other Bookmarks', NULL, 0, 0);",
    // Version 2: per-site settings, protocol handlers and their metadata (spec §6.1).
    "CREATE TABLE site_settings (
        pattern       TEXT NOT NULL,
        axis          TEXT NOT NULL,
        qualifier     TEXT NOT NULL DEFAULT '',
        value         TEXT NOT NULL,
        set_at        INTEGER NOT NULL,
        expires_at    INTEGER,
        last_used_at  INTEGER,
        revoke_exempt INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (pattern, axis, qualifier)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX site_settings_by_expiry ON site_settings(expires_at) WHERE expires_at IS NOT NULL;

    CREATE TABLE protocol_handlers (
        scheme       TEXT NOT NULL,
        origin       TEXT NOT NULL,
        url_template TEXT NOT NULL,
        title        TEXT NOT NULL DEFAULT '',
        added_at     INTEGER NOT NULL,
        last_used_at INTEGER,
        is_default   INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (scheme, origin)
    ) STRICT, WITHOUT ROWID;

    CREATE TABLE site_settings_meta (
        key   TEXT NOT NULL PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT, WITHOUT ROWID;",
    // Version 3: recent searches, keyed by the normalised term (spec D15).
    "CREATE TABLE searches (
        id       INTEGER PRIMARY KEY,
        term_key TEXT NOT NULL UNIQUE,
        term     TEXT NOT NULL,
        engine_id TEXT,
        count    INTEGER NOT NULL DEFAULT 1,
        first_at INTEGER NOT NULL,
        last_at  INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX searches_by_last ON searches(last_at);",
    // Version 4: the protection tables (spec §6).
    crate::protection::MIGRATION_PROTECTION,
    // Version 5 (reading, W2-8): the reading list, one row per URL, with the reader
    // page saved beside it so an article can be read offline.
    "CREATE TABLE reading_list (
        id          INTEGER PRIMARY KEY,
        url         TEXT NOT NULL,
        title       TEXT,
        excerpt     TEXT,
        content     TEXT,
        added_at    INTEGER NOT NULL,
        read_at     INTEGER,
        archived_at INTEGER
    ) STRICT;
    CREATE UNIQUE INDEX reading_list_by_url ON reading_list(url);
    CREATE INDEX reading_list_by_added ON reading_list(added_at);",
];

/// The newest schema version this build understands.
pub(crate) const CURRENT_VERSION: u32 = MIGRATIONS.len() as u32;

/// Reads `PRAGMA user_version`.
pub(crate) fn user_version(conn: &Connection) -> Result<u32> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

// The four features after v1 each shipped in development builds as "version 2".
// Some intermediate builds combined subsets of them. Identify whole migrations
// by their objects; never overwrite a table, guess at a partial group, or repeat
// the v1 root inserts. From v5 onward the number identifies a single layout.
const OBJECTS: [&[&str]; MIGRATIONS.len()] = [
    &[
        "places",
        "visits",
        "bookmarks",
        "downloads",
        "places_fts",
        "bookmarks_fts",
    ],
    &[
        "site_settings",
        "protocol_handlers",
        "site_settings_meta",
        "site_settings_by_expiry",
    ],
    &["searches", "searches_by_last"],
    &[
        "protection_exceptions",
        "protection_tally",
        "protection_bounce",
    ],
    &[
        "reading_list",
        "reading_list_by_url",
        "reading_list_by_added",
    ],
];

fn migration_plan(conn: &Connection, found: u32) -> Result<[bool; MIGRATIONS.len()]> {
    let mut needed = [false; MIGRATIONS.len()];
    if found == 0 {
        return Ok([true; MIGRATIONS.len()]);
    }
    let mut exists =
        conn.prepare("SELECT 1 FROM sqlite_schema WHERE name = ?1 AND type IN ('table', 'index')")?;
    for (index, objects) in OBJECTS.iter().enumerate() {
        let mut present = 0;
        let mut missing = None;
        for &name in *objects {
            if exists.exists([name])? {
                present += 1;
            } else {
                missing.get_or_insert(name);
            }
        }
        if let Some(missing) = missing {
            let development_group = (2..=4).contains(&found) && (1..=4).contains(&index);
            if present != 0 || (index < found as usize && !development_group) {
                return Err(StoreError::IncompleteProfile {
                    version: found,
                    missing,
                });
            }
            needed[index] = true;
        }
    }
    Ok(needed)
}

/// Configures the connection and migrates the schema to the newest version.
///
/// The version is checked before anything is written, so a file from a newer build is left
/// exactly as it was (not even switched to WAL).
pub(crate) fn prepare(conn: &mut Connection) -> Result<()> {
    let found = user_version(conn)?;
    if found > CURRENT_VERSION {
        return Err(StoreError::UnsupportedSchemaVersion {
            found,
            supported: CURRENT_VERSION,
        });
    }
    let needed = migration_plan(conn, found)?;
    let journal_mode: String =
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if !journal_mode.eq_ignore_ascii_case("wal") && !journal_mode.eq_ignore_ascii_case("memory") {
        log::warn!("profile database is in {journal_mode} journal mode, not WAL");
    }
    conn.pragma_update(None, "foreign_keys", true)?;
    // With WAL, NORMAL syncs at checkpoints rather than at every commit: the file stays
    // consistent after a power loss, which can only lose the last few commits.
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    // Deleted rows are overwritten with zeros rather than left in free pages, so cleared
    // history cannot be read back from the file.
    conn.pragma_update(None, "secure_delete", true)?;

    if found < CURRENT_VERSION {
        // Publish the new version only after every missing group is in place.
        // An error leaves the old layout intact, including development records.
        let tx = conn.transaction()?;
        for (migration, apply) in MIGRATIONS.iter().zip(needed) {
            if apply {
                tx.execute_batch(migration)?;
            }
        }
        tx.pragma_update(None, "user_version", CURRENT_VERSION)?;
        tx.commit()?;
        log::info!("profile database migrated from version {found} to {CURRENT_VERSION}");
    }
    Ok(())
}
