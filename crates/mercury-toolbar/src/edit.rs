// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The customise-mode edit of a toolbar layout, with undo.

use crate::item::ToolbarItem;
use crate::layout::{ToolbarEditError, ToolbarLayout, ToolbarRegion};

/// The most earlier states a customise session remembers for undo.
pub const MAX_UNDO: usize = 100;

/// A layout being edited in customise mode, with undo back to the state it opened on.
///
/// Every successful change is one undo step; a refused change is none. The stack keeps the
/// newest [`MAX_UNDO`] states, so a long session cannot grow without bound.
#[derive(Clone, Debug)]
pub struct CustomiseSession {
    current: ToolbarLayout,
    undo: Vec<ToolbarLayout>,
}

impl CustomiseSession {
    /// Starts a session on the layout customise mode opened with.
    pub fn new(opening: ToolbarLayout) -> Self {
        Self {
            current: opening,
            undo: Vec::new(),
        }
    }

    /// The layout as edited so far.
    pub fn layout(&self) -> &ToolbarLayout {
        &self.current
    }

    /// See [`ToolbarLayout::place`].
    pub fn place(
        &mut self,
        item: ToolbarItem,
        region: ToolbarRegion,
        index: usize,
    ) -> Result<(), ToolbarEditError> {
        self.change(|layout| layout.place(item, region, index))
    }

    /// See [`ToolbarLayout::remove`].
    pub fn remove(&mut self, item: ToolbarItem) -> Result<(), ToolbarEditError> {
        self.change(|layout| layout.remove(item))
    }

    /// Restores the default layout; one undo step when it changes anything.
    pub fn reset(&mut self) {
        let before = self.current.clone();
        self.current.reset();
        self.record(before);
    }

    /// Whether there is a change to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Steps back one change; `false` when there is none.
    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(layout) => {
                self.current = layout;
                true
            }
            None => false,
        }
    }

    /// Ends the session, keeping the edited layout.
    pub fn done(self) -> ToolbarLayout {
        self.current
    }

    fn change(
        &mut self,
        edit: impl FnOnce(&mut ToolbarLayout) -> Result<(), ToolbarEditError>,
    ) -> Result<(), ToolbarEditError> {
        let before = self.current.clone();
        edit(&mut self.current)?;
        self.record(before);
        Ok(())
    }

    fn record(&mut self, before: ToolbarLayout) {
        if self.current == before {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }
}
