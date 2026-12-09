// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The Library hub's row model (MI05): open tabs, recently closed tabs, history, downloads and
//! bookmarks in one searchable list.
//!
//! Each source keeps its own reader and hands this model plain rows; a row carries a typed
//! [`RowId`], never a callback, so a click is dispatched back to the source that made it. The
//! model owns the section order, the cap, and the search.

use mercury_store::{BookmarkId, BookmarkKind, BookmarkNode};

/// The most rows the hub keeps.
pub const MAX_ROWS: usize = 2000;

/// Where a row comes from, in the order the hub shows the sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// Tabs open now, all windows.
    OpenTabs,
    /// Tabs closed recently.
    ClosedTabs,
    /// History visits.
    History,
    /// Download records.
    Downloads,
    /// Bookmarked pages.
    Bookmarks,
}

impl Section {
    /// Every section, in display order.
    pub const ALL: [Section; 5] = [
        Section::OpenTabs,
        Section::ClosedTabs,
        Section::History,
        Section::Downloads,
        Section::Bookmarks,
    ];
}

/// What a row is in its source, typed so the click goes back to the right owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowId {
    /// A live tab.
    Tab(u64),
    /// A closed tab, by its index in the closed list.
    ClosedTab(usize),
    /// A history visit.
    Visit(i64),
    /// A download record.
    Download(i64),
    /// A bookmark.
    Bookmark(BookmarkId),
}

/// One row of the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its section.
    pub section: Section,
    /// Its identity in that section.
    pub id: RowId,
    /// What it is called.
    pub title: String,
    /// Where it goes.
    pub url: String,
    /// When it happened, in milliseconds since the Unix epoch, if the source knows.
    pub at_ms: Option<i64>,
}

impl Row {
    /// The row of a bookmark node, or `None` for a folder or separator (they are not opened
    /// from the hub; the bookmarks manager edits them).
    pub fn from_bookmark(node: &BookmarkNode) -> Option<Self> {
        let BookmarkKind::Bookmark { url } = &node.kind else {
            return None;
        };
        Some(Self {
            section: Section::Bookmarks,
            id: RowId::Bookmark(node.id),
            title: node.title.clone(),
            url: url.clone(),
            at_ms: Some(node.added_at_ms),
        })
    }
}

/// The hub's rows and search.
#[derive(Debug, Default)]
pub struct Library {
    rows: Vec<Row>,
    words: Vec<String>,
}

impl Library {
    /// An empty hub.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces every row, keeping at most [`MAX_ROWS`] of them in the order given.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        self.rows.truncate(MAX_ROWS);
    }

    /// Replaces one section's rows and keeps the others. A source refreshes its own section
    /// without touching the rest.
    pub fn set_section(&mut self, section: Section, rows: Vec<Row>) {
        self.rows.retain(|row| row.section != section);
        self.rows.extend(rows);
        self.rows.truncate(MAX_ROWS);
    }

    /// Sets the search: every word must appear in a row's title or URL, case-insensitively.
    /// Spaces separate words; an empty query shows everything.
    pub fn set_query(&mut self, query: &str) {
        self.words = query
            .split_whitespace()
            .map(|word| word.to_lowercase())
            .collect();
    }

    /// The rows the search keeps, grouped by section in display order, each section in the
    /// order its source gave (a source lists newest first).
    pub fn visible(&self) -> Vec<&Row> {
        let mut rows = self
            .rows
            .iter()
            .filter(|row| self.matches(row))
            .collect::<Vec<_>>();
        rows.sort_by_key(|row| row.section);
        rows
    }

    /// The visible rows of each non-empty section, in display order.
    pub fn sections(&self) -> Vec<(Section, Vec<&Row>)> {
        let mut sections: Vec<(Section, Vec<&Row>)> = Vec::new();
        for row in self.visible() {
            match sections.last_mut() {
                Some((section, rows)) if *section == row.section => rows.push(row),
                _ => sections.push((row.section, vec![row])),
            }
        }
        sections
    }

    /// How many rows each section holds (all rows, not only the visible ones), in display
    /// order, zeros included.
    pub fn counts(&self) -> Vec<(Section, usize)> {
        Section::ALL
            .into_iter()
            .map(|section| {
                (
                    section,
                    self.rows
                        .iter()
                        .filter(|row| row.section == section)
                        .count(),
                )
            })
            .collect()
    }

    fn matches(&self, row: &Row) -> bool {
        self.words.iter().all(|word| {
            row.title.to_lowercase().contains(word) || row.url.to_lowercase().contains(word)
        })
    }
}

