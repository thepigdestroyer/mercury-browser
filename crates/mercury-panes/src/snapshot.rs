// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The plain form of a pane tree that the session stores.

use crate::geometry::Axis;
use crate::ratio::Ratio;

/// One node of a saved pane layout: a leaf holding a pane's content, or a split.
#[derive(Clone, Debug, PartialEq)]
pub enum PaneNodeSnapshot<P> {
    Leaf(P),
    Split {
        axis: Axis,
        ratio: Ratio,
        first: Box<PaneNodeSnapshot<P>>,
        second: Box<PaneNodeSnapshot<P>>,
    },
}

/// A whole pane tree as plain data: the layout and the focused content.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneTreeSnapshot<P> {
    pub root: PaneNodeSnapshot<P>,
    pub focused: P,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Rect, Size};
    use crate::tree::{PaneError, PaneTree};

    fn tree() -> PaneTree<u32> {
        PaneTree::new(10)
    }

    #[test]
    fn a_tree_round_trips_through_its_snapshot() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        tree.split(second, Axis::Vertical, 30).expect("a split");
        tree.set_ratio(first, Axis::Horizontal, Ratio::new(350))
            .expect("a ratio");
        let snapshot = tree.snapshot().expect("a snapshot");
        let restored = PaneTree::from_snapshot(snapshot).expect("a restored tree");
        assert_eq!(
            restored.contents().collect::<Vec<_>>(),
            tree.contents().collect::<Vec<_>>()
        );
        assert_eq!(restored.focused_content(), tree.focused_content());
        let size = Size::new(800.0, 600.0);
        assert_eq!(restored.layout(size), tree.layout(size));
    }

    #[test]
    fn a_single_leaf_snapshot_restores_one_pane() {
        let mut tree = tree();
        let snapshot = tree.snapshot().expect("a snapshot");
        tree.split_focused(Axis::Horizontal, 20).expect("a split");
        let restored = PaneTree::from_snapshot(snapshot).expect("a restored tree");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored.focused_content(), Some(10));
    }

    #[test]
    fn a_snapshot_with_a_duplicate_tab_is_refused() {
        let snapshot = PaneTreeSnapshot {
            root: PaneNodeSnapshot::Split {
                axis: Axis::Horizontal,
                ratio: Ratio::HALF,
                first: Box::new(PaneNodeSnapshot::Leaf(10)),
                second: Box::new(PaneNodeSnapshot::Leaf(10)),
            },
            focused: 10,
        };
        assert_eq!(
            PaneTree::from_snapshot(snapshot),
            Err(PaneError::DuplicateContent)
        );
    }

    #[test]
    fn a_snapshot_with_too_many_leaves_is_refused() {
        let mut tree = tree();
        for content in [20, 30, 40] {
            tree.split_focused(Axis::Horizontal, content)
                .expect("a split");
        }
        let mut snapshot = tree.snapshot().expect("a snapshot");
        snapshot.root = PaneNodeSnapshot::Split {
            axis: Axis::Horizontal,
            ratio: Ratio::HALF,
            first: Box::new(snapshot.root),
            second: Box::new(PaneNodeSnapshot::Leaf(50)),
        };
        assert_eq!(
            PaneTree::from_snapshot(snapshot),
            Err(PaneError::TooManyPanes)
        );
    }

    #[test]
    fn a_snapshot_whose_focused_tab_is_gone_is_refused() {
        let snapshot = PaneTreeSnapshot {
            root: PaneNodeSnapshot::Leaf(10),
            focused: 20,
        };
        assert_eq!(
            PaneTree::from_snapshot(snapshot),
            Err(PaneError::UnknownContent)
        );
    }

    #[test]
    fn a_restored_layout_keeps_its_rectangles() {
        let mut tree = tree();
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        tree.split(second, Axis::Vertical, 30).expect("a split");
        let snapshot = tree.snapshot().expect("a snapshot");
        let restored = PaneTree::from_snapshot(snapshot).expect("a restored tree");
        assert_eq!(
            restored.rect_of(second, Size::new(100.0, 100.0)),
            Some(Rect::new(50.0, 0.0, 50.0, 50.0))
        );
    }
}
