// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The pane tree of split view: two to four panes in a binary tree of splits.

use std::collections::BTreeMap;
use std::fmt;

use crate::geometry::{Axis, Direction, Rect, Size};
use crate::ratio::Ratio;
use crate::snapshot::{PaneNodeSnapshot, PaneTreeSnapshot};

/// The most panes one window shows at once (Firefox's and Zen's limit).
pub const MAX_PANES: usize = 4;

/// The id of one pane in a tree. Stable for the tree's life and never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaneId(u64);

impl PaneId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Why a pane operation was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneError {
    /// No pane with that id is in the tree.
    UnknownPane(PaneId),
    /// The tree's only pane cannot be closed.
    LastPane,
    /// The tree already holds [`MAX_PANES`] panes.
    TooManyPanes,
    /// That content is already in another pane: one tab, one pane.
    DuplicateContent,
    /// No split on that axis is above the pane.
    NoSplitOnAxis,
    /// There is no open glance to split.
    NoGlance,
    /// The snapshot's focused content is not one of its leaves.
    UnknownContent,
    /// The snapshot is malformed beyond a bad focus.
    InvalidSnapshot(&'static str),
}

impl fmt::Display for PaneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPane(pane) => write!(formatter, "no pane {}", pane.value()),
            Self::LastPane => formatter.write_str("the last pane cannot be closed"),
            Self::TooManyPanes => write!(formatter, "a window shows at most {MAX_PANES} panes"),
            Self::DuplicateContent => formatter.write_str("that content is already in a pane"),
            Self::NoSplitOnAxis => formatter.write_str("no split on that axis above the pane"),
            Self::NoGlance => formatter.write_str("no glance is open"),
            Self::UnknownContent => formatter.write_str("the focused content is not in the tree"),
            Self::InvalidSnapshot(reason) => write!(formatter, "invalid pane snapshot: {reason}"),
        }
    }
}

impl std::error::Error for PaneError {}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Leaf(PaneId),
    Split(Split),
}

#[derive(Clone, Debug, PartialEq)]
struct Split {
    axis: Axis,
    ratio: Ratio,
    first: Box<Node>,
    second: Box<Node>,
}

/// What one pane shows and where it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanePlacement<P> {
    pub pane: PaneId,
    pub content: P,
    pub rect: Rect,
}

/// One to [`MAX_PANES`] panes in a binary tree of splits, one of them focused.
///
/// Invariants, kept by every operation: the tree has 1 to [`MAX_PANES`] leaves,
/// `contents` has exactly the leaves, no content is in two panes, and `focused` is one of
/// them. Content is any `Copy + Eq` value (the desktop app uses its `TabId`).
#[derive(Clone, Debug, PartialEq)]
pub struct PaneTree<P> {
    root: Node,
    contents: BTreeMap<PaneId, P>,
    focused: PaneId,
    /// Panes focused before the current one, oldest first (`focus_back` walks it backwards).
    focus_history: Vec<PaneId>,
    next_id: u64,
}

impl<P: Copy + Eq> PaneTree<P> {
    /// A one-pane tree showing `first`.
    pub fn new(first: P) -> Self {
        let id = PaneId::new(1);
        Self {
            root: Node::Leaf(id),
            contents: BTreeMap::from([(id, first)]),
            focused: id,
            focus_history: Vec::new(),
            next_id: 2,
        }
    }

    /// Rebuilds a tree from a snapshot, clamping nothing (a [`Ratio`] is always valid)
    /// and refusing duplicates, more than [`MAX_PANES`] leaves, or a focused content that
    /// is not a leaf.
    pub fn from_snapshot(snapshot: PaneTreeSnapshot<P>) -> Result<Self, PaneError> {
        if leaf_count(&snapshot.root) > MAX_PANES {
            return Err(PaneError::TooManyPanes);
        }
        let mut contents = BTreeMap::new();
        let mut next_id = 1;
        let root = node_from_snapshot(&snapshot.root, &mut contents, &mut next_id)?;
        let focused = match contents
            .iter()
            .find(|(_, content)| **content == snapshot.focused)
        {
            Some((pane, _)) => *pane,
            None => return Err(PaneError::UnknownContent),
        };
        Ok(Self {
            root,
            contents,
            focused,
            focus_history: Vec::new(),
            next_id,
        })
    }

    /// The tree as plain data, or `None` if an invariant was broken (never today): the
    /// session then saves the window as one pane.
    pub fn snapshot(&self) -> Option<PaneTreeSnapshot<P>> {
        Some(PaneTreeSnapshot {
            root: snapshot_node(&self.root, &self.contents)?,
            focused: self.focused_content()?,
        })
    }

    /// How many panes the tree shows.
    pub fn len(&self) -> usize {
        self.contents.len()
    }

    /// Always false: a tree has at least one pane. Present for the `len` lint.
    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn contains(&self, pane: PaneId) -> bool {
        self.contents.contains_key(&pane)
    }

