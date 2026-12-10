// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The two lists the new tab page's tiles come from: the most visited pages, and the
//! Bookmarks Bar (the user's pinned tiles).
//!
//! Both are reads. The page's frecency is the score [`crate::Store::suggest`] already keeps
//! up to date; a caller that wants today's ranking refreshes it first with
//! [`crate::Store::refresh_frecencies`]. No row is interpreted here beyond what it says: the
//! page decides how many tiles to show and which ones share a site.

use rusqlite::params;

use crate::Store;
use crate::bookmarks::{BookmarkRoot, KIND_BOOKMARK};
use crate::error::Result;

/// The most rows one call returns; a larger `limit` is clamped to it.
pub const MAX_TOP_SITES: u32 = 32;

/// One page of the "most visited" list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopSite {
    /// The page's URL.
    pub url: String,
    /// Its title, empty when no visit had one.
    pub title: String,
    /// Its stored frecency: the same score address-bar suggestions rank by.
    pub frecency: i64,
    /// How many visits it has.
    pub visit_count: i64,
}

/// One tile pinned in the Bookmarks Bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedTile {
    /// The bookmarked page's URL.
    pub url: String,
    /// The bookmark's title, or the page's when the bookmark has none.
    pub title: String,
}

/// The best pages by stored score. Hidden pages and pages never visited are left out: a
/// bookmark alone is not a visit, and a hidden page is one the user asked not to see.
const TOP_SITES_SQL: &str = "
    SELECT url, coalesce(title, ''), frecency, visit_count
    FROM places INDEXED BY places_by_frecency
    WHERE hidden = 0 AND visit_count > 0
    ORDER BY frecency DESC, id DESC
    LIMIT ?1";

/// The Bookmarks Bar's bookmarks, in bar order: folders and separators have no URL to open.
const PINNED_TILES_SQL: &str = "
    SELECT p.url, coalesce(nullif(b.title, ''), p.title, '')
    FROM bookmarks b JOIN places p ON p.id = b.place_id
    WHERE b.parent_id = ?1 AND b.kind = ?2
    ORDER BY b.position, b.id
    LIMIT ?3";

impl Store {
    /// The most visited pages, best stored frecency first, at most `limit` of them
    /// (clamped to [`MAX_TOP_SITES`]).
    pub fn top_sites(&self, limit: u32) -> Result<Vec<TopSite>> {
        let limit = limit.min(MAX_TOP_SITES);
        let mut statement = self.conn.prepare_cached(TOP_SITES_SQL)?;
        let rows = statement.query_map(params![limit], |row| {
            Ok(TopSite {
                url: row.get(0)?,
                title: row.get(1)?,
                frecency: row.get(2)?,
                visit_count: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The bookmarks of the Bookmarks Bar, in bar order, at most `limit` of them
    /// (clamped to [`MAX_TOP_SITES`]).
    pub fn pinned_tiles(&self, limit: u32) -> Result<Vec<PinnedTile>> {
        let bar = self.bookmark_root(BookmarkRoot::Toolbar)?;
        let limit = limit.min(MAX_TOP_SITES);
        let mut statement = self.conn.prepare_cached(PINNED_TILES_SQL)?;
        let rows = statement.query_map(params![bar.0, KIND_BOOKMARK, limit], |row| {
            Ok(PinnedTile {
                url: row.get(0)?,
                title: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VisitTransition;

    fn visit(store: &mut Store, url: &str, title: &str, at: i64) {
        store
            .record_visit(url, Some(title), VisitTransition::Link, at)
            .unwrap();
    }

    #[test]
    fn top_sites_lists_the_best_frecency_first_and_leaves_hidden_pages_out() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(store.top_sites(8).unwrap(), Vec::new());
        visit(&mut store, "https://old.example/", "Old", 1_000);
        visit(&mut store, "https://often.example/", "Often", 2_000);
        visit(&mut store, "https://often.example/", "Often", 2_100);
        visit(&mut store, "https://hidden.example/", "Hidden", 3_000);
        store
            .conn
            .execute(
                "UPDATE places SET hidden = 1 WHERE url = ?1",
                ["https://hidden.example/"],
            )
            .unwrap();

        let sites = store.top_sites(2).unwrap();
        let urls: Vec<&str> = sites.iter().map(|site| site.url.as_str()).collect();
        assert_eq!(urls, ["https://often.example/", "https://old.example/"]);
        assert_eq!(sites[0].title, "Often");
        assert_eq!(sites[0].visit_count, 2);
        assert!(sites[0].frecency > sites[1].frecency);
        // The limit is clamped, not trusted.
        assert_eq!(store.top_sites(u32::MAX).unwrap().len(), 2);
    }

    #[test]
    fn pinned_tiles_follow_the_bookmarks_bar_and_skip_folders() {
        let mut store = Store::open_in_memory().unwrap();
        let bar = store.bookmark_root(BookmarkRoot::Toolbar).unwrap();
        store
            .add_bookmark(bar, None, "Second", "https://b.example/", "g-b", 0)
            .unwrap();
        let folder = store
            .add_bookmark_folder(bar, None, "Folder", "g-f", 0)
            .unwrap();
        store
            .add_bookmark(folder, None, "In folder", "https://c.example/", "g-c", 0)
            .unwrap();
        store
            .add_bookmark(bar, None, "First", "https://a.example/", "g-a", 0)
            .unwrap();

        let tiles = store.pinned_tiles(8).unwrap();
        assert_eq!(
            tiles,
            vec![
                PinnedTile {
                    url: "https://b.example/".to_owned(),
                    title: "Second".to_owned()
                },
                PinnedTile {
                    url: "https://a.example/".to_owned(),
                    title: "First".to_owned()
                },
            ]
        );
        assert_eq!(store.pinned_tiles(1).unwrap().len(), 1);
    }

    #[test]
    fn pinned_tiles_with_no_title_anywhere_are_titled_empty() {
        let mut store = Store::open_in_memory().unwrap();
        // A visit that had no title leaves the place's title NULL.
        store
            .record_visit(
                "https://untitled.example/",
                None,
                VisitTransition::Link,
                1_000,
            )
            .unwrap();
        let bar = store.bookmark_root(BookmarkRoot::Toolbar).unwrap();
        store
            .add_bookmark(bar, None, "", "https://untitled.example/", "g-u", 0)
            .unwrap();

        let tiles = store.pinned_tiles(8).unwrap();
        assert_eq!(
            tiles,
            vec![PinnedTile {
                url: "https://untitled.example/".to_owned(),
                title: String::new(),
            }]
        );
    }
}
