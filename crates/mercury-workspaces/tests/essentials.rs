// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Essentials pins: adding, editing a home URL, attaching a tab, ordering and bounds.

use mercury_workspaces::{
    EssentialId, EssentialsBook, MAX_ESSENTIALS, RestoredEssential, WorkspaceError,
};

fn book_with(count: usize) -> EssentialsBook {
    let mut book = EssentialsBook::new();
    for n in 0..count {
        book.add(&format!("https://site{n}.example/"), "")
            .expect("a pin");
    }
    book
}

#[test]
fn adding_pins_numbers_them_and_defaults_the_title_to_the_host() {
    let mut book = EssentialsBook::new();

    let first = book.add("https://example.com/a", "").expect("added");
    let second = book
        .add("https://other.example/", "  My \t site ")
        .expect("added");

    assert_eq!(first, EssentialId::new(1));
    assert_eq!(second, EssentialId::new(2));
    assert_eq!(book.get(first).expect("there").title(), "example.com");
    assert_eq!(book.get(second).expect("there").title(), "My  site");
    assert_eq!(
        book.add("https://third.example/", &"t".repeat(2000))
            .expect("added"),
        EssentialId::new(3)
    );
    assert_eq!(
        book.get(EssentialId::new(3)).expect("there").title().len(),
        1024
    );
    assert_eq!(book.len(), 3);
    assert!(!book.is_empty());
}

#[test]
fn a_pin_can_change_its_home_url() {
    let mut book = EssentialsBook::new();
    let id = book.add("https://example.com/a", "Mine").expect("added");

    book.edit_home_url(id, "https://other.example/")
        .expect("edited");

    let pin = book.get(id).expect("there");
    assert_eq!(pin.home_url(), "https://other.example/");
    assert_eq!(pin.title(), "Mine", "the title stays");
    assert_eq!(
        book.edit_home_url(id, "javascript:alert(1)"),
        Err(WorkspaceError::BadUrl)
    );
    assert_eq!(
        book.get(id).expect("there").home_url(),
        "https://other.example/"
    );
    assert_eq!(
        book.edit_home_url(EssentialId::new(99), "https://a.example/"),
        Err(WorkspaceError::EssentialNotFound)
    );
}

#[test]
fn removing_a_pin_frees_its_tab() {
    let mut book = EssentialsBook::new();
    let id = book.add("https://example.com/", "").expect("added");
    book.attach_tab(id, 42).expect("attached");

    let removed = book.remove(id).expect("removed");

    assert_eq!(removed.tab(), Some(42));
    assert_eq!(book.essential_of_tab(42), None);
    assert!(book.get(id).is_none());
    assert_eq!(book.remove(id), None);
}

#[test]
fn attaching_a_tab_and_finding_the_pin_of_a_tab() {
    let mut book = EssentialsBook::new();
    let first = book.add("https://a.example/", "").expect("added");
    let second = book.add("https://b.example/", "").expect("added");

    book.attach_tab(first, 42).expect("attached");

    assert_eq!(book.get(first).expect("there").tab(), Some(42));
    assert_eq!(book.essential_of_tab(42), Some(first));
    assert_eq!(book.essential_of_tab(43), None);

    book.attach_tab(second, 42).expect("moved");

    assert_eq!(book.get(first).expect("there").tab(), None);
    assert_eq!(book.get(second).expect("there").tab(), Some(42));
    assert_eq!(book.essential_of_tab(42), Some(second));
    assert_eq!(book.detach_tab(second), Some(42));
    assert_eq!(book.detach_tab(second), None);
    assert_eq!(
        book.attach_tab(EssentialId::new(99), 1),
        Err(WorkspaceError::EssentialNotFound)
    );
}

#[test]
fn at_most_32_pins() {
    let mut book = book_with(MAX_ESSENTIALS);

    assert_eq!(book.len(), 32);
    assert_eq!(
        book.add("https://one-more.example/", ""),
        Err(WorkspaceError::TooManyEssentials)
    );
}

#[test]
fn ids_are_never_reused() {
    let mut book = EssentialsBook::new();
    let first = book.add("https://a.example/", "").expect("added");
    book.remove(first);

    assert_eq!(
        book.add("https://b.example/", "").expect("added"),
        EssentialId::new(2)
    );
    book.raise_next_id(10);
    assert_eq!(
        book.add("https://c.example/", "").expect("added"),
        EssentialId::new(10)
    );
    assert_eq!(book.next_id(), 11);
}

#[test]
fn restore_honours_a_free_hint_and_ignores_a_taken_one() {
    let mut book = EssentialsBook::new();
    let restored = |hint: u64| RestoredEssential {
        id_hint: Some(hint),
        home_url: "https://example.com/".to_owned(),
        title: String::new(),
    };

    assert_eq!(
        book.restore(restored(5)).expect("restored"),
        EssentialId::new(5)
    );
    assert_eq!(book.next_id(), 6);
    assert_eq!(
        book.restore(restored(5)).expect("restored"),
        EssentialId::new(6)
    );
    assert_eq!(
        book.restore(restored(0)).expect("restored"),
        EssentialId::new(7)
    );
    assert_eq!(
        book.restore(restored(u64::MAX)).expect("restored"),
        EssentialId::new(8)
    );
    assert_eq!(
        book.restore(RestoredEssential {
            id_hint: None,
            home_url: "javascript:alert(1)".to_owned(),
            title: String::new(),
        }),
        Err(WorkspaceError::BadUrl)
    );
}

#[test]
fn reordering_matches_the_named_order_and_keeps_the_rest() {
    let mut book = book_with(4);
    let ids: Vec<EssentialId> = (1..=4).map(EssentialId::new).collect();

    book.reorder_to_match(&[ids[2], ids[0], ids[0], EssentialId::new(99)]);

    let order: Vec<u64> = book.items().iter().map(|pin| pin.id().value()).collect();
    assert_eq!(order, vec![3, 1, 2, 4]);
}
