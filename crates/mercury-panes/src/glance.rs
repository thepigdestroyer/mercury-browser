// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Glance: a link preview floating over the page, one at a time.

use crate::geometry::Axis;
use crate::tree::{PaneError, PaneId, PaneTree};

/// The open preview: what it shows and the pane it was opened from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlancePane<P> {
    content: P,
    from: PaneId,
}

impl<P: Copy> GlancePane<P> {
    pub fn content(&self) -> P {
        self.content
    }

    pub fn from(&self) -> PaneId {
        self.from
    }
}

/// At most one glance at a time. It is not a tab: it is never in the strip or the
/// session, and expanding or splitting it is what turns it into one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glance<P> {
    opened: Option<GlancePane<P>>,
}

impl<P> Default for Glance<P> {
    fn default() -> Self {
        Self { opened: None }
    }
}

impl<P: Copy> Glance<P> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.opened.is_some()
    }

    pub fn opened(&self) -> Option<GlancePane<P>> {
        self.opened
    }

    /// Opens a preview over `from`, replacing any open one; returns what it replaced.
    pub fn open(&mut self, from: PaneId, content: P) -> Option<P> {
        let previous = self.opened.map(|opened| opened.content);
        self.opened = Some(GlancePane { content, from });
        previous
    }

    pub fn close(&mut self) -> Option<P> {
        self.opened.take().map(|opened| opened.content)
    }

    /// Closes the glance when the pane it came from is gone, so it never outlives
    /// its origin; `true` if it closed. The app calls this when it closes a pane.
    pub fn pane_closed(&mut self, pane: PaneId) -> bool {
        match self.opened {
            Some(opened) if opened.from == pane => {
                self.opened = None;
                true
            }
            _ => false,
        }
    }

    /// Expand: takes the preview's content out, to make it a tab.
    pub fn take(&mut self) -> Option<P> {
        self.close()
    }
}

impl<P: Copy + Eq> Glance<P> {
    /// Open in split: inserts the preview beside the pane it came from, closing the
    /// glance only on success.
    pub fn split_into(&mut self, tree: &mut PaneTree<P>, axis: Axis) -> Result<PaneId, PaneError> {
        let Some(opened) = self.opened else {
            return Err(PaneError::NoGlance);
        };
        let pane = tree.split(opened.from, axis, opened.content)?;
        self.opened = None;
        Ok(pane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glance_opens_over_the_pane_it_came_from() {
        let mut glance = Glance::new();
        let pane = PaneTree::new(10).focused();
        assert_eq!(glance.open(pane, 20), None);
        let opened = glance.opened().expect("an open glance");
        assert_eq!(opened.content(), 20);
        assert_eq!(opened.from(), pane);
        assert!(glance.is_open());
    }

    #[test]
    fn opening_another_link_replaces_the_glance() {
        let mut glance = Glance::new();
        let pane = PaneTree::new(10).focused();
        glance.open(pane, 20);
        assert_eq!(glance.open(pane, 30), Some(20));
        assert_eq!(glance.opened().map(|opened| opened.content()), Some(30));
    }

    #[test]
    fn closing_and_taking_return_the_content() {
        let mut glance = Glance::new();
        let pane = PaneTree::new(10).focused();
        glance.open(pane, 20);
        assert_eq!(glance.close(), Some(20));
        assert!(!glance.is_open());
        glance.open(pane, 30);
        assert_eq!(glance.take(), Some(30));
        assert!(!glance.is_open());
    }

    #[test]
    fn splitting_the_glance_inserts_it_beside_its_pane() {
        let mut tree = PaneTree::new(10);
        let first = tree.focused();
        let second = tree.split(first, Axis::Vertical, 20).expect("a split");
        let mut glance = Glance::new();
        glance.open(first, 30);
        let pane = glance
            .split_into(&mut tree, Axis::Horizontal)
            .expect("the split");
        assert_eq!(tree.len(), 3);
        assert_eq!(tree.content(pane), Some(30));
        assert!(tree.contains(first));
        assert!(tree.contains(second));
        assert!(!glance.is_open());
    }

    #[test]
    fn splitting_a_closed_glance_is_an_error() {
        let mut tree = PaneTree::new(10);
        let mut glance = Glance::new();
        assert_eq!(
            glance.split_into(&mut tree, Axis::Horizontal),
            Err(PaneError::NoGlance)
        );
    }

    #[test]
    fn splitting_a_glance_whose_origin_was_closed_is_an_error_and_keeps_it() {
        let mut tree = PaneTree::new(10);
        let first = tree.focused();
        tree.split(first, Axis::Horizontal, 20).expect("a split");
        let mut glance = Glance::new();
        glance.open(first, 30);
        tree.close(first).expect("close the origin");
        assert_eq!(
            glance.split_into(&mut tree, Axis::Horizontal),
            Err(PaneError::UnknownPane(first))
        );
        assert!(glance.is_open());
    }

    #[test]
    fn closing_the_glance_s_origin_pane_closes_the_glance() {
        let mut tree = PaneTree::new(10);
        let first = tree.focused();
        tree.split(first, Axis::Horizontal, 20).expect("a split");
        let mut glance = Glance::new();
        glance.open(first, 30);
        tree.close(first).expect("close the origin");
        assert!(glance.pane_closed(first));
        assert!(!glance.is_open());
        assert_eq!(
            glance.split_into(&mut tree, Axis::Horizontal),
            Err(PaneError::NoGlance)
        );
    }

    #[test]
    fn closing_another_pane_keeps_the_glance() {
        let mut tree = PaneTree::new(10);
        let first = tree.focused();
        let second = tree.split(first, Axis::Horizontal, 20).expect("a split");
        let mut glance = Glance::new();
        glance.open(first, 30);
        tree.close(second).expect("close another pane");
        assert!(!glance.pane_closed(second));
        assert!(glance.is_open());
    }

    #[test]
    fn splitting_a_full_tree_keeps_the_glance_open() {
        let mut tree = PaneTree::new(10);
        for content in [20, 30, 40] {
            tree.split_focused(Axis::Horizontal, content)
                .expect("a split");
        }
        let pane = tree.focused();
        let mut glance = Glance::new();
        glance.open(pane, 50);
        assert_eq!(
            glance.split_into(&mut tree, Axis::Horizontal),
            Err(PaneError::TooManyPanes)
        );
        assert!(glance.is_open());
    }
}
