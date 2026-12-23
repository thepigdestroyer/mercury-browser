/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: A11Y-2 (EE9). New file: the engine side of `mercury_a11y::tables` and
//! `mercury_a11y::lists` (see MERCURY.md).
//!
//! For every table that was damaged (the table itself, a row or a cell changed), the table model is
//! built once from the DOM and its data is copied onto the AccessKit nodes: row and column counts on
//! the table, indices and spans on the cells, index texts and sort direction where the page gives
//! them. A table the Firefox heuristic calls a layout table gets `LayoutTable`, `LayoutTableRow` and
//! `LayoutTableCell` roles, which macOS maps to groups (read as text, not as a one-column table).
//! A list item gets its position and size, and a `ListMarker` child with the marker text (kept
//! apart from the DOM children like the text runs).

use a11y_dom::Node as _;
use accesskit::{NodeId, Role, SortDirection};
use layout_api::LayoutNode;
use mercury_a11y::HostState;
use mercury_a11y::tables::{TableAnalysis, TableKind, analyze_table};
use rustc_hash::FxHashSet;
use script::layout_dom::ServoLayoutNode;
use style::dom::OpaqueNode;

use super::accessibility_tree::{AccessibilityTree, AccessibilityUpdate};
use super::dom_adapter::{AccDocument, AccNode, document_root, layout_node_for_opaque};

/// Copy the table model onto the tree for every damaged table, and the list data for every damaged
/// list item.
pub(super) fn finish(tree: &mut AccessibilityTree, update: &mut AccessibilityUpdate<'_>) {
    let changed: Vec<NodeId> = update.changed_nodes().collect();
    let mut analysed: FxHashSet<OpaqueNode> = FxHashSet::default();
    for id in changed {
        let Some(opaque) = tree.opaque_for_id(id) else {
            continue;
        };
        let dom_node = layout_node_for_opaque(opaque);
        if dom_node.as_element().is_none() {
            continue;
        }
        let acc = AccNode::new(dom_node);
        if acc.is_element("li") {
            update_list_item(tree, update, dom_node);
        }
        let Some(table) = nearest_table(acc) else {
            continue;
        };
        if analysed.insert(table.opaque()) {
            update_table(tree, update, table);
        }
    }
}

/// The table this node belongs to (itself or the nearest ancestor).
fn nearest_table(node: AccNode<'_>) -> Option<ServoLayoutNode<'_>> {
    let mut current = Some(node);
    while let Some(node) = current {
        if node.is_element("table") || is_table_role(node) {
            return Some(node.dom_node());
        }
        current = node.parent();
    }
    None
}

fn is_table_role(node: AccNode<'_>) -> bool {
    matches!(
        node.attr("role").and_then(|role| role.split_whitespace().next()),
        Some("table" | "grid" | "treegrid")
    )
}

/// The document the rules read, for one node.
fn document_of<'dom>(node: AccNode<'dom>) -> AccDocument<'dom> {
    AccDocument::new(document_root(node))
}

/// Build the model of `table` once and copy it onto its nodes.
fn update_table(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    table: ServoLayoutNode<'_>,
) {
    let acc = AccNode::new(table);
    let doc = document_of(acc);
    let Some(analysis) = analyze_table(&doc, acc) else {
        return;
    };
    let layout = analysis.kind == TableKind::Layout;

    if let Some(table_node) = tree.node_for_opaque(table.opaque()) {
        let mut node = table_node.borrow_mut();
        if layout {
            node.set_role(Role::LayoutTable);
        }
        node.with_accesskit_node(|accesskit| {
            accesskit.set_row_count(analysis.row_count);
            accesskit.set_column_count(analysis.column_count);
        });
        update.add(&mut node);
    }

    for row in &analysis.rows {
        let Some(row_node) = tree.node_for_opaque(row.node.dom_node().opaque()) else {
            continue;
        };
        let mut node = row_node.borrow_mut();
        if layout {
            node.set_role(Role::LayoutTableRow);
        }
        node.with_accesskit_node(|accesskit| {
            accesskit.set_row_index(row.row_index);
            if let Some(text) = &row.row_index_text {
                accesskit.set_row_index_text(text.clone());
            }
        });
        update.add(&mut node);
    }

    for (cell, info) in &analysis.cells {
        let Some(cell_node) = tree.node_for_opaque(cell.dom_node().opaque()) else {
            continue;
        };
        let sort = sort_direction(cell.attr("aria-sort"));
        let mut node = cell_node.borrow_mut();
        if layout {
            node.set_role(Role::LayoutTableCell);
        }
        node.with_accesskit_node(|accesskit| {
            accesskit.set_row_index(info.row_index);
            accesskit.set_column_index(info.column_index);
            accesskit.set_row_span(info.row_span);
            accesskit.set_column_span(info.column_span);
            if let Some(text) = &info.row_index_text {
                accesskit.set_row_index_text(text.clone());
            }
            if let Some(text) = &info.column_index_text {
                accesskit.set_column_index_text(text.clone());
            }
            if let Some(sort) = sort {
                accesskit.set_sort_direction(sort);
            }
        });
        update.add(&mut node);
    }

    update_header_association(tree, update, &analysis);
}

