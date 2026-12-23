/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file for SCR-1 (ED21 scroll anchoring): the fragment-tree adapter around the pure
// selection and offset math in `scroll_anchoring.rs`. The rules follow CSS Scroll Anchoring 1
// (<https://drafts.csswg.org/css-scroll-anchoring-1/>) and Gecko's ScrollAnchorContainer
// (layout/generic/ScrollAnchorContainer.cpp, MPL-2.0) as a design; no Gecko code is copied.
// It lives in its own file, not in `scroll_anchoring.rs`, because that file is compiled as a
// module of the pure test target (`tests/scroll_anchoring.rs`), where this crate's fragment tree
// types do not exist.

use app_units::Au;
use paint_api::display_list::{ScrollTree, ScrollType, SpatialTreeNodeInfo};
use rustc_hash::{FxHashMap, FxHashSet};
use servo_config::pref;
use style::computed_values::position::T as Position;
use webrender_api::ExternalScrollId;
use webrender_api::units::LayoutVector2D;

use crate::fragment_tree::{Fragment, FragmentFlags, FragmentTree};
use crate::geom::PhysicalRect;
use crate::scroll_anchoring::{
    AnchorCandidate, AnchorKey, AnchorPoint, AnchorRect, anchored_offset, select_anchor,
};

/// One scroller's anchor from before a reflow: what to find again, and where it was.
struct ScrollAnchorEntry {
    scroll_id: ExternalScrollId,
    key: AnchorKey,
    /// The anchor's border-box origin in the scroller's content coordinates.
    position: AnchorPoint,
}

/// The anchors of every scroller before a reflow, so that after it each scroller can be moved by
/// the displacement of its anchor.
#[derive(Default)]
pub(crate) struct ScrollAnchorSnapshot(Vec<ScrollAnchorEntry>);

/// The external scroll id of the outermost scroll node of `scroll_tree` (the viewport's).
fn root_scroll_id(scroll_tree: &ScrollTree) -> Option<ExternalScrollId> {
    for node in &scroll_tree.nodes {
        let SpatialTreeNodeInfo::Scroll(info) = &node.info else {
            continue;
        };
        let mut ancestor = node.parent;
        let mut is_nested = false;
        while let Some(id) = ancestor {
            let ancestor_node = scroll_tree.get_node(id);
            if matches!(ancestor_node.info, SpatialTreeNodeInfo::Scroll(_)) {
                is_nested = true;
                break;
            }
            ancestor = ancestor_node.parent;
        }
        if !is_nested {
            return Some(info.external_id);
        }
    }
    None
}

/// The scrollport of `scroll_id` in its scroller's content coordinates: the offset the content is
/// shown at, and the size of the visible box.
fn scrollport_in_content_space(
    scroll_tree: &ScrollTree,
    scroll_id: ExternalScrollId,
) -> Option<AnchorRect> {
    let node = scroll_tree
        .nodes
        .iter()
        .find(|node| node.external_id() == Some(scroll_id))?;
    let SpatialTreeNodeInfo::Scroll(info) = &node.info else {
        return None;
    };
    Some(AnchorRect::new(
        AnchorPoint::new(
            Au::from_f32_px(info.offset.x),
            Au::from_f32_px(info.offset.y),
        ),
        euclid::Size2D::new(
            Au::from_f32_px(info.clip_rect.size().width),
            Au::from_f32_px(info.clip_rect.size().height),
        ),
    ))
}

/// Whether `box_fragment` is excluded from anchor selection by its own properties (the subtree is
/// excluded with it). `overflow-anchor: none` joins this check with SCR-1 T5, when the property is
/// in Servo's Stylo.
fn box_fragment_is_excluded(box_fragment: &crate::fragment_tree::BoxFragment) -> bool {
    let style = box_fragment.style();
    if style.get_box().position == Position::Fixed {
        return true;
    }
    if box_fragment
        .base
        .flags
        .intersects(FragmentFlags::DO_NOT_PAINT | FragmentFlags::IS_OUTSIDE_LIST_ITEM_MARKER)
    {
        return true;
    }
    false
}

/// Walk `fragment` depth first in tree order, collecting one candidate per box fragment for the
/// scroller it belongs to. `position` is the origin of the parent's content rectangle in
/// `scroller`'s content coordinates.
fn walk_fragments(
    fragment: &Fragment,
    position: AnchorPoint,
    scroller: ExternalScrollId,
    excluded: bool,
    scroll_tree: &ScrollTree,
    candidates: &mut Vec<(ExternalScrollId, AnchorCandidate)>,
) {
    let mut child_position = position;
    let mut child_scroller = scroller;
    let mut child_excluded = excluded;

    if let Some(box_fragment) = fragment.retrieve_box_fragment().as_deref() {
        let is_excluded = excluded || box_fragment_is_excluded(box_fragment);
        if let Some(tag) = box_fragment.base.tag {
            candidates.push((
                scroller,
                AnchorCandidate {
                    key: AnchorKey(tag.to_display_list_fragment_id()),
                    rect: to_anchor_rect(
                        box_fragment
                            .border_rect()
                            .translate(position.to_vector().cast_unit()),
                    ),
                    excluded: is_excluded,
                },
            ));
        }

        // A fragment that generates its own scroll frame starts a new scroller for its children:
        // they no longer belong to the outer one, and their coordinates start at its content.
        child_position = AnchorPoint::zero();
        child_excluded = false;
        if let Some(scroll_id) = box_fragment
            .generated_scroll_tree_node_id()
            .and_then(|node_id| scroll_tree.get_node(node_id).external_id())
        {
            child_scroller = scroll_id;
        } else {
            child_position = position + box_fragment.content_rect().origin.to_vector().cast_unit();
            child_excluded = is_excluded;
        }
    } else if let Some(base) = fragment.base() {
        child_position = position + base.rect().origin.to_vector().cast_unit();
    }

    let Some(children) = fragment.children() else {
        return;
    };
    for child in children.iter() {
        walk_fragments(
            child,
            child_position,
            child_scroller,
            child_excluded,
            scroll_tree,
            candidates,
        );
    }
}

