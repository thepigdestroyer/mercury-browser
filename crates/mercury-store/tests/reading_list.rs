// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
mod common;

use common::{Fixture, NOW};
use mercury_store::{NewReadingListEntry, ReadingListFilter, Store, StoreError, VisitTransition};

const A: &str = "https://example.com/a";
const B: &str = "https://example.org/b";

fn new_entry(url: &str, title: &str) -> NewReadingListEntry {
    NewReadingListEntry {
        url: url.to_owned(),
        title: Some(title.to_owned()),
        excerpt: Some(format!("about {title}")),
        content: Some(format!("<p>{title}</p>")),
    }
}

#[test]
fn an_old_file_migrates_and_keeps_its_history() {
    let dir = common::TempDir::new("reading-migrate");
    {
        let mut store = Store::open(&dir.db()).unwrap();
        store
            .record_visit(A, Some("Alpha"), VisitTransition::Link, NOW)
            .unwrap();
    }
    {
        // Version 4 has protection records but no reading list.
        let conn = rusqlite::Connection::open(dir.db()).unwrap();
        conn.execute_batch("DROP TABLE reading_list; PRAGMA user_version = 4;")
            .unwrap();
    }
    let mut store = Store::open(&dir.db()).unwrap();
    assert_eq!(store.schema_version().unwrap(), 5);
    assert_eq!(store.history(None, None, 10).unwrap().len(), 1);
    store
        .add_reading_list_entry(&new_entry(A, "Alpha"), NOW)
        .unwrap();
    assert_eq!(store.reading_list(ReadingListFilter::All).unwrap().len(), 1);
}

#[test]
fn a_saved_article_round_trips() {
    let mut f = Fixture::new("reading-round-trip");
    let id = f
        .store
        .add_reading_list_entry(&new_entry(A, "Alpha"), NOW)
        .unwrap();
    let entry = f.store.reading_list_entry(id).unwrap().expect("the entry");
    assert_eq!(entry.url, A);
    assert_eq!(entry.title.as_deref(), Some("Alpha"));
    assert_eq!(entry.excerpt.as_deref(), Some("about Alpha"));
    assert_eq!(entry.content.as_deref(), Some("<p>Alpha</p>"));
    assert_eq!(entry.added_at, NOW);
    assert_eq!((entry.read_at, entry.archived_at), (None, None));
    assert_eq!(
        f.store
            .reading_list_entry(mercury_store::ReadingListEntryId(999))
            .unwrap(),
        None
    );
}

#[test]
fn the_same_url_replaces_the_copy_and_keeps_added_at() {
    let mut f = Fixture::new("reading-same-url");
    let first = f
        .store
        .add_reading_list_entry(&new_entry(A, "First"), NOW)
        .unwrap();
    f.store.set_reading_list_read(first, true, NOW + 1).unwrap();
    f.store
        .archive_reading_list_entry(first, true, NOW + 1)
        .unwrap();
    let second = f
        .store
        .add_reading_list_entry(&new_entry(A, "Second"), NOW + 2)
        .unwrap();
    assert_eq!(first, second);
    let entry = f.store.reading_list_entry(first).unwrap().unwrap();
    assert_eq!(entry.title.as_deref(), Some("Second"));
    assert_eq!(entry.added_at, NOW);
    assert_eq!((entry.read_at, entry.archived_at), (None, None));
    assert_eq!(
        f.store.reading_list(ReadingListFilter::All).unwrap().len(),
        1
    );
}

#[test]
fn a_save_without_a_title_keeps_the_old_one() {
    let mut f = Fixture::new("reading-keep-title");
    let id = f
        .store
        .add_reading_list_entry(&new_entry(A, "Alpha"), NOW)
        .unwrap();
    let bare = NewReadingListEntry {
        url: A.to_owned(),
        title: None,
        excerpt: None,
        content: Some("<p>new</p>".to_owned()),
    };
    f.store.add_reading_list_entry(&bare, NOW + 1).unwrap();
    let entry = f.store.reading_list_entry(id).unwrap().unwrap();
    assert_eq!(entry.title.as_deref(), Some("Alpha"));
    assert_eq!(entry.content.as_deref(), Some("<p>new</p>"));
}