/// `aria-sort` as AccessKit's sort direction.
fn sort_direction(value: Option<&str>) -> Option<SortDirection> {
    match value? {
        "ascending" => Some(SortDirection::Ascending),
        "descending" => Some(SortDirection::Descending),
        "other" => Some(SortDirection::Other),
        _ => None,
    }
}

/// The header cells associated with a cell (explicit `headers` and the implicit scope) become
/// its `labelled_by`.
fn update_header_association(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    analysis: &TableAnalysis<AccNode<'_>>,
) {
    for (cell, headers) in &analysis.header_for {
        let Some(cell_node) = tree.node_for_opaque(cell.dom_node().opaque()) else {
            continue;
        };
        let header_ids: Vec<NodeId> = headers
            .iter()
            .filter_map(|header| tree.existing_id_for_opaque(header.dom_node().opaque()))
            .collect();
        if header_ids.is_empty() {
            continue;
        }
        let mut node = cell_node.borrow_mut();
        node.with_accesskit_node(|accesskit| accesskit.set_labelled_by(header_ids.clone()));
        update.add(&mut node);
    }
}

/// Position, size and marker of one list item.
fn update_list_item(
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    item: ServoLayoutNode<'_>,
) {
    let acc = AccNode::new(item);
    let doc = document_of(acc);
    let Some(info) = mercury_a11y::lists::list_item_info(&doc, acc) else {
        return;
    };
    let marker_text = doc.list_marker_text(acc);
    let Some(item_node) = tree.node_for_opaque(item.opaque()) else {
        return;
    };
    let weak_self = item_node.downgrade();
    let mut node = item_node.borrow_mut();
    node.with_accesskit_node(|accesskit| {
        accesskit.set_position_in_set(info.position);
        accesskit.set_size_of_set(info.size);
    });

    let old_marker = node.list_marker_child().cloned();
    match (old_marker, marker_text) {
        (Some(marker), Some(text)) => {
            {
                let mut marker_ref = marker.borrow_mut();
                if marker_ref.accesskit_node().label() != Some(text.as_str()) {
                    marker_ref.with_accesskit_node(|accesskit| {
                        accesskit.set_label(text.clone());
                        accesskit.set_value(text);
                    });
                    update.add(&mut *marker_ref);
                }
            }
            node.append_list_marker(marker, weak_self);
        },
        (None, Some(text)) => {
            let (_, marker) = tree.create_synthetic_node(update);
            {
                let mut marker_ref = marker.borrow_mut();
                marker_ref.set_role(Role::ListMarker);
                marker_ref.with_accesskit_node(|accesskit| {
                    accesskit.set_label(text.clone());
                    accesskit.set_value(text);
                });
                update.add(&mut *marker_ref);
            }
            node.append_list_marker(marker, weak_self);
        },
        (Some(marker), None) => {
            let id = marker.borrow().id();
            node.clear_list_marker();
            tree.remove_synthetic_node(id);
        },
        (None, None) => {},
    }
    update.add(&mut node);
}