    /// The panes in visual order (left to right, top to bottom).
    pub fn panes(&self) -> impl Iterator<Item = PaneId> {
        let mut panes = Vec::with_capacity(self.len());
        collect_leaves(&self.root, &mut panes);
        panes.into_iter()
    }

    /// The contents in visual order.
    pub fn contents(&self) -> impl Iterator<Item = P> + '_ {
        self.panes().filter_map(|pane| self.content(pane))
    }

    pub fn content(&self, pane: PaneId) -> Option<P> {
        self.contents.get(&pane).copied()
    }

    /// The pane showing `content`, if any.
    pub fn pane_of(&self, content: P) -> Option<PaneId> {
        self.contents
            .iter()
            .find(|(_, held)| **held == content)
            .map(|(pane, _)| *pane)
    }

    pub fn focused(&self) -> PaneId {
        self.focused
    }

    pub fn focused_content(&self) -> Option<P> {
        self.content(self.focused)
    }

    /// Focuses `pane`; `false` if no such pane. The previously focused pane is remembered
    /// for [`focus_back`](Self::focus_back).
    pub fn focus(&mut self, pane: PaneId) -> bool {
        if !self.contains(pane) {
            return false;
        }
        if pane != self.focused {
            self.focus_history.retain(|held| *held != pane);
            self.focus_history.push(self.focused);
            if self.focus_history.len() > MAX_PANES {
                self.focus_history.remove(0);
            }
            self.focused = pane;
        }
        true
    }

    /// Focuses the next pane in visual order, wrapping.
    pub fn focus_next(&mut self) -> PaneId {
        self.focus_step(1)
    }

    /// Focuses the previous pane in visual order, wrapping.
    pub fn focus_previous(&mut self) -> PaneId {
        self.focus_step(usize::MAX)
    }

    fn focus_step(&mut self, step: usize) -> PaneId {
        let order = self.panes().collect::<Vec<_>>();
        if order.is_empty() {
            return self.focused;
        }
        let index = order
            .iter()
            .position(|pane| *pane == self.focused)
            .unwrap_or(0);
        let next = match step {
            1 => order[(index + 1) % order.len()],
            _ => order[(index + order.len() - 1) % order.len()],
        };
        self.focus(next);
        next
    }

    /// Focuses the nearest pane toward `direction`, compared on the layout of `size`;
    /// `None` when no pane lies that way. A pane that overlaps the focused one on the
    /// perpendicular axis wins over a diagonal pane that is merely closer.
    pub fn focus_direction(&mut self, direction: Direction, size: Size) -> Option<PaneId> {
        let layout = self.layout(size);
        let current = layout
            .iter()
            .find(|placement| placement.pane == self.focused)?
            .rect;
        let (current_x, current_y) = current.center();
        let mut best: Option<(PaneId, bool, f32, f32)> = None;
        for placement in &layout {
            if placement.pane == self.focused {
                continue;
            }
            let (x, y) = placement.rect.center();
            let (dx, dy) = (x - current_x, y - current_y);
            let (primary, secondary) = match direction {
                Direction::Right if dx > 0.0 => (dx, dy.abs()),
                Direction::Left if dx < 0.0 => (-dx, dy.abs()),
                Direction::Down if dy > 0.0 => (dy, dx.abs()),
                Direction::Up if dy < 0.0 => (-dy, dx.abs()),
                _ => continue,
            };
            let overlapping = match direction {
                Direction::Left | Direction::Right => {
                    placement.rect.y < current.bottom() && placement.rect.bottom() > current.y
                }
                Direction::Up | Direction::Down => {
                    placement.rect.x < current.right() && placement.rect.right() > current.x
                }
            };
            let better = match best {
                None => true,
                Some((_, best_overlapping, best_primary, best_secondary)) => {
                    if overlapping != best_overlapping {
                        overlapping
                    } else if primary != best_primary {
                        primary < best_primary
                    } else {
                        secondary < best_secondary
                    }
                }
            };
            if better {
                best = Some((placement.pane, overlapping, primary, secondary));
            }
        }
        let pane = best.map(|(pane, _, _, _)| pane)?;
        self.focus(pane);
        Some(pane)
    }

    /// Focuses the pane focused before the current one, walking back, skipping panes that
    /// were closed meanwhile.
    pub fn focus_back(&mut self) -> Option<PaneId> {
        while let Some(pane) = self.focus_history.pop() {
            if self.contains(pane) {
                self.focused = pane;
                return Some(pane);
            }
        }
        None
    }

    /// Splits `pane` in two along `axis`, showing `content` in the new second pane,
    /// which becomes focused.
    pub fn split(&mut self, pane: PaneId, axis: Axis, content: P) -> Result<PaneId, PaneError> {
        if !self.contains(pane) {
            return Err(PaneError::UnknownPane(pane));
        }
        if self.len() >= MAX_PANES {
            return Err(PaneError::TooManyPanes);
        }
        if self.pane_of(content).is_some() {
            return Err(PaneError::DuplicateContent);
        }
        let id = PaneId::new(self.next_id);
        self.next_id += 1;
        if !split_leaf(&mut self.root, pane, axis, id) {
            return Err(PaneError::UnknownPane(pane));
        }
        self.contents.insert(id, content);
        self.focus(id);
        Ok(id)
    }

    /// Splits the focused pane.
    pub fn split_focused(&mut self, axis: Axis, content: P) -> Result<PaneId, PaneError> {
        let focused = self.focused;
        self.split(focused, axis, content)
    }

    /// Removes `pane` (the caller closes its tab or keeps it elsewhere), promoting its
    /// sibling; the focused pane moves to the nearest remaining pane if it was this one.
    pub fn close(&mut self, pane: PaneId) -> Result<P, PaneError> {
        if !self.contains(pane) {
            return Err(PaneError::UnknownPane(pane));
        }
        if self.len() == 1 {
            return Err(PaneError::LastPane);
        }
        let layout_before = self.layout(Size::new(1.0, 1.0));
        let content = match self.contents.get(&pane) {
            Some(content) => *content,
            None => return Err(PaneError::UnknownPane(pane)),
        };
        // A real check, not a debug_assert: in a release build the assertion is
        // compiled out, and with it the removal itself.
        if !remove_leaf(&mut self.root, pane) {
            return Err(PaneError::InvalidSnapshot(
                "a pane in the contents is missing from the tree",
            ));
        }
        self.contents.remove(&pane);
        self.focus_history.retain(|held| *held != pane);
        if self.focused == pane {
            let closed = layout_before
                .iter()
                .find(|placement| placement.pane == pane)
                .map(|placement| placement.rect);
            let remaining = self.layout(Size::new(1.0, 1.0));
            let nearest = closed.and_then(|closed| nearest_by_center(closed, &remaining));
            if let Some(nearest) = nearest {
                self.focused = nearest;
            } else if let Some(first) = remaining.first() {
                self.focused = first.pane;
            }
        }
        // The pane just focused must not also sit in the history, or focus_back
        // would return the pane that is already focused.
        self.focus_history.retain(|held| *held != self.focused);
        Ok(content)
    }

    /// Puts `content` in `pane` and returns what was there.
    pub fn set_content(&mut self, pane: PaneId, content: P) -> Result<P, PaneError> {
        if !self.contains(pane) {
            return Err(PaneError::UnknownPane(pane));
        }
        if let Some(other) = self.pane_of(content)
            && other != pane
        {
            return Err(PaneError::DuplicateContent);
        }
        match self.contents.insert(pane, content) {
            Some(previous) => Ok(previous),
            None => Err(PaneError::UnknownPane(pane)),
        }
    }

    /// Exchanges the contents of two panes; the focused tab stays focused, so the focus
    /// moves to the other pane when one of the two was focused.
    pub fn swap(&mut self, first: PaneId, second: PaneId) -> Result<(), PaneError> {
        if !self.contains(first) {
            return Err(PaneError::UnknownPane(first));
        }
        if !self.contains(second) {
            return Err(PaneError::UnknownPane(second));
        }
        if first == second {
            return Ok(());
        }
        let first_content = match self.contents.get(&first) {
            Some(content) => *content,
            None => return Err(PaneError::UnknownPane(first)),
        };
        let second_content = match self.contents.get(&second) {
            Some(content) => *content,
            None => return Err(PaneError::UnknownPane(second)),
        };
        self.contents.insert(first, second_content);
        self.contents.insert(second, first_content);
        if self.focused == first {
            self.focused = second;
        } else if self.focused == second {
            self.focused = first;
        }
        self.focus_history.retain(|held| *held != self.focused);
        Ok(())
    }

    /// The ratio of the nearest split above `pane` on `axis`.
    pub fn ratio(&self, pane: PaneId, axis: Axis) -> Option<Ratio> {
        if !self.contains(pane) {
            return None;
        }
        find_ratio(&self.root, pane, axis)
    }

    /// Sets the ratio of the nearest split above `pane` on `axis`.
    pub fn set_ratio(&mut self, pane: PaneId, axis: Axis, ratio: Ratio) -> Result<(), PaneError> {
        if !self.contains(pane) {
            return Err(PaneError::UnknownPane(pane));
        }
        match adjust_in(&mut self.root, pane, axis, 0, Some(ratio)) {
            Some(_) => Ok(()),
            None => Err(PaneError::NoSplitOnAxis),
        }
    }

    /// Moves the nearest split above `pane` on `axis` by `delta` permille and returns
    /// the new ratio.
    pub fn adjust_ratio(
        &mut self,
        pane: PaneId,
        axis: Axis,
        delta: i32,
    ) -> Result<Ratio, PaneError> {
        if !self.contains(pane) {
            return Err(PaneError::UnknownPane(pane));
        }
        match adjust_in(&mut self.root, pane, axis, delta, None) {
            Some(ratio) => Ok(ratio),
            None => Err(PaneError::NoSplitOnAxis),
        }
    }

    /// Every pane with its content and rectangle, in visual order.
    pub fn layout(&self, size: Size) -> Vec<PanePlacement<P>> {
        let mut placements = Vec::with_capacity(self.len());
        let rect = Rect::new(0.0, 0.0, size.width, size.height);
        layout_node(&self.root, rect, &self.contents, &mut placements);
        placements
    }

    /// The rectangle of one pane in a layout of `size`.
    pub fn rect_of(&self, pane: PaneId, size: Size) -> Option<Rect> {
        self.layout(size)
            .into_iter()
            .find(|placement| placement.pane == pane)
            .map(|placement| placement.rect)
    }

    /// The pane under a point, if any (a divider belongs to neither).
    pub fn pane_at(&self, x: f32, y: f32, size: Size) -> Option<PaneId> {
        self.layout(size)
            .into_iter()
            .find(|placement| placement.rect.contains(x, y))
            .map(|placement| placement.pane)
    }
}

