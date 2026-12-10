// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Tables and lists in a live page (A11Y-2 EE9): counts and indices, the layout-table roles, ARIA
//! grid indices, a table that grows, and a list item's position.
//!
//! **Every test here starts a headless Servo, so every test is `#[ignore]`d** and named
//! `headless_servo_<what>`; they run with `make test-a11y-pages` on a machine that renders.

mod common;

use accesskit::Role;
use common::a11y_harness::A11yPage;

#[track_caller]
fn first<'a>(page: &'a A11yPage, role: Role) -> accesskit_consumer::Node<'a> {
    page.nodes()
        .into_iter()
        .find(|node| node.role() == role)
        .unwrap_or_else(|| panic!("no {role:?} in the page"))
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_data_table_has_counts_and_indices() {
    let page = A11yPage::load_page("tables-data.html");
    let table = first(&page, Role::Table);
    assert_eq!(table.data().row_count(), Some(3));
    assert_eq!(table.data().column_count(), Some(2));

    let cells: Vec<_> = page
        .nodes()
        .into_iter()
        .filter(|node| node.role() == Role::Cell || node.role() == Role::ColumnHeader)
        .collect();
    assert!(!cells.is_empty(), "the table has cells");
    let south = cells
        .iter()
        .find(|cell| page.text_of(cell).contains("South"))
        .expect("the South cell");
    assert_eq!(south.data().row_index(), Some(2));
    assert_eq!(south.data().column_index(), Some(0));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_layout_table_is_layout_table() {
    let page = A11yPage::load_page("tables-layout.html");
    assert!(
        page.nodes()
            .iter()
            .any(|node| node.role() == Role::LayoutTable)
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_an_aria_grid_uses_its_indices() {
    let page = A11yPage::load_page("tables-aria-grid.html");
    let grid = first(&page, Role::Grid);
    assert_eq!(grid.data().row_count(), Some(10), "aria-rowcount wins");
    assert_eq!(grid.data().column_count(), Some(3));
    let cell = page
        .nodes()
        .into_iter()
        .find(|node| node.role() == Role::GridCell)
        .expect("a grid cell");
    assert_eq!(cell.data().column_index(), Some(1), "aria-colindex");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_adding_a_row_updates_the_counts() {
    let mut page = A11yPage::load_page("tables-data.html");
    assert_eq!(first(&page, Role::Table).data().row_count(), Some(3));
    page.eval(
        "const row = document.createElement('tr'); \
         row.innerHTML = '<td>East</td><td>30</td>'; \
         document.getElementById('sales').querySelector('tbody').appendChild(row)",
    );
    page.spin_until(|page| first(page, Role::Table).data().row_count() == Some(4));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_list_item_has_position_and_size() {
    let page = A11yPage::load_page("lists.html");
    let items: Vec<_> = page
        .nodes()
        .into_iter()
        .filter(|node| node.role() == Role::ListItem)
        .collect();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].data().position_in_set(), Some(1));
    assert_eq!(items[0].data().size_of_set(), Some(3));
    assert_eq!(items[2].data().position_in_set(), Some(3));
}
