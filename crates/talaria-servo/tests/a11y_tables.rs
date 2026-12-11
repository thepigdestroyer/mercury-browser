// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Tables and lists in a headless Servo (A11Y-2, EE9): a data table has its counts and cell
//! indices, a layout table reads as groups, an ARIA grid uses its own indices, a new row updates
//! the counts, and a list item has its position, size and a marker.
//!
//! **Every test here starts a headless Servo, so every test is `#[ignore]`d** and named
//! `headless_servo_<what>`: run them with `make test-a11y-pages`.

mod common;

use accesskit::Role;
use accesskit_consumer::Node as TreeNode;
use common::a11y_harness::A11yPage;

/// The first visible node with this role.
#[track_caller]
fn first<'a>(page: &'a A11yPage, role: Role) -> TreeNode<'a> {
    page.nodes()
        .into_iter()
        .find(|node| node.role() == role)
        .unwrap_or_else(|| panic!("no {role:?} in the page:\n{}", page.snapshot()))
}

/// The first visible node with this role whose subtree text is exactly `text`.
#[track_caller]
fn with_text<'a>(page: &'a A11yPage, role: Role, text: &str) -> TreeNode<'a> {
    page.nodes()
        .into_iter()
        .find(|node| node.role() == role && page.text_of(node) == text)
        .unwrap_or_else(|| panic!("no {role:?} with text {text:?}:\n{}", page.snapshot()))
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_data_table_has_counts_and_indices() {
    let page = A11yPage::load_page("tables-data.html");

    let table = first(&page, Role::Table);
    // The header row and the three body rows.
    assert_eq!(table.data().row_count(), Some(4));
    assert_eq!(table.data().column_count(), Some(2));

    let apple = with_text(&page, Role::Cell, "apple");
    assert_eq!(apple.data().row_index(), Some(1));
    assert_eq!(apple.data().column_index(), Some(0));
    assert_eq!(apple.data().row_span(), Some(1));
    assert_eq!(apple.data().column_span(), Some(1));

    let both = with_text(&page, Role::Cell, "both");
    assert_eq!(both.data().column_span(), Some(2));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_layout_table_is_layout_table() {
    let page = A11yPage::load_page("tables-layout.html");
    first(&page, Role::LayoutTable);
    first(&page, Role::LayoutTableRow);
    first(&page, Role::LayoutTableCell);
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_an_aria_grid_uses_its_indices() {
    let page = A11yPage::load_page("tables-aria-grid.html");
    let grid = first(&page, Role::Grid);
    assert_eq!(grid.data().row_count(), Some(10));
    assert_eq!(grid.data().column_count(), Some(5));

    let cell = with_text(&page, Role::GridCell, "cell one");
    assert_eq!(cell.data().row_index(), Some(2));
    assert_eq!(cell.data().column_index(), Some(1));
    // The human-readable index texts come from `aria-*indextext`, not from the numeric index.
    assert_eq!(cell.data().column_index_text(), Some("second column"));
    assert_eq!(cell.data().row_index_text(), None);
    let row = page
        .nodes()
        .into_iter()
        .find(|node| node.role() == Role::Row)
        .expect("the grid has a row");
    assert_eq!(row.data().row_index_text(), Some("third row"));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_implicit_column_headers_are_labelled_by() {
    let page = A11yPage::load_page("tables-data.html");
    let header = page
        .nodes()
        .into_iter()
        .find(|node| node.role() == Role::ColumnHeader && page.text_of(node) == "Item")
        .expect("the table has a column header");
    let header_id = header.locate().0;
    let apple = with_text(&page, Role::Cell, "apple");
    assert!(
        apple.labelled_by().any(|node| node.locate().0 == header_id),
        "a plain th column header is associated with the cells below it"
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_adding_a_row_updates_the_counts() {
    let mut page = A11yPage::load_page("tables-data.html");
    let before = first(&page, Role::Table).data().row_count();
    page.eval("addRow()");
    page.settle();
    let after = first(&page, Role::Table).data().row_count();
    assert_eq!(after, before.map(|count| count + 1));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_list_item_has_position_and_size_and_a_marker() {
    let page = A11yPage::load_page("lists.html");

    let two = with_text(&page, Role::ListItem, "two");
    assert_eq!(two.data().position_in_set(), Some(2));
    assert_eq!(two.data().size_of_set(), Some(3));

    let marker = two
        .children()
        .find(|child| child.role() == Role::ListMarker)
        .expect("the list item has a marker");
    assert_eq!(marker.data().label(), Some("• "));

    // An ordered list numbers from its position (the counter pass's value is not read here).
    let second = with_text(&page, Role::ListItem, "second");
    assert_eq!(second.data().position_in_set(), Some(2));
    assert_eq!(second.data().size_of_set(), Some(2));
    let marker = second
        .children()
        .find(|child| child.role() == Role::ListMarker)
        .expect("the ordered item has a marker");
    assert_eq!(marker.data().label(), Some("2. "));
}