fn collect_leaves(node: &Node, out: &mut Vec<PaneId>) {
    match node {
        Node::Leaf(id) => out.push(*id),
        Node::Split(split) => {
            collect_leaves(&split.first, out);
            collect_leaves(&split.second, out);
        }
    }
}

fn subtree_contains(node: &Node, pane: PaneId) -> bool {
    match node {
        Node::Leaf(id) => *id == pane,
        Node::Split(split) => {
            subtree_contains(&split.first, pane) || subtree_contains(&split.second, pane)
        }
    }
}

fn split_leaf(node: &mut Node, pane: PaneId, axis: Axis, new: PaneId) -> bool {
    match node {
        Node::Leaf(id) if *id == pane => {
            let old = *id;
            *node = Node::Split(Split {
                axis,
                ratio: Ratio::HALF,
                first: Box::new(Node::Leaf(old)),
                second: Box::new(Node::Leaf(new)),
            });
            true
        }
        Node::Leaf(_) => false,
        Node::Split(split) => {
            split_leaf(&mut split.first, pane, axis, new)
                || split_leaf(&mut split.second, pane, axis, new)
        }
    }
}

/// Removes the leaf and promotes its sibling; `false` if the pane is not here.
fn remove_leaf(node: &mut Node, pane: PaneId) -> bool {
    let promoted = match node {
        Node::Leaf(_) => None,
        Node::Split(split) => {
            if matches!(split.first.as_ref(), Node::Leaf(id) if *id == pane) {
                Some(std::mem::replace(
                    &mut split.second,
                    Box::new(Node::Leaf(PaneId::new(0))),
                ))
            } else if matches!(split.second.as_ref(), Node::Leaf(id) if *id == pane) {
                Some(std::mem::replace(
                    &mut split.first,
                    Box::new(Node::Leaf(PaneId::new(0))),
                ))
            } else {
                None
            }
        }
    };
    if let Some(promoted) = promoted {
        *node = *promoted;
        return true;
    }
    match node {
        Node::Split(split) => {
            remove_leaf(&mut split.first, pane) || remove_leaf(&mut split.second, pane)
        }
        Node::Leaf(_) => false,
    }
}

