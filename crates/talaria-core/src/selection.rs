// SPDX-License-Identifier: MPL-2.0
//! Page selection reads for Look Up: the answers the page gives, kept until the shell takes
//! them. One read is asked for at a time; an answer is kept for its own request only, at most
//! [`KEPT_ANSWERS`] answers (the oldest dropped).

use std::collections::VecDeque;

use crate::TabId;

/// How many answers are kept.
pub const KEPT_ANSWERS: usize = 8;

#[derive(Debug, Default)]
pub(crate) struct SelectionReads {
    next_request_id: u64,
    /// Reads whose command was queued, oldest first: the request id and its tab.
    awaited: VecDeque<(u64, TabId)>,
    /// Answers not taken yet, oldest first: the request id, its tab and the text.
    answers: VecDeque<(u64, TabId, Option<String>)>,
}

impl SelectionReads {
    /// A new request id for `tab`, with its read awaited.
    pub(crate) fn request(&mut self, tab: TabId) -> u64 {
        self.next_request_id += 1;
        if self.awaited.len() == KEPT_ANSWERS {
            self.awaited.pop_front();
        }
        self.awaited.push_back((self.next_request_id, tab));
        self.next_request_id
    }

    /// Keeps the answer to a read that is still awaited.
    pub(crate) fn apply(&mut self, tab: TabId, request_id: u64, text: Option<String>) {
        let Some(index) = self
            .awaited
            .iter()
            .position(|pair| *pair == (request_id, tab))
        else {
            return;
        };
        self.awaited.remove(index);
        if self.answers.len() == KEPT_ANSWERS {
            self.answers.pop_front();
        }
        self.answers.push_back((request_id, tab, text));
    }

    /// The answer to `request_id`, once.
    pub(crate) fn take(&mut self, request_id: u64) -> Option<Option<String>> {
        let index = self
            .answers
            .iter()
            .position(|(id, _, _)| *id == request_id)?;
        self.answers.remove(index).map(|(_, _, text)| text)
    }

    /// The tab closed: its reads and answers are dropped (another tab's are kept).
    pub(crate) fn forget(&mut self, tab: TabId) {
        self.awaited.retain(|(_, read_tab)| *read_tab != tab);
        self.answers.retain(|(_, read_tab, _)| *read_tab != tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> TabId {
        TabId::new(1)
    }

    #[test]
    fn request_ids_increase() {
        let mut reads = SelectionReads::default();
        let first = reads.request(tab());
        let second = reads.request(tab());
        assert_eq!(second, first + 1);
    }

    #[test]
    fn an_answer_is_kept_until_taken_once() {
        let mut reads = SelectionReads::default();
        let id = reads.request(tab());
        assert_eq!(reads.take(id), None, "no answer yet");
        reads.apply(tab(), id, Some("word".to_owned()));
        assert_eq!(reads.take(id), Some(Some("word".to_owned())));
        assert_eq!(reads.take(id), None, "taken once");
    }

    #[test]
    fn an_answer_for_another_request_id_is_ignored_by_take() {
        let mut reads = SelectionReads::default();
        let first = reads.request(tab());
        let second = reads.request(tab());
        reads.apply(tab(), first, Some("one".to_owned()));
        assert_eq!(reads.take(second), None);
        assert_eq!(reads.take(first), Some(Some("one".to_owned())));
    }

    #[test]
    fn an_answer_nobody_asked_for_is_dropped() {
        let mut reads = SelectionReads::default();
        reads.apply(tab(), 99, Some("late".to_owned()));
        assert_eq!(reads.take(99), None);
    }

    #[test]
    fn at_most_eight_answers_are_kept_oldest_dropped() {
        let mut reads = SelectionReads::default();
        let ids = (0..10).map(|_| reads.request(tab())).collect::<Vec<_>>();
        for id in &ids {
            reads.apply(tab(), *id, Some(format!("answer {id}")));
        }
        assert_eq!(reads.take(ids[0]), None);
        assert_eq!(reads.take(ids[1]), None);
        for id in &ids[2..] {
            assert_eq!(reads.take(*id), Some(Some(format!("answer {id}"))));
        }
    }

    #[test]
    fn a_closed_tabs_answer_is_dropped() {
        let mut reads = SelectionReads::default();
        let id = reads.request(tab());
        reads.forget(tab());
        reads.apply(tab(), id, Some("gone".to_owned()));
        assert_eq!(reads.take(id), None);
    }

    #[test]
    fn another_tabs_answer_survives_a_close() {
        let mut reads = SelectionReads::default();
        let closed = reads.request(TabId::new(1));
        let kept = reads.request(TabId::new(2));
        reads.forget(TabId::new(1));
        reads.apply(TabId::new(1), closed, Some("gone".to_owned()));
        reads.apply(TabId::new(2), kept, Some("here".to_owned()));
        assert_eq!(reads.take(closed), None);
        assert_eq!(reads.take(kept), Some(Some("here".to_owned())));
    }
}
