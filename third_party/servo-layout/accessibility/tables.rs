/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: A11Y-2 EE9. Table structure, table layout roles and list positions. The engine side of
//! `mercury_a11y::tables` and `lists`.
//!
//! A table's model is computed once, on the table element, during the semantics pass (which has
//! the DOM node): the analysis covers rows and cells whose accessibility nodes may not exist yet
//! in this update. It is stored per `OpaqueNode` on the tree and applied after the tree walk by
//! [`finish`], which is when every node of the table exists.

use accesskit::Role;
use a11y_dom::Node as _;
use layout_api::LayoutNode;

use super::accessibility_tree::{AccessibilityTree, AccessibilityUpdate};
use super::dom_adapter::{AccDocument, AccNode, document_root};
use mercury_a11y::lists::list_item_info;
use mercury_a11y::tables::{TableKind, analyze_table};

/// What [`finish`] sets on one node of a table (or list).
#[derive(Clone, Debug, Default)]
pub(super) struct TableNodeInfo {
    pub row_count: Option<usize>,
    pub column_count: Option<usize>,
    pub row_index: Option<usize>,
    pub column_index: Option<usize>,
    pub row_index_text: Option<String>,
    pub column_index_text: Option<String>,
    pub row_span: Option<usize>,
    pub column_span: Option<usize>,
    /// The table is a layout table: the node's role becomes the layout-table one.
    pub layout: bool,
    /// A list item's position in its list and the list's size.
    pub list: Option<(usize, usize)>,
}

impl TableNodeInfo {
    /// Fill this entry with what `other` knows (a node can be a cell and a list item).
    pub fn merge(&mut self, other: TableNodeInfo) {
        self.row_count = other.row_count.or(self.row_count);
        self.column_count = other.column_count.or(self.column_count);
        self.row_index = other.row_index.or(self.row_index);
        self.column_index = other.column_index.or(self.column_index);
        self.row_index_text = other.row_index_text.or(self.row_index_text.take());
        self.column_index_text = other.column_index_text.or(self.column_index_text.take());
        self.row_span = other.row_span.or(self.row_span);
        self.column_span = other.column_span.or(self.column_span);
        self.layout |= other.layout;
        self.list = other.list.or(self.list);
    }
}

/// Whether this element is a table (or an ARIA grid) whose model we compute.
fn is_table(node: AccNode<'_>) -> bool {
    node.local_name() == "table"
        || matches!(
            node.attr("role"),
            Some("table") | Some("grid") | Some("treegrid")
        )
}

/// Compute the model of `dom_node` if it is a table, and remember it for [`finish`].
pub(super) fn note(tree: &mut AccessibilityTree, dom_node: script::layout_dom::ServoLayoutNode<'_>) {
    let acc_node = AccNode::new(dom_node);
    if acc_node.kind() == a11y_dom::NodeKind::Element && is_table(acc_node) {
        let document = AccDocument::new(document_root(acc_node));
        if let Some(analysis) = analyze_table(&document, acc_node) {
            let layout = analysis.kind == TableKind::Layout;
            tree.note_table_node(
                acc_node.dom_node().opaque(),
                TableNodeInfo {
                    row_count: Some(analysis.row_count),
                    column_count: Some(analysis.column_count),
                    layout,
                    ..Default::default()
                },
            );
            for row in &analysis.rows {
                tree.note_table_node(
                    row.node.dom_node().opaque(),
                    TableNodeInfo {
                        row_index: Some(row.row_index),
                        row_index_text: row.row_index_text.clone(),
                        layout,
                        ..Default::default()
                    },
                );
            }
            for (cell, info) in &analysis.cells {
                tree.note_table_node(
                    cell.dom_node().opaque(),
                    TableNodeInfo {
                        row_index: Some(info.row_index),
                        column_index: Some(info.column_index),
                        row_span: Some(info.row_span),
                        column_span: Some(info.column_span),
                        row_index_text: info.row_index_text.clone(),
                        column_index_text: info.column_index_text.clone(),
                        layout,
                        ..Default::default()
                    },
                );
            }
        }
    }
    // A list item's position and its list's size.
    if acc_node.kind() == a11y_dom::NodeKind::Element
        && let Some(info) = list_item_info(&AccDocument::new(document_root(acc_node)), acc_node)
    {
        tree.note_table_node(
            acc_node.dom_node().opaque(),
            TableNodeInfo {
                list: Some((info.position, info.size)),
                ..Default::default()
            },
        );
    }
}

/// Set everything [`note`] remembered on the nodes of this update.
pub(super) fn finish(tree: &mut AccessibilityTree, update: &mut AccessibilityUpdate<'_>) {
    for (opaque, info) in tree.take_table_nodes() {
        let Some(node) = tree.node_for_opaque(opaque) else {
            continue;
        };
        let mut node = node.borrow_mut();
        let mut damage = node.apply_table_info(&info);
        if info.layout {
            let role = match node.role() {
                Role::Table => Role::LayoutTable,
                Role::Row => Role::LayoutTableRow,
                Role::Cell | Role::ColumnHeader | Role::RowHeader => Role::LayoutTableCell,
                role => role,
            };
            damage.insert(node.set_role(role));
        }
        if !damage.is_empty() {
            update.add(&mut node);
        }
    }
}