fn nearest_by_center<P: Copy>(closed: Rect, placements: &[PanePlacement<P>]) -> Option<PaneId> {
    let (closed_x, closed_y) = closed.center();
    placements
        .iter()
        .min_by(|first, second| {
            let (first_x, first_y) = first.rect.center();
            let (second_x, second_y) = second.rect.center();
            let first_distance = (first_x - closed_x).powi(2) + (first_y - closed_y).powi(2);
            let second_distance = (second_x - closed_x).powi(2) + (second_y - closed_y).powi(2);
            first_distance.total_cmp(&second_distance)
        })
        .map(|placement| placement.pane)
}

fn find_ratio(node: &Node, pane: PaneId, axis: Axis) -> Option<Ratio> {
    let Node::Split(split) = node else {
        return None;
    };
    let in_first = subtree_contains(&split.first, pane);
    let in_second = subtree_contains(&split.second, pane);
    if !in_first && !in_second {
        return None;
    }
    let child = if in_first {
        &split.first
    } else {
        &split.second
    };
    if let Some(ratio) = find_ratio(child, pane, axis) {
        return Some(ratio);
    }
    if split.axis == axis {
        return Some(split.ratio);
    }
    None
}

/// Walks to the nearest split above `pane` on `axis` and either moves it by `delta`
/// or sets it to `set`; returns the new ratio.
fn adjust_in(
    node: &mut Node,
    pane: PaneId,
    axis: Axis,
    delta: i32,
    set: Option<Ratio>,
) -> Option<Ratio> {
    let Node::Split(split) = node else {
        return None;
    };
    let in_first = subtree_contains(&split.first, pane);
    let in_second = subtree_contains(&split.second, pane);
    if !in_first && !in_second {
        return None;
    }
    let child = if in_first {
        &mut split.first
    } else {
        &mut split.second
    };
    if let Some(ratio) = adjust_in(child, pane, axis, delta, set) {
        return Some(ratio);
    }
    if split.axis == axis {
        split.ratio = match set {
            Some(ratio) => ratio,
            None => split.ratio.adjusted(delta),
        };
        return Some(split.ratio);
    }
    None
}

