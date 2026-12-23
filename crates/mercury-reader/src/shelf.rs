// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The reader pages this run has made, and the `mercury-reader:` URLs that name them.
//!
//! A reader page is a generated HTML document with an origin of its own, so it is
//! served by a custom protocol handler rather than loaded as a `data:` URL or
//! written to disk. The handler runs in the same process as the browser, so a
//! process-wide shelf connects the two: [`open_reader_page`] renders an article,
//! keeps it and returns the URL to navigate to; the handler looks the URL up
//! with [`parse_reader_url`] and [`reader_shelf`].
//!
//! The shelf lives for the run and holds the pages it made; ids are unique within
//! the run. Nothing here is reachable with a privilege: a page can link to a
//! reader URL but, the scheme not being fetchable, cannot read the answer.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::extract::Article;
use crate::render::{ReaderPage, ReaderStyle};

/// The scheme of a reader page's URL.
pub const READER_SCHEME: &str = "mercury-reader";

/// Identifies a reader page kept on the shelf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReaderPageId(pub u64);

impl ReaderPageId {
    /// The URL that names this page.
    pub fn url(&self) -> String {
        format!("{READER_SCHEME}:{}", self.0)
    }
}

#[derive(Debug, Default)]
struct Inner {
    next_id: u64,
    pages: BTreeMap<u64, String>,
}

/// Reader pages kept for the run, shareable between the browser and the protocol
/// handler.
#[derive(Clone, Debug, Default)]
pub struct ReaderShelf {
    inner: Arc<Mutex<Inner>>,
}

impl ReaderShelf {
    /// An empty shelf.
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps `page` and returns its id. Ids are never reused in a shelf.
    pub fn insert(&self, page: String) -> ReaderPageId {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.next_id += 1;
        let id = inner.next_id;
        inner.pages.insert(id, page);
        ReaderPageId(id)
    }

    /// The page with this id, if it is still on the shelf.
    pub fn get(&self, id: ReaderPageId) -> Option<String> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.pages.get(&id.0).cloned()
    }

    /// How many pages are kept.
    pub fn len(&self) -> usize {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.pages.len()
    }

    /// Whether no page is kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The run's shelf, shared by the browser and the protocol handler.
pub fn reader_shelf() -> &'static ReaderShelf {
    static SHELF: OnceLock<ReaderShelf> = OnceLock::new();
    SHELF.get_or_init(ReaderShelf::new)
}

/// Renders `article` with `style`, keeps the page on the run's shelf and returns the
/// URL to open.
pub fn open_reader_page(article: &Article, style: ReaderStyle) -> String {
    let page = ReaderPage::new(article).style(style).render();
    let id = reader_shelf().insert(page);
    id.url()
}

/// The id named by a `mercury-reader:` URL (a bare number is accepted too).
pub fn parse_reader_url(url: &str) -> Option<ReaderPageId> {
    let rest = url
        .strip_prefix(READER_SCHEME)
        .map(|rest| rest.strip_prefix(':').unwrap_or(rest))
        .unwrap_or(url);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let rest = rest.trim_start_matches('/');
    let number = rest.parse::<u64>().ok()?;
    (number > 0).then_some(ReaderPageId(number))
}
