// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The reading list: articles saved to read now or later, with the reader page
//! saved beside them so they can be read offline.

use rusqlite::OptionalExtension;
use rusqlite::params;

use crate::Store;
use crate::error::Result;
use crate::limits::{MAX_TITLE_CHARS, check_url, cut};

/// Identifies one saved article.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReadingListEntryId(pub i64);

/// What the caller knows when an article is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewReadingListEntry {
    /// The page's URL. Saving the same URL again replaces the copy.
    pub url: String,
    /// The article's title; `None` keeps the stored one.
    pub title: Option<String>,
    /// A short summary; `None` keeps the stored one.
    pub excerpt: Option<String>,
    /// The reader page's HTML, for offline reading; `None` keeps the stored one.
    pub content: Option<String>,
}

/// A saved article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadingListEntry {
    /// Its id.
    pub id: ReadingListEntryId,
    /// The page's URL.
    pub url: String,
    /// The article's title.
    pub title: Option<String>,
    /// A short summary.
    pub excerpt: Option<String>,
    /// The reader page's HTML.
    pub content: Option<String>,
    /// When it was first saved.
    pub added_at: i64,
    /// When it was read, `None` if unread.
    pub read_at: Option<i64>,
    /// When it was archived, `None` if not.
    pub archived_at: Option<i64>,
}

/// Which entries to list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadingListFilter {
    /// Everything not archived.
    All,
    /// Not read and not archived.
    Unread,
    /// Archived entries.
    Archived,
}

const BY_ID_SQL: &str = "SELECT id, url, title, excerpt, content, added_at, read_at, archived_at
     FROM reading_list WHERE id = ?1";

const INSERT_SQL: &str = "INSERT INTO reading_list (url, title, excerpt, content, added_at)
     VALUES (?1, ?2, ?3, ?4, ?5)
     ON CONFLICT(url) DO UPDATE SET
         title = coalesce(excluded.title, reading_list.title),
         excerpt = coalesce(excluded.excerpt, reading_list.excerpt),
         content = coalesce(excluded.content, reading_list.content),
         read_at = NULL,
         archived_at = NULL
     RETURNING id";

const LIST_ALL_SQL: &str = "SELECT id, url, title, excerpt, content, added_at, read_at, archived_at
     FROM reading_list WHERE archived_at IS NULL ORDER BY added_at DESC, id DESC";

const LIST_UNREAD_SQL: &str =
    "SELECT id, url, title, excerpt, content, added_at, read_at, archived_at
     FROM reading_list WHERE read_at IS NULL AND archived_at IS NULL
     ORDER BY added_at DESC, id DESC";

const LIST_ARCHIVED_SQL: &str =
    "SELECT id, url, title, excerpt, content, added_at, read_at, archived_at
     FROM reading_list WHERE archived_at IS NOT NULL ORDER BY added_at DESC, id DESC";

fn entry_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReadingListEntry> {
    Ok(ReadingListEntry {
        id: ReadingListEntryId(row.get(0)?),
        url: row.get(1)?,
        title: row.get(2)?,
        excerpt: row.get(3)?,
        content: row.get(4)?,
        added_at: row.get(5)?,
        read_at: row.get(6)?,
        archived_at: row.get(7)?,
    })
}

impl Store {
    /// Saves an article, or replaces the saved copy of the same URL.
    ///
    /// A replaced entry keeps its `added_at` and becomes unread and unarchived. The
    /// title is cut to [`MAX_TITLE_CHARS`] characters; a URL longer than
    /// [`MAX_URL_BYTES`](crate::MAX_URL_BYTES) is refused with
    /// [`StoreError::InvalidArgument`](crate::StoreError::InvalidArgument).
    pub fn add_reading_list_entry(
        &mut self,
        entry: &NewReadingListEntry,
        now_ms: i64,
    ) -> Result<ReadingListEntryId> {
        check_url(&entry.url)?;
        let title = entry
            .title
            .as_deref()
            .map(|title| cut(title, MAX_TITLE_CHARS));
        let id = self.conn.prepare_cached(INSERT_SQL)?.query_row(
            params![entry.url, title, entry.excerpt, entry.content, now_ms],
            |row| row.get(0),
        )?;
        Ok(ReadingListEntryId(id))
    }

    /// One saved article, or `None` if there is no such entry.
    pub fn reading_list_entry(&self, id: ReadingListEntryId) -> Result<Option<ReadingListEntry>> {
        Ok(self
            .conn
            .prepare_cached(BY_ID_SQL)?
            .query_row([id.0], entry_from_row)
            .optional()?)
    }

    /// The entries in `filter`, newest first.
    pub fn reading_list(&self, filter: ReadingListFilter) -> Result<Vec<ReadingListEntry>> {
        let mut stmt = match filter {
            ReadingListFilter::All => self.conn.prepare_cached(LIST_ALL_SQL)?,
            ReadingListFilter::Unread => self.conn.prepare_cached(LIST_UNREAD_SQL)?,
            ReadingListFilter::Archived => self.conn.prepare_cached(LIST_ARCHIVED_SQL)?,
        };
        let rows = stmt
            .query_map([], entry_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Marks an entry read (at `now_ms`) or unread. Returns `false` if it does not exist.
    pub fn set_reading_list_read(
        &mut self,
        id: ReadingListEntryId,
        read: bool,
        now_ms: i64,
    ) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE reading_list SET read_at = CASE WHEN ?2 THEN ?3 ELSE NULL END
                 WHERE id = ?1",
            )?
            .execute(params![id.0, read, now_ms])?;
        Ok(changed > 0)
    }

    /// Archives an entry (at `now_ms`) or takes it back out of the archive. Returns
    /// `false` if it does not exist.
    pub fn archive_reading_list_entry(
        &mut self,
        id: ReadingListEntryId,
        archived: bool,
        now_ms: i64,
    ) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE reading_list SET archived_at = CASE WHEN ?2 THEN ?3 ELSE NULL END
                 WHERE id = ?1",
            )?
            .execute(params![id.0, archived, now_ms])?;
        Ok(changed > 0)
    }

    /// Deletes an entry. Returns `false` if it did not exist.
    pub fn remove_reading_list_entry(&mut self, id: ReadingListEntryId) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached("DELETE FROM reading_list WHERE id = ?1")?
            .execute([id.0])?;
        Ok(changed > 0)
    }

    /// How many entries are unread and not archived.
    pub fn unread_reading_list_count(&self) -> Result<u64> {
        let count: i64 = self
            .conn
            .prepare_cached(
                "SELECT count(*) FROM reading_list WHERE read_at IS NULL AND archived_at IS NULL",
            )?
            .query_row([], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }
}