fn layout_node<P: Copy>(
    node: &Node,
    rect: Rect,
    contents: &BTreeMap<PaneId, P>,
    placements: &mut Vec<PanePlacement<P>>,
) {
    match node {
        Node::Leaf(id) => {
            if let Some(content) = contents.get(id).copied() {
                placements.push(PanePlacement {
                    pane: *id,
                    content,
                    rect,
                });
            }
        }
        Node::Split(split) => {
            let (first, second) = rect.split(split.axis, split.ratio.fraction());
            layout_node(&split.first, first, contents, placements);
            layout_node(&split.second, second, contents, placements);
        }
    }
}

fn leaf_count<P>(snapshot: &PaneNodeSnapshot<P>) -> usize {
    match snapshot {
        PaneNodeSnapshot::Leaf(_) => 1,
        PaneNodeSnapshot::Split { first, second, .. } => leaf_count(first) + leaf_count(second),
    }
}

fn node_from_snapshot<P: Copy + Eq>(
    snapshot: &PaneNodeSnapshot<P>,
    contents: &mut BTreeMap<PaneId, P>,
    next_id: &mut u64,
) -> Result<Node, PaneError> {
    match snapshot {
        PaneNodeSnapshot::Leaf(content) => {
            if contents.values().any(|held| held == content) {
                return Err(PaneError::DuplicateContent);
            }
            let id = PaneId::new(*next_id);
            *next_id += 1;
            contents.insert(id, *content);
            Ok(Node::Leaf(id))
        }
        PaneNodeSnapshot::Split {
            axis,
            ratio,
            first,
            second,
        } => Ok(Node::Split(Split {
            axis: *axis,
            ratio: *ratio,
            first: Box::new(node_from_snapshot(first, contents, next_id)?),
            second: Box::new(node_from_snapshot(second, contents, next_id)?),
        })),
    }
}

