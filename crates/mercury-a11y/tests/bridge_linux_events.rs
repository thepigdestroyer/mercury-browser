// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Linux AT-SPI event order (EE13): the events `accesskit_atspi_common` sends, as `Bridge` sees
//! them, and the one Linux-specific property of an announcement.
//!
//! The AT-SPI adapter asks for the initial tree whenever an application attaches to the window
//! (`InitialTreeRequested`), repeats that request, and asks again after a detach: the bridge must
//! activate the shown tab on the first request, do nothing on a repeat, and activate it again
//! after a detach. It also reads a live region's announcement from the node's *name* on Linux
//! (`accesskit_atspi_common` maps `label` to it), so a live node carries a label rather than only
//! a value, and the bridge must forward it unchanged.
//!
//! The Linux compile check (`cargo check --target x86_64-unknown-linux-gnu -p mercury-a11y`) is
//! left to the train's Linux leg: the Mac has no Linux target installed. No test here needs one:
//! `mercury-a11y` is engine-free and has no macOS-only code.

use accesskit::{Node, NodeId, Role, Tree, TreeId, TreeUpdate, Uuid};
use mercury_a11y::bridge::{Bridge, Command};

use Command::{Activate, Deactivate, Graft};

const A: u64 = 1;

fn tree(n: u128) -> TreeId {
    TreeId(Uuid::from_u128(n))
}

/// A one-node tree update for `tree_id`.
fn update(tree_id: TreeId) -> TreeUpdate {
    TreeUpdate {
        nodes: vec![(NodeId(0), Node::new(Role::ScrollView))],
        tree: Some(Tree::new(NodeId(0))),
        tree_id,
        focus: NodeId(0),
    }
}

/// A node with a label, as EE8 sends a live node on Linux (the T12 fixture helper): AT-SPI
/// announces a node by its name, and AccessKit's name for a node is its label.
fn with_label(mut node: Node, label: &str) -> Node {
    node.set_label(label);
    node
}

#[test]
fn an_initial_tree_request_after_the_tab_exists_activates_it() {
    // The tab is created and shown before any assistive technology attaches; the adapter's
    // first InitialTreeRequested is the bridge's attach.
    let mut bridge = Bridge::new();
    assert_eq!(bridge.tab_shown(A), []);
    assert_eq!(bridge.attach(), [Activate(A)]);
    assert_eq!(bridge.active_tab(), Some(A));
}

#[test]
fn repeated_initial_tree_requests_activate_once() {
    // The AT-SPI adapter sends InitialTreeRequested again for each new application that
    // connects; the tab is already active, so no second Activate reaches the engine.
    let mut bridge = Bridge::new();
    bridge.tab_shown(A);
    assert_eq!(bridge.attach(), [Activate(A)]);
    assert_eq!(bridge.attach(), []);
    assert_eq!(bridge.attach(), []);
    assert_eq!(bridge.active_tab(), Some(A));
}

#[test]
fn detach_then_attach_activates_again() {
    // When the last AT-SPI application goes away the adapter detaches; a later one attaching
    // asks for the initial tree again and the engine must be told to rebuild it.
    let mut bridge = Bridge::new();
    bridge.tab_shown(A);
    assert_eq!(bridge.attach(), [Activate(A)]);
    assert_eq!(bridge.activated(A, Some(tree(1))), [Graft(Some(tree(1)))]);
    assert_eq!(bridge.detach(), [Deactivate(A), Graft(None)]);
    assert_eq!(bridge.attach(), [Activate(A)]);
    assert_eq!(bridge.active_tab(), Some(A));
}

#[test]
fn live_nodes_carry_a_label_for_atspi() {
    // A live region's node reaches the platform with a label, and the bridge forwards the
    // update unchanged (it only routes and remembers). Nothing here rewrites the label.
    let mut bridge = Bridge::new();
    bridge.tab_shown(A);
    bridge.attach();
    bridge.activated(A, Some(tree(1)));

    let announcement = TreeUpdate {
        nodes: vec![(NodeId(0), with_label(Node::new(Role::Alert), "Saved"))],
        tree: None,
        tree_id: tree(1),
        focus: NodeId(0),
    };
    let passed = bridge
        .update_from(A, announcement)
        .expect("the active tab's update passes");
    let (_, node) = &passed.nodes[0];
    assert_eq!(node.label(), Some("Saved"));
    assert_eq!(node.role(), Role::Alert);

    // And a plain update of the tab still passes afterwards (the label did not change routing).
    assert!(bridge.update_from(A, update(tree(1))).is_some());
}