#[test]
fn read_and_unread() {
    let mut f = Fixture::new("reading-read");
    let id = f
        .store
        .add_reading_list_entry(&new_entry(A, "Alpha"), NOW)
        .unwrap();
    assert_eq!(
        f.store
            .reading_list(ReadingListFilter::Unread)
            .unwrap()
            .len(),
        1
    );
    assert!(f.store.set_reading_list_read(id, true, NOW + 5).unwrap());
    assert_eq!(
        f.store.reading_list_entry(id).unwrap().unwrap().read_at,
        Some(NOW + 5)
    );
    assert_eq!(
        f.store
            .reading_list(ReadingListFilter::Unread)
            .unwrap()
            .len(),
        0
    );
    assert!(f.store.set_reading_list_read(id, false, NOW + 6).unwrap());
    assert_eq!(
        f.store.reading_list_entry(id).unwrap().unwrap().read_at,
        None
    );
    let missing = mercury_store::ReadingListEntryId(999);
    assert!(!f.store.set_reading_list_read(missing, true, NOW).unwrap());
}

#[test]
fn archived_entries_leave_the_list() {
    let mut f = Fixture::new("reading-archive");
    let id = f
        .store
        .add_reading_list_entry(&new_entry(A, "Alpha"), NOW)
        .unwrap();
    assert!(
        f.store
            .archive_reading_list_entry(id, true, NOW + 1)
            .unwrap()
    );
    assert_eq!(
        f.store.reading_list(ReadingListFilter::All).unwrap().len(),
        0
    );
    assert_eq!(
        f.store
            .reading_list(ReadingListFilter::Unread)
            .unwrap()
            .len(),
        0
    );
    let archived = f.store.reading_list(ReadingListFilter::Archived).unwrap();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].archived_at, Some(NOW + 1));
    assert!(
        f.store
            .archive_reading_list_entry(id, false, NOW + 2)
            .unwrap()
    );
    assert_eq!(
        f.store.reading_list(ReadingListFilter::All).unwrap().len(),
        1
    );
}

#[test]
fn removing_an_entry() {
    let mut f = Fixture::new("reading-remove");
    let id = f
        .store
        .add_reading_list_entry(&new_entry(A, "Alpha"), NOW)
        .unwrap();
    assert!(f.store.remove_reading_list_entry(id).unwrap());
    assert_eq!(f.store.reading_list_entry(id).unwrap(), None);
    assert!(!f.store.remove_reading_list_entry(id).unwrap());
}

#[test]
fn the_unread_count_skips_read_and_archived() {
    let mut f = Fixture::new("reading-count");
    let a = f
        .store
        .add_reading_list_entry(&new_entry(A, "Alpha"), NOW)
        .unwrap();
    let b = f
        .store
        .add_reading_list_entry(&new_entry(B, "Beta"), NOW + 1)
        .unwrap();
    assert_eq!(f.store.unread_reading_list_count().unwrap(), 2);
    f.store.set_reading_list_read(a, true, NOW + 2).unwrap();
    assert_eq!(f.store.unread_reading_list_count().unwrap(), 1);
    f.store
        .archive_reading_list_entry(b, true, NOW + 3)
        .unwrap();
    assert_eq!(f.store.unread_reading_list_count().unwrap(), 0);
}

#[test]
fn the_list_is_newest_first() {
    let mut f = Fixture::new("reading-order");
    let a = f
        .store
        .add_reading_list_entry(&new_entry(A, "Alpha"), NOW)
        .unwrap();
    let b = f
        .store
        .add_reading_list_entry(&new_entry(B, "Beta"), NOW + 1)
        .unwrap();
    let ids: Vec<_> = f
        .store
        .reading_list(ReadingListFilter::All)
        .unwrap()
        .iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(ids, [b, a]);
}

#[test]
fn a_too_long_url_is_refused() {
    let mut f = Fixture::new("reading-long-url");
    let url = format!("https://example.com/{}", "x".repeat(65_536));
    let entry = NewReadingListEntry {
        url,
        title: None,
        excerpt: None,
        content: None,
    };
    assert!(matches!(
        f.store.add_reading_list_entry(&entry, NOW),
        Err(StoreError::InvalidArgument(_))
    ));
    assert_eq!(
        f.store.reading_list(ReadingListFilter::All).unwrap().len(),
        0
    );
}

#[test]
fn a_very_long_title_is_cut() {
    let mut f = Fixture::new("reading-long-title");
    let title = "t".repeat(mercury_store::MAX_TITLE_CHARS + 10);
    let entry = NewReadingListEntry {
        url: A.to_owned(),
        title: Some(title),
        excerpt: None,
        content: None,
    };
    let id = f.store.add_reading_list_entry(&entry, NOW).unwrap();
    let entry = f.store.reading_list_entry(id).unwrap().unwrap();
    assert_eq!(
        entry.title.unwrap().chars().count(),
        mercury_store::MAX_TITLE_CHARS
    );
}