fn to_anchor_rect(rect: PhysicalRect<Au>) -> AnchorRect {
    AnchorRect::new(
        AnchorPoint::new(rect.origin.x, rect.origin.y),
        euclid::Size2D::new(rect.size.width, rect.size.height),
    )
}

impl ScrollAnchorSnapshot {
    /// Walk the fragment tree and the scroll tree; empty when either is missing or the
    /// preference is off.
    pub(crate) fn capture(
        fragment_tree: Option<&FragmentTree>,
        scroll_tree: Option<&ScrollTree>,
    ) -> Self {
        if !pref!(layout_css_scroll_anchoring_enabled) {
            return Self::default();
        }
        let (Some(fragment_tree), Some(scroll_tree)) = (fragment_tree, scroll_tree) else {
            return Self::default();
        };
        let Some(root_scroll_id) = root_scroll_id(scroll_tree) else {
            return Self::default();
        };

        let mut candidates = Vec::new();
        for fragment in &fragment_tree.root_fragments {
            walk_fragments(
                fragment,
                AnchorPoint::zero(),
                root_scroll_id,
                false,
                scroll_tree,
                &mut candidates,
            );
        }

        let mut entries = Vec::new();
        for scroll_id in candidates.iter().map(|(scroll_id, _)| *scroll_id) {
            if entries.iter().any(|entry: &ScrollAnchorEntry| entry.scroll_id == scroll_id) {
                continue;
            }
            let Some(scrollport) = scrollport_in_content_space(scroll_tree, scroll_id) else {
                continue;
            };
            let scroller_candidates = || {
                candidates
                    .iter()
                    .filter(|(candidate_scroller, _)| *candidate_scroller == scroll_id)
                    .map(|(_, candidate)| AnchorCandidate {
                        key: candidate.key,
                        rect: candidate.rect,
                        excluded: candidate.excluded,
                    })
            };
            let Some(key) = select_anchor(scroller_candidates(), scrollport) else {
                continue;
            };
            let Some(position) = candidates
                .iter()
                .filter(|(candidate_scroller, _)| *candidate_scroller == scroll_id)
                .find(|(_, candidate)| candidate.key == key)
                .map(|(_, candidate)| candidate.rect.origin)
            else {
                continue;
            };
            entries.push(ScrollAnchorEntry {
                scroll_id,
                key,
                position,
            });
        }
        Self(entries)
    }

    /// Find each anchor in the new fragment tree and move its scroller by the anchor's
    /// displacement. Returns the absolute offsets to send to paint, one per adjusted scroller.
    pub(crate) fn adjust(
        &self,
        fragment_tree: &FragmentTree,
        scroll_tree: &mut ScrollTree,
        suppressed: &FxHashSet<ExternalScrollId>,
    ) -> Vec<(ExternalScrollId, LayoutVector2D)> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let Some(root_scroll_id) = root_scroll_id(scroll_tree) else {
            return Vec::new();
        };

        let mut candidates = Vec::new();
        for fragment in &fragment_tree.root_fragments {
            walk_fragments(
                fragment,
                AnchorPoint::zero(),
                root_scroll_id,
                false,
                scroll_tree,
                &mut candidates,
            );
        }

        // The first fragment of a key wins (a tag is unique in a tree).
        let mut positions: FxHashMap<u64, (ExternalScrollId, AnchorPoint, bool)> =
            FxHashMap::default();
        for (scroll_id, candidate) in candidates {
            positions
                .entry(candidate.key.0)
                .or_insert((scroll_id, candidate.rect.origin, candidate.excluded));
        }

        let mut adjusted = Vec::new();
        for entry in &self.0 {
            // A script or user scroll of this scroller since the last reflow: do not fight it.
            if suppressed.contains(&entry.scroll_id) {
                continue;
            }
            let Some((scroll_id, new_position, excluded)) = positions.get(&entry.key.0) else {
                continue;
            };
            // The anchor must still belong to the same scroller, and not have become excluded
            // (an element in an `overflow-anchor: none` subtree is as good as removed).
            if *scroll_id != entry.scroll_id || *excluded {
                continue;
            }
            let Some(current) = scroll_tree.scroll_offset(entry.scroll_id) else {
                continue;
            };
            let offset = anchored_offset(current, entry.position, *new_position);
            // Despite its name the setter takes the absolute offset, and it returns the one the
            // scroll tree clamped to; paint gets that, never the requested delta.
            if let Some(offset) = scroll_tree.set_scroll_offset_for_node_with_external_scroll_id(
                entry.scroll_id,
                offset,
                ScrollType::Script,
            ) {
                adjusted.push((entry.scroll_id, offset));
            }
        }
        adjusted
    }
}