fn snapshot_node<P: Copy>(
    node: &Node,
    contents: &BTreeMap<PaneId, P>,
) -> Option<PaneNodeSnapshot<P>> {
    match node {
        Node::Leaf(id) => Some(PaneNodeSnapshot::Leaf(contents.get(id).copied()?)),
        Node::Split(split) => Some(PaneNodeSnapshot::Split {
            axis: split.axis,
            ratio: split.ratio,
            first: Box::new(snapshot_node(&split.first, contents)?),
            second: Box::new(snapshot_node(&split.second, contents)?),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> PaneTree<u32> {
        PaneTree::new(10)
    }

    fn assert_close(actual: Rect, expected: Rect) {
        let near = |first: f32, second: f32| (first - second).abs() < 0.01;
        assert!(
            near(actual.x, expected.x)
                && near(actual.y, expected.y)
                && near(actual.width, expected.width)
                && near(actual.height, expected.height),
            "{actual:?} is not {expected:?}"
        );
    }

    /// The invariants of `PaneTree`: one leaf per content, no content twice, the
    /// focused pane in the tree, and a snapshot that restores.
    fn assert_invariants(tree: &PaneTree<u32>, step: &str) {
        let panes = tree.panes().collect::<Vec<_>>();
        assert_eq!(
            panes.len(),
            tree.len(),
            "root and contents disagree at {step}"
        );
        assert!(
            tree.contains(tree.focused()),
            "the focused pane is gone at {step}"
        );
        let contents = tree.contents().collect::<Vec<_>>();
        assert_eq!(
            contents.len(),
            tree.len(),
            "a pane has no content at {step}"
        );
        for pane in &panes {
            let content = tree.content(*pane).expect("every pane has a content");
            assert_eq!(
                tree.pane_of(content),
                Some(*pane),
                "content {content} is shared at {step}"
            );
        }
        let mut unique = contents.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            unique.len(),
            contents.len(),
            "the same content is in two panes at {step}"
        );
        assert_eq!(tree.layout(Size::new(100.0, 100.0)).len(), tree.len());
        let snapshot = tree.snapshot().expect("a valid tree snapshots");
        let restored = PaneTree::from_snapshot(snapshot).expect("its snapshot restores");
        assert_eq!(restored.len(), tree.len());
        assert_eq!(restored.focused_content(), tree.focused_content());
        assert_eq!(
            restored.contents().collect::<Vec<_>>(),
            tree.contents().collect::<Vec<_>>()
        );
    }

    /// Spec §11: the invariants hold after every step of a deterministic operation
    /// sequence covering split, close, swap, focus, content, ratio and history.
    #[test]
    fn the_invariants_hold_through_an_operation_sequence() {
        let mut tree = PaneTree::new(1);
        assert_invariants(&tree, "new");
        let a = tree.focused();
        let b = tree.split(a, Axis::Horizontal, 2).expect("a split");
        assert_invariants(&tree, "split a");
        let c = tree.split(b, Axis::Vertical, 3).expect("a split");
        assert_invariants(&tree, "split b");
        tree.focus(a);
        assert_invariants(&tree, "focus a");
        tree.swap(a, c).expect("a swap");
        assert_invariants(&tree, "swap");
        tree.set_content(a, 4).expect("a replacement");
        assert_invariants(&tree, "set content");
        tree.set_ratio(a, Axis::Horizontal, Ratio::new(300))
            .expect("a ratio");
        assert_invariants(&tree, "set ratio");
        tree.close(c).expect("a close");
        assert_invariants(&tree, "close c");
        tree.focus_back();
        assert_invariants(&tree, "focus back");
        let d = tree.split_focused(Axis::Horizontal, 5).expect("a split");
        assert_invariants(&tree, "split d");
        tree.focus_direction(Direction::Left, Size::new(100.0, 100.0));
        assert_invariants(&tree, "focus direction");
        tree.close(d).expect("a close");
        assert_invariants(&tree, "close d");
        tree.close(b).expect("a close");
        assert_invariants(&tree, "close b");
    }

    #[test]
    fn a_new_tree_has_one_focused_pane() {
        let tree = tree();
        assert_eq!(tree.len(), 1);
        assert_eq!(tree.focused_content(), Some(10));
        assert_eq!(tree.panes().collect::<Vec<_>>(), [tree.focused()]);
        assert_eq!(tree.contents().collect::<Vec<_>>(), [10]);
    }

    #[test]
    fn splitting_puts_the_new_pane_second_and_focuses_it() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        assert_eq!(tree.len(), 2);
        assert_eq!(tree.panes().collect::<Vec<_>>(), [first, second]);
        assert_eq!(tree.contents().collect::<Vec<_>>(), [10, 20]);
        assert_eq!(tree.focused(), second);
        assert_eq!(tree.content(first), Some(10));
        assert_eq!(tree.content(second), Some(20));
        assert_eq!(tree.pane_of(20), Some(second));
    }

    #[test]
    fn a_split_nests_inside_the_pane_it_split() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        let third = tree
            .split(second, Axis::Vertical, 30)
            .expect("a second split");
        assert_eq!(tree.contents().collect::<Vec<_>>(), [10, 20, 30]);
        assert_eq!(tree.focused(), third);
        let rects = tree
            .layout(Size::new(100.0, 100.0))
            .into_iter()
            .map(|placement| (placement.content, placement.rect))
            .collect::<Vec<_>>();
        assert_eq!(rects[0].1.width, 50.0);
        assert_eq!(rects[1].1, Rect::new(50.0, 0.0, 50.0, 50.0));
        assert_eq!(rects[2].1, Rect::new(50.0, 50.0, 50.0, 50.0));
    }

    #[test]
    fn four_panes_is_the_most_a_tree_holds() {
        let mut tree = tree();
        for content in [20, 30, 40] {
            tree.split_focused(Axis::Horizontal, content)
                .expect("a split");
        }
        assert_eq!(tree.len(), MAX_PANES);
        assert_eq!(
            tree.split_focused(Axis::Horizontal, 50),
            Err(PaneError::TooManyPanes)
        );
    }

    #[test]
    fn splitting_an_unknown_pane_fails() {
        let mut tree = tree();
        let unknown = PaneId::new(99);
        assert_eq!(
            tree.split(unknown, Axis::Horizontal, 20),
            Err(PaneError::UnknownPane(unknown))
        );
    }

    #[test]
    fn one_tab_cannot_be_in_two_panes() {
        let mut tree = tree();
        tree.split_focused(Axis::Horizontal, 20).expect("a split");
        assert_eq!(
            tree.split_focused(Axis::Horizontal, 10),
            Err(PaneError::DuplicateContent)
        );
    }

    #[test]
    fn no_safe_api_puts_one_tab_in_two_panes() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        // `set_content` is the only way to change a pane's content, and it refuses
        // a value another pane already holds.
        assert_eq!(
            tree.set_content(second, 10),
            Err(PaneError::DuplicateContent)
        );
        assert_eq!(tree.contents().collect::<Vec<_>>(), [10, 20]);
        let snapshot = tree.snapshot().expect("a snapshot");
        assert_eq!(
            PaneTree::from_snapshot(snapshot)
                .expect("a restore")
                .contents()
                .collect::<Vec<_>>(),
            [10, 20]
        );
    }

    #[test]
    fn closing_a_pane_promotes_its_sibling() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        assert_eq!(tree.close(second), Ok(20));
        assert_eq!(tree.len(), 1);
        assert_eq!(tree.focused(), first);
        assert_eq!(tree.content(first), Some(10));
    }

    #[test]
    fn closing_the_last_pane_is_refused() {
        let mut tree = tree();
        let only = tree.focused();
        assert_eq!(tree.close(only), Err(PaneError::LastPane));
        assert_eq!(tree.len(), 1);
    }

    #[test]
    fn closing_an_unknown_pane_fails() {
        let mut tree = tree();
        tree.split_focused(Axis::Horizontal, 20).expect("a split");
        assert_eq!(
            tree.close(PaneId::new(99)),
            Err(PaneError::UnknownPane(PaneId::new(99)))
        );
    }

    #[test]
    fn closing_three_panes_leaves_the_survivor_focused() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        let third = tree.split(second, Axis::Vertical, 30).expect("a split");
        tree.close(third).expect("close the third");
        tree.close(second).expect("close the second");
        assert_eq!(tree.len(), 1);
        assert_eq!(tree.focused(), first);
    }

    #[test]
    fn closing_the_focused_pane_focuses_the_remaining_pane() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        tree.focus(first);
        tree.close(first).expect("close the focused pane");
        assert_eq!(tree.focused(), second);
    }

    #[test]
    fn swapping_panes_moves_the_focused_tab_with_the_focus() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        tree.focus(first);
        tree.swap(first, second).expect("a swap");
        assert_eq!(tree.content(first), Some(20));
        assert_eq!(tree.content(second), Some(10));
        assert_eq!(tree.focused_content(), Some(10));
    }

    #[test]
    fn setting_a_content_returns_the_old_one_and_refuses_a_duplicate() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        assert_eq!(tree.set_content(first, 11), Ok(10));
        assert_eq!(
            tree.set_content(second, 11),
            Err(PaneError::DuplicateContent)
        );
        assert_eq!(
            tree.set_content(PaneId::new(99), 12),
            Err(PaneError::UnknownPane(PaneId::new(99)))
        );
    }

    #[test]
    fn focus_cycles_in_visual_order_and_wraps() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        let third = tree.split(second, Axis::Vertical, 30).expect("a split");
        tree.focus(first);
        assert_eq!(tree.focus_next(), second);
        assert_eq!(tree.focus_next(), third);
        assert_eq!(tree.focus_next(), first);
        assert_eq!(tree.focus_previous(), third);
    }

    #[test]
    fn focus_direction_picks_the_pane_toward_the_pointer() {
        let mut tree = tree();
        let left = tree.focused();
        let right = tree.split(left, Axis::Horizontal, 20).expect("a split");
        tree.focus(left);
        let size = Size::new(100.0, 100.0);
        assert_eq!(tree.focus_direction(Direction::Right, size), Some(right));
        assert_eq!(tree.focus_direction(Direction::Down, size), None);
        tree.focus(left);
        assert_eq!(tree.focus_direction(Direction::Left, size), None);
    }

    #[test]
    fn focus_direction_in_a_grid_prefers_the_same_row_or_column() {
        let mut tree = tree();
        let top_left = tree.focused();
        let top_right = tree.split(top_left, Axis::Horizontal, 20).expect("a split");
        let bottom_left = tree.split(top_left, Axis::Vertical, 30).expect("a split");
        let size = Size::new(100.0, 100.0);
        tree.focus(top_left);
        assert_eq!(
            tree.focus_direction(Direction::Right, size),
            Some(top_right)
        );
        // Re-focus: Down is judged from the top-left pane, not from top-right, and
        // must prefer the pane below it over the taller diagonal one.
        tree.focus(top_left);
        assert_eq!(
            tree.focus_direction(Direction::Down, size),
            Some(bottom_left)
        );
    }

    #[test]
    fn focus_back_walks_the_history() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        let third = tree.split(second, Axis::Vertical, 30).expect("a split");
        tree.focus(first);
        tree.focus(second);
        assert_eq!(tree.focus_back(), Some(first));
        tree.focus(third);
        assert_eq!(tree.focus_back(), Some(first));
    }

    #[test]
    fn focus_back_skips_a_pane_that_was_closed_and_refocused() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        let third = tree.split(second, Axis::Vertical, 30).expect("a split");
        // The history is [first, second] with third focused.
        tree.close(third).expect("close the focused pane");
        assert_eq!(tree.focused(), second);
        assert_eq!(tree.focus_back(), Some(first));
    }

    #[test]
    fn focus_back_does_not_return_the_pane_a_swap_focused() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        tree.focus(first);
        tree.swap(first, second).expect("a swap");
        assert_eq!(tree.focused(), second);
        assert_eq!(tree.focus_back(), None);
    }

    #[test]
    fn focus_refuses_an_unknown_pane() {
        let mut tree = tree();
        assert!(!tree.focus(PaneId::new(99)));
    }

    #[test]
    fn a_fresh_split_is_half() {
        let mut tree = tree();
        let first = tree.focused();
        tree.split(first, Axis::Horizontal, 20).expect("a split");
        assert_eq!(tree.ratio(first, Axis::Horizontal), Some(Ratio::HALF));
    }

    #[test]
    fn adjusting_a_ratio_moves_the_nearest_split_on_that_axis() {
        let mut tree = tree();
        let first = tree.focused();
        tree.split(first, Axis::Horizontal, 20).expect("a split");
        let moved = tree
            .adjust_ratio(first, Axis::Horizontal, 100)
            .expect("a ratio");
        assert_eq!(moved.permille(), 600);
        let rects = tree.layout(Size::new(1000.0, 100.0));
        assert_close(rects[0].rect, Rect::new(0.0, 0.0, 600.0, 100.0));
        assert_close(rects[1].rect, Rect::new(600.0, 0.0, 400.0, 100.0));
    }

    #[test]
    fn a_ratio_stops_at_the_minimum_and_maximum() {
        let mut tree = tree();
        let first = tree.focused();
        tree.split(first, Axis::Horizontal, 20).expect("a split");
        assert_eq!(
            tree.adjust_ratio(first, Axis::Horizontal, 10_000)
                .expect("a ratio"),
            Ratio::MAX
        );
        assert_eq!(
            tree.adjust_ratio(first, Axis::Horizontal, -10_000)
                .expect("a ratio"),
            Ratio::MIN
        );
    }

    #[test]
    fn a_pane_with_no_split_on_the_axis_has_no_ratio() {
        let mut tree = tree();
        let first = tree.focused();
        tree.split(first, Axis::Horizontal, 20).expect("a split");
        assert_eq!(tree.ratio(first, Axis::Vertical), None);
        assert_eq!(
            tree.adjust_ratio(first, Axis::Vertical, 50),
            Err(PaneError::NoSplitOnAxis)
        );
    }

    #[test]
    fn a_nested_split_adjusts_the_nearest_ancestor_only() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree
            .split(first, Axis::Horizontal, 20)
            .expect("outer split");
        let third = tree
            .split(second, Axis::Horizontal, 30)
            .expect("inner split");
        tree.set_ratio(first, Axis::Horizontal, Ratio::new(300))
            .expect("outer ratio");
        tree.adjust_ratio(third, Axis::Horizontal, 100)
            .expect("inner ratio");
        assert_eq!(tree.ratio(first, Axis::Horizontal), Some(Ratio::new(300)));
        assert_eq!(tree.ratio(third, Axis::Horizontal), Some(Ratio::new(600)));
    }

    #[test]
    fn set_ratio_takes_the_clamped_value() {
        let mut tree = tree();
        let first = tree.focused();
        tree.split(first, Axis::Horizontal, 20).expect("a split");
        tree.set_ratio(first, Axis::Horizontal, Ratio::new(0))
            .expect("a ratio");
        assert_eq!(tree.ratio(first, Axis::Horizontal), Some(Ratio::MIN));
    }

    #[test]
    fn two_panes_layout_side_by_side() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        let placements = tree.layout(Size::new(1000.0, 500.0));
        assert_eq!(placements.len(), 2);
        assert_eq!(placements[0].pane, first);
        assert_eq!(placements[0].rect, Rect::new(0.0, 0.0, 500.0, 500.0));
        assert_eq!(placements[1].pane, second);
        assert_eq!(placements[1].rect, Rect::new(500.0, 0.0, 500.0, 500.0));
    }

    #[test]
    fn a_nested_layout_splits_the_containing_rect() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("outer");
        tree.split(second, Axis::Vertical, 30).expect("inner");
        let placements = tree.layout(Size::new(1000.0, 400.0));
        assert_eq!(placements[1].rect, Rect::new(500.0, 0.0, 500.0, 200.0));
        assert_eq!(placements[2].rect, Rect::new(500.0, 200.0, 500.0, 200.0));
    }

    #[test]
    fn a_point_on_a_divider_belongs_to_the_second_pane() {
        let mut tree = tree();
        tree.split_focused(Axis::Horizontal, 20).expect("a split");
        let size = Size::new(1000.0, 500.0);
        let first = tree.panes().next().expect("a pane");
        let second = tree.panes().nth(1).expect("a pane");
        assert_eq!(tree.pane_at(499.0, 10.0, size), Some(first));
        assert_eq!(tree.pane_at(500.0, 10.0, size), Some(second));
        assert_eq!(tree.pane_at(1000.0, 10.0, size), None);
    }

    #[test]
    fn rect_of_agrees_with_the_layout() {
        let mut tree = tree();
        tree.split_focused(Axis::Vertical, 20).expect("a split");
        let size = Size::new(300.0, 300.0);
        for placement in tree.layout(size) {
            assert_eq!(tree.rect_of(placement.pane, size), Some(placement.rect));
        }
    }
}
