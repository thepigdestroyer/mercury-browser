// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use talaria_core::{BackList, Direction, POPUP_ROWS, PopupAction, row_label};

fn urls(list: &[&str]) -> Vec<String> {
    list.iter().map(|url| (*url).to_owned()).collect()
}

fn labels(popup: &talaria_core::HistoryPopup) -> Vec<&str> {
    popup.rows.iter().map(|row| row.label.as_str()).collect()
}

fn steps(popup: &talaria_core::HistoryPopup) -> Vec<i32> {
    popup.rows.iter().map(|row| row.steps).collect()
}

#[test]
fn a_back_popup_lists_the_entries_before_the_current_one_nearest_first() {
    let mut list = BackList::default();
    list.set_entries(
        urls(&[
            "https://a.test/",
            "https://b.test/",
            "https://c.test/",
            "https://d.test/",
        ]),
        3,
    );

    let popup = list.popup(Direction::Back);

    assert_eq!(labels(&popup), ["c.test/", "b.test/", "a.test/"]);
    assert_eq!(steps(&popup), [-1, -2, -3]);
    assert!(!popup.truncated);
    assert!(list.popup(Direction::Forward).is_empty());
    assert!(list.popup(Direction::Forward).is_empty());
}

#[test]
fn a_forward_popup_lists_the_next_entries_in_order() {
    let mut list = BackList::default();
    list.set_entries(
        urls(&[
            "https://a.test/",
            "https://b.test/",
            "https://c.test/",
            "https://d.test/",
        ]),
        0,
    );

    let popup = list.popup(Direction::Forward);

    assert_eq!(steps(&popup), [1, 2, 3]);
    assert_eq!(labels(&popup), ["b.test/", "c.test/", "d.test/"]);
    assert!(list.popup(Direction::Back).is_empty());
}

#[test]
fn the_popup_stops_at_fifteen_rows_and_says_so() {
    let many: Vec<String> = (0..40).map(|i| format!("https://site{i}.test/")).collect();
    let mut list = BackList::default();
    list.set_entries(many.clone(), 39);

    let popup = list.popup(Direction::Back);

    assert_eq!(popup.rows.len(), POPUP_ROWS);
    assert_eq!(POPUP_ROWS, 15);
    assert_eq!(steps(&popup), (-15..=-1).rev().collect::<Vec<i32>>());
    assert!(popup.truncated);

    let mut shorter = BackList::default();
    shorter.set_entries(many[..16].to_vec(), 15);
    let popup = shorter.popup(Direction::Back);
    assert_eq!(popup.rows.len(), 15);
    assert!(!popup.truncated);
}

#[test]
fn the_last_action_is_show_full_history() {
    let mut list = BackList::default();
    list.set_entries(urls(&["https://a.test/", "https://b.test/"]), 1);
    let popup = list.popup(Direction::Back);

    assert_eq!(
        popup.action(popup.rows.len()),
        Some(PopupAction::ShowFullHistory)
    );
    assert_eq!(popup.action(0), Some(PopupAction::Traverse(-1)));
    assert_eq!(popup.action(popup.rows.len() + 1), None);
    assert_eq!(
        talaria_core::HistoryPopup::SHOW_FULL_HISTORY_LABEL,
        "Show full history"
    );
}

#[test]
fn traversal_out_of_range_is_ignored() {
    let mut list = BackList::default();
    list.set_entries(urls(&["https://a.test/", "https://b.test/"]), 1);
    let popup = list.popup(Direction::Back);

    assert_eq!(popup.action(1), Some(PopupAction::ShowFullHistory));
    assert_eq!(popup.action(2), None);
    for row in 0..popup.rows.len() {
        match popup.action(row) {
            Some(PopupAction::Traverse(steps)) => {
                assert!(steps < 0 && steps.unsigned_abs() as usize <= 1);
            }
            other => panic!("row {row} should traverse, got {other:?}"),
        }
    }
}

#[test]
fn titles_follow_their_address_across_list_changes() {
    let mut list = BackList::default();
    list.set_entries(urls(&["https://a.test/", "https://b.test/"]), 1);
    list.set_current_title(Some("B page".to_owned()));
    list.set_entries(
        urls(&["https://a.test/", "https://b.test/", "https://c.test/"]),
        2,
    );

    let popup = list.popup(Direction::Back);
    assert_eq!(popup.rows[0].label, "B page");
    assert_eq!(popup.rows[0].steps, -1);

    list.set_entries(
        urls(&["https://a.test/", "https://b.test/", "https://c.test/"]),
        1,
    );
    list.set_current_title(None);
    list.set_entries(
        urls(&["https://a.test/", "https://b.test/", "https://c.test/"]),
        2,
    );
    let popup = list.popup(Direction::Back);
    assert_eq!(popup.rows[0].label, "b.test/");
}