#[cfg(test)]
mod tests {
    use mercury_store::{BookmarkId, BookmarkKind};

    use super::*;

    fn tab(id: u64, title: &str, url: &str) -> Row {
        Row {
            section: Section::OpenTabs,
            id: RowId::Tab(id),
            title: title.to_owned(),
            url: url.to_owned(),
            at_ms: None,
        }
    }

    fn visit(id: i64, title: &str, url: &str, at_ms: i64) -> Row {
        Row {
            section: Section::History,
            id: RowId::Visit(id),
            title: title.to_owned(),
            url: url.to_owned(),
            at_ms: Some(at_ms),
        }
    }

    fn bookmark_node(kind: BookmarkKind, title: &str) -> BookmarkNode {
        BookmarkNode {
            id: BookmarkId(7),
            guid: "guid".to_owned(),
            parent: None,
            position: 0,
            title: title.to_owned(),
            kind,
            added_at_ms: 42,
            modified_at_ms: 0,
        }
    }

    #[test]
    fn a_bookmark_row_is_only_a_bookmark() {
        let row = Row::from_bookmark(&bookmark_node(
            BookmarkKind::Bookmark {
                url: "https://a.test/".to_owned(),
            },
            "A",
        ))
        .unwrap();
        assert_eq!(
            row,
            Row {
                section: Section::Bookmarks,
                id: RowId::Bookmark(BookmarkId(7)),
                title: "A".to_owned(),
                url: "https://a.test/".to_owned(),
                at_ms: Some(42),
            }
        );
        assert_eq!(
            Row::from_bookmark(&bookmark_node(BookmarkKind::Folder, "F")),
            None
        );
        assert_eq!(
            Row::from_bookmark(&bookmark_node(BookmarkKind::Separator, "")),
            None
        );
    }

    #[test]
    fn rows_group_by_section_in_display_order_keeping_each_sources_order() {
        let mut library = Library::new();
        library.set_rows(vec![
            visit(2, "newer", "https://n.test/", 20),
            tab(1, "tab", "https://t.test/"),
            visit(1, "older", "https://o.test/", 10),
        ]);
        assert_eq!(
            library
                .visible()
                .iter()
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            vec![RowId::Tab(1), RowId::Visit(2), RowId::Visit(1)]
        );
        assert_eq!(
            library
                .sections()
                .iter()
                .map(|(section, rows)| (*section, rows.len()))
                .collect::<Vec<_>>(),
            vec![(Section::OpenTabs, 1), (Section::History, 2)]
        );
        assert_eq!(
            library.counts(),
            vec![
                (Section::OpenTabs, 1),
                (Section::ClosedTabs, 0),
                (Section::History, 2),
                (Section::Downloads, 0),
                (Section::Bookmarks, 0),
            ]
        );
    }

    #[test]
    fn a_section_can_be_replaced_alone() {
        let mut library = Library::new();
        library.set_rows(vec![
            tab(1, "tab", "https://t.test/"),
            visit(1, "old", "https://o.test/", 1),
        ]);
        library.set_section(
            Section::History,
            vec![
                visit(2, "new", "https://n.test/", 2),
                visit(3, "newer", "https://m.test/", 3),
            ],
        );
        assert_eq!(
            library
                .visible()
                .iter()
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            vec![RowId::Tab(1), RowId::Visit(2), RowId::Visit(3)]
        );
    }

    #[test]
    fn search_needs_every_word_in_the_title_or_the_url() {
        let mut library = Library::new();
        library.set_rows(vec![
            tab(1, "Rust docs", "https://doc.rust-lang.org/"),
            tab(2, "Python", "https://python.org/"),
        ]);
        library.set_query("rust");
        assert_eq!(library.visible().len(), 1);
        library.set_query("RUST lang");
        assert_eq!(library.visible().len(), 1);
        library.set_query("rust python");
        assert_eq!(library.visible().len(), 0);
        library.set_query("   ");
        assert_eq!(library.visible().len(), 2);
    }

    #[test]
    fn the_hub_is_capped() {
        let mut library = Library::new();
        library.set_rows(
            (0..MAX_ROWS as u64 + 10)
                .map(|id| tab(id, "t", "https://t.test/"))
                .collect(),
        );
        assert_eq!(library.visible().len(), MAX_ROWS);
    }
}
