// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The recent searches the address list shows, kept in memory: the profile data service owns
//! the database, this is only the last reply (newest first, at most [`CACHED`]).
//!
//! A reply is dropped when a newer request went out meanwhile (the generation), and the cache
//! is updated at once on a record or a delete so the next keystroke already sees it.

use std::cell::{Cell, RefCell};

use mercury_store::RecentSearch;

/// How many recent searches are kept for the list (the store lists at most 20).
const CACHED: usize = 20;

thread_local! {
    static RECENT: RefCell<Vec<RecentSearch>> = const { RefCell::new(Vec::new()) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Asks the profile data service for the recent searches, keeps them, then runs `then` on the
/// UI thread. With no service the cache is cleared and `then` runs at once.
pub(crate) fn refresh(then: impl FnOnce() + 'static) {
    let generation = GENERATION.with(|generation| {
        let next = generation.get() + 1;
        generation.set(next);
        next
    });
    let Some(data) = crate::profile_data::handle() else {
        RECENT.with(|recent| recent.borrow_mut().clear());
        then();
        return;
    };
    data.recent_searches(String::new(), CACHED as u32, move |result| {
        if GENERATION.with(Cell::get) != generation {
            return;
        }
        match result {
            Ok(list) => RECENT.with(|recent| *recent.borrow_mut() = list),
            Err(error) => log::debug!("no recent searches: {error}"),
        }
        then();
    });
}

/// The recent searches from the last reply, newest first.
pub(crate) fn cached() -> Vec<RecentSearch> {
    RECENT.with(|recent| recent.borrow().clone())
}

/// Drops a term the store deleted (the row is gone from the list already).
pub(crate) fn forget(term: &str) {
    RECENT.with(|recent| {
        recent
            .borrow_mut()
            .retain(|search| !search.term.eq_ignore_ascii_case(term));
    });
}

/// Puts a just-recorded term at the front (one row per term, as the store keys them); the
/// next refresh gets the count and the spelling from the database.
pub(crate) fn remember(term: &str) {
    let term = term.trim();
    if term.is_empty() {
        return;
    }
    RECENT.with(|recent| {
        let mut recent = recent.borrow_mut();
        let index = recent
            .iter()
            .position(|search| search.term.eq_ignore_ascii_case(term));
        let mut entry = match index {
            Some(index) => recent.remove(index),
            None => RecentSearch {
                term: term.to_owned(),
                engine_id: None,
                count: 0,
                last_at_ms: 0,
            },
        };
        entry.term = term.to_owned();
        entry.count += 1;
        recent.insert(0, entry);
        recent.truncate(CACHED);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(name: &str) -> RecentSearch {
        RecentSearch {
            term: name.into(),
            engine_id: None,
            count: 1,
            last_at_ms: 0,
        }
    }

    #[test]
    fn a_recorded_term_moves_to_the_front_once() {
        RECENT.with(|recent| *recent.borrow_mut() = vec![term("ruby"), term("rust")]);

        remember("Rust");
        let list = cached();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].term, "Rust");
        assert_eq!(list[0].count, 2);
        assert_eq!(list[1].term, "ruby");

        remember("   ");
        assert_eq!(cached().len(), 2);
    }

    #[test]
    fn a_deleted_term_is_forgotten_whatever_its_case() {
        RECENT.with(|recent| *recent.borrow_mut() = vec![term("rust book"), term("ruby")]);

        forget("RUST BOOK");
        assert_eq!(cached(), [term("ruby")]);
    }

    #[test]
    fn the_cache_keeps_at_most_the_listed_number() {
        RECENT.with(|recent| recent.borrow_mut().clear());
        for index in 0..(CACHED + 5) {
            remember(&format!("term {index}"));
        }
        assert_eq!(cached().len(), CACHED);
        assert_eq!(cached()[0].term, format!("term {}", CACHED + 4));
    }
}
