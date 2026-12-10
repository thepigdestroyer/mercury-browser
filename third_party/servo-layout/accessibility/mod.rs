/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use layout_api::{AccessibilityDamage, AccessibilitySelection};
use rustc_hash::{FxHashMap, FxHashSet};
use script::layout_dom::ServoLayoutNode;
use style::dom::OpaqueNode;

use crate::display_list::StackingContextTree;
use crate::layout_impl::LayoutThread;

mod accessibility_node;
mod accessibility_tree;
// Mercury: a11y-1 item 4 (`dom_adapter`, `semantics`) and item 5 (`frames`): roles, names, states and
// relations come from `mercury-a11y` through an adapter over the layout DOM, and an `<iframe>`'s node
// grafts the tree of its document.
mod dom_adapter;
mod frames;
mod semantics;
// Mercury: A11Y-2 (EE6-EE11): text runs, live regions, tables, node bounds and the update gate; stubs until
// their tasks fill them in.
pub(crate) mod damage;
mod geometry;
mod live;
mod tables;
mod text_runs;

pub use accessibility_tree::AccessibilityTree;

/// Everything the accessibility tree needs from layout in order to compute node bounds during an
/// update.
pub(crate) struct AccessibilityContext<'update> {
    pub(crate) layout_thread: &'update LayoutThread,
    pub(crate) stacking_context_tree: &'update StackingContextTree,
    pub(crate) focused_element: Option<OpaqueNode>,
    pub(crate) rooted_nodes_for_integrity_check: Option<FxHashSet<OpaqueNode>>,
    // Mercury: A11Y-2 EE6-C. The document and control selection of this reflow.
    pub(crate) selection: AccessibilitySelection,
    // Mercury: A11Y-2 (EE8): the `ariaNotify()` announcements to turn into transient live nodes.
    pub(crate) announcements: Vec<layout_api::Announcement>,
}

/// All the [`AccessibilityDamage`] which comes from outside the accessibility tree itself.
pub(crate) type AccessibilityDamageMap<'a> =
    FxHashMap<OpaqueNode, (ServoLayoutNode<'a>, AccessibilityDamage)>;