#[test]
fn row_label_prefers_the_title_then_the_address_without_its_scheme() {
    assert_eq!(
        row_label("https://example.com/a/b", None),
        "example.com/a/b"
    );
    assert_eq!(
        row_label("https://example.com/a", Some("  Hello  ")),
        "Hello"
    );
    assert_eq!(row_label("", None), "New tab");
    assert_eq!(row_label("about:blank", None), "New tab");
}

#[test]
fn row_label_elides_long_titles_and_addresses_to_sixty_characters() {
    let long_title = "t".repeat(200);
    let title = row_label("https://example.com/", Some(&long_title));
    assert_eq!(title.chars().count(), 60);
    assert!(title.ends_with('…'));

    let long_url = format!("https://example.com/{}", "p".repeat(200));
    let label = row_label(&long_url, None);
    assert!(label.chars().count() <= 60);
    assert!(label.starts_with("example.com/"));
    assert!(label.ends_with('p'));
    assert!(label.contains('…'));
}

#[test]
fn a_long_history_keeps_fifty_entries_around_the_current_one() {
    let many: Vec<String> = (0..200).map(|i| format!("https://site{i}.test/")).collect();
    let mut list = BackList::default();
    list.set_entries(many, 120);

    assert_eq!(list.entries().len(), talaria_core::MAX_ENTRIES);
    assert_eq!(list.current(), talaria_core::MAX_ENTRIES / 2);
    // The popup's steps stay relative to the current entry.
    assert_eq!(steps(&list.popup(Direction::Back))[0], -1);
    assert_eq!(steps(&list.popup(Direction::Forward))[0], 1);

    // Near an end the window is clamped to the list, not shifted past it.
    let mut near_start = BackList::default();
    near_start.set_entries(
        (0..200).map(|i| format!("https://site{i}.test/")).collect(),
        2,
    );
    assert_eq!(near_start.current(), 2);
    let mut near_end = BackList::default();
    near_end.set_entries(
        (0..200).map(|i| format!("https://site{i}.test/")).collect(),
        199,
    );
    assert_eq!(near_end.current(), talaria_core::MAX_ENTRIES - 1);
    assert!(!near_end.can_go_forward());
}

#[test]
fn titles_of_entries_that_are_gone_are_forgotten() {
    let mut list = BackList::default();
    list.set_entries(urls(&["https://a.test/", "https://b.test/"]), 1);
    list.set_current_title(Some("B page".to_owned()));
    list.set_entries(urls(&["https://a.test/", "https://b.test/"]), 0);
    // While b is listed its title is known.
    assert_eq!(list.popup(Direction::Forward).rows[0].label, "B page");
    list.set_entries(urls(&["https://a.test/"]), 0);
    list.set_entries(urls(&["https://a.test/", "https://b.test/"]), 0);

    assert_eq!(list.popup(Direction::Forward).rows[0].label, "b.test/");
}

#[test]
fn a_huge_title_is_cut_before_it_is_kept() {
    let mut list = BackList::default();
    list.set_entries(urls(&["https://a.test/", "https://b.test/"]), 1);
    list.set_current_title(Some("t".repeat(100_000)));

    let kept = list.entries()[1].title.as_deref().unwrap();
    assert!(kept.chars().count() <= 512, "{}", kept.chars().count());
}

#[test]
fn current_is_clamped_to_the_list() {
    let mut list = BackList::default();
    list.set_entries(urls(&["https://a.test/"]), 7);

    assert_eq!(list.current(), 0);
    assert!(!list.can_go_back());
    assert!(!list.can_go_forward());

    let mut empty = BackList::default();
    empty.set_entries(Vec::new(), 3);
    assert_eq!(empty.current(), 0);
    assert!(empty.entries().is_empty());
}

#[test]
fn a_download_is_not_a_page_to_go_forward_to() {
    let (page, file) = ("https://a.test/", "https://a.test/file.zip");
    let mut list = BackList::default();
    list.set_entries(urls(&[page, file]), 1);
    assert_eq!(list.page_before(), Some(page));

    // The tab goes back from the download; the engine's list still has it.
    list.set_download(file.to_owned());
    list.set_entries(urls(&[page, file]), 0);

    assert!(!list.can_go_forward());
    assert!(list.download_is_next());
    assert!(list.popup(Direction::Forward).is_empty());
    assert_eq!(list.page_before(), None);

    // A page opened after it takes its place in the engine's list.
    list.set_entries(urls(&[page, "https://b.test/"]), 1);
    list.set_entries(urls(&[page, "https://b.test/"]), 0);
    assert!(list.can_go_forward());
    assert!(!list.download_is_next());
}

#[test]
fn an_address_that_was_a_download_can_be_a_page_later() {
    let (page, file) = ("https://a.test/", "https://a.test/report");
    let mut list = BackList::default();
    list.set_entries(urls(&[page, file]), 1);
    list.set_download(file.to_owned());
    list.set_entries(urls(&[page, file]), 0);

    list.set_entries(urls(&[page, file]), 1);
    list.set_entries(urls(&[page, file]), 0);

    assert!(list.can_go_forward());
    assert_eq!(list.popup(Direction::Forward).rows.len(), 1);
}
