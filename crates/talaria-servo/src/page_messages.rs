// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The page lane's landing for the engine's `PageMsg` (`third_party/servo-embedder-traits/mercury/page.rs`).
//!
//! [`handle`] replaces the `Page` arm of `mercury_messages.rs`. Each message is kept where the
//! shell reads it:
//!
//! * `DocumentIdentity`: a registry of `pipeline -> identity`, bounded at [`MAX_REQUESTERS`] and
//!   least recently used first out. [`requester`] reads it.
//! * `MainDocumentResponse`: the tab's last main-document response, reset at the tab's next
//!   main-frame load start ([`main_frame_load_started`]). [`main_document_response`] reads it.
//! * `LoadStopped`: whether the last stop had a pending navigation ([`last_load_stopped`]).
//! * `UnloadPermission`: the answer of an unload question, taken once ([`take_unload_result`]).
//! * `OpenWebViewRequested`: the hints of each opening, consumed once by the new-tab request
//!   ([`take_open_hints`]), bounded at [`MAX_HINTS_PER_TAB`] per opener.
//!
//! The state is per thread: the engine's delegates and the browser run on one thread (the
//! delegates are `Rc`), and a test that runs on its own thread has a state of its own. Nothing is
//! logged with a payload: a `PageMsg`'s `Debug` prints only its variant name.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::Hash;

use servo::{MainDocumentResponse, OpenHints, PageMsg, PipelineId, RequesterInfo};
use talaria_core::TabId;

/// How many requesters are remembered (the least recently used goes first).
pub(crate) const MAX_REQUESTERS: usize = 512;
/// How many tabs the per-tab maps remember.
pub(crate) const MAX_TABS: usize = 256;
/// How many openings one opener can queue.
pub(crate) const MAX_HINTS_PER_TAB: usize = 64;
/// How many unload answers are kept until they are taken.
pub(crate) const MAX_UNLOAD_RESULTS: usize = 64;

/// A map bounded at `max` entries, where the least recently used entry goes first.
struct LruMap<K, V> {
    entries: HashMap<K, (V, u64)>,
    ticks: u64,
    max: usize,
}

impl<K: Copy + Eq + Hash, V> LruMap<K, V> {
    fn new(max: usize) -> Self {
        Self {
            entries: HashMap::new(),
            ticks: 0,
            max,
        }
    }

    fn insert(&mut self, key: K, value: V) {
        self.ticks += 1;
        if !self.entries.contains_key(&key) && self.entries.len() >= self.max {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, touched))| *touched)
                .map(|(key, _)| *key)
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(key, (value, self.ticks));
    }

    fn get(&mut self, key: K) -> Option<&V> {
        self.ticks += 1;
        let ticks = self.ticks;
        let entry = self.entries.get_mut(&key)?;
        entry.1 = ticks;
        Some(&entry.0)
    }

    fn remove(&mut self, key: K) -> Option<V> {
        self.entries.remove(&key).map(|(value, _)| value)
    }
}

struct PageState {
    requesters: LruMap<PipelineId, RequesterInfo>,
    main_responses: LruMap<TabId, MainDocumentResponse>,
    load_stopped: LruMap<TabId, bool>,
    open_hints: LruMap<TabId, VecDeque<OpenHints>>,
    /// The unload answers not taken yet, oldest id first.
    unload_results: BTreeMap<u64, bool>,
}

impl Default for PageState {
    fn default() -> Self {
        Self {
            requesters: LruMap::new(MAX_REQUESTERS),
            main_responses: LruMap::new(MAX_TABS),
            load_stopped: LruMap::new(MAX_TABS),
            open_hints: LruMap::new(MAX_TABS),
            unload_results: BTreeMap::new(),
        }
    }
}

thread_local! {
    static STATE: RefCell<PageState> = RefCell::new(PageState::default());
}

/// The page lane's engine messages. `tab` is the tab of the web view the message concerns, or
/// `None` for a message with no web view.
pub(crate) fn handle(tab: Option<TabId>, message: PageMsg) {
    // The variant name only: `PageMsg`'s Debug never prints a URL, origin or header value.
    log::debug!("page message {message:?} for {tab:?}");
    STATE.with_borrow_mut(|state| match message {
        PageMsg::DocumentIdentity(identity) => {
            state.requesters.insert(identity.pipeline_id, identity);
        }
        PageMsg::MainDocumentResponse(response) => {
            if let Some(tab) = tab {
                state.main_responses.insert(tab, response);
            }
        }
        PageMsg::LoadStopped {
            had_pending_navigation,
        } => {
            if let Some(tab) = tab {
                state.load_stopped.insert(tab, had_pending_navigation);
            }
        }
        PageMsg::UnloadPermission {
            request_id,
            allowed,
        } => {
            if state.unload_results.len() >= MAX_UNLOAD_RESULTS {
                if let Some(oldest) = state.unload_results.keys().next().copied() {
                    state.unload_results.remove(&oldest);
                }
            }
            state.unload_results.insert(request_id, allowed);
        }
        PageMsg::OpenWebViewRequested(hints) => {
            if let Some(tab) = tab {
                let mut queued = state.open_hints.remove(tab).unwrap_or_default();
                if queued.len() >= MAX_HINTS_PER_TAB {
                    queued.pop_front();
                }
                queued.push_back(hints);
                state.open_hints.insert(tab, queued);
            }
        }
    });
}

/// The identity of `pipeline`, if it was announced and not yet forgotten.
pub(crate) fn requester(pipeline: PipelineId) -> Option<RequesterInfo> {
    STATE.with_borrow_mut(|state| state.requesters.get(pipeline).cloned())
}

/// The last main-document response of `tab`.
pub(crate) fn main_document_response(tab: TabId) -> Option<MainDocumentResponse> {
    STATE.with_borrow_mut(|state| state.main_responses.get(tab).cloned())
}

/// A main frame of `tab` starts loading: the old page's response ends.
pub(crate) fn main_frame_load_started(tab: TabId) {
    STATE.with_borrow_mut(|state| {
        state.main_responses.remove(tab);
    });
}

/// Takes the hints of the next opening of `opener`, if one was queued.
pub(crate) fn take_open_hints(opener: TabId) -> Option<OpenHints> {
    STATE.with_borrow_mut(|state| {
        let mut queued = state.open_hints.remove(opener)?;
        let hints = queued.pop_front();
        if !queued.is_empty() {
            state.open_hints.insert(opener, queued);
        }
        hints
    })
}

/// Takes the answer to unload question `request_id`, if it was answered.
pub(crate) fn take_unload_result(request_id: u64) -> Option<bool> {
    STATE.with_borrow_mut(|state| state.unload_results.remove(&request_id))
}

/// Whether the last stop of `tab` had a pending navigation.
pub(crate) fn last_load_stopped(tab: TabId) -> Option<bool> {
    STATE.with_borrow_mut(|state| state.load_stopped.get(tab).copied())
}

#[cfg(test)]
mod tests {
    use servo::{MainDocumentResponse, OpenDisposition, OpenHints, PageMsg, RequesterInfo};

    use super::*;

    /// A requester identity, deserialised like a cross-process message: the ids are namespaced
    /// indices that this crate does not construct itself.
    fn identity(index: u32) -> RequesterInfo {
        // `Index<T>` is `(NonZeroU32, PhantomData<T>)`, so it serialises as `[index, null]`.
        let id = serde_json::json!({ "namespace_id": 9, "index": [index, null] });
        serde_json::from_value(serde_json::json!({
            "pipeline_id": id,
            "browsing_context_id": id.clone(),
            "origin": "https://example.com",
            "top_level_origin": "https://example.com",
            "is_top_level": true,
        }))
        .expect("a requester identity")
    }

    fn tab(n: u64) -> TabId {
        TabId::new(n)
    }

    #[test]
    fn registry_is_lru_and_bounded_at_512() {
        let first = identity(1);
        let first_pipeline = first.pipeline_id;
        handle(Some(tab(1)), PageMsg::DocumentIdentity(first));
        let second = identity(2);
        let second_pipeline = second.pipeline_id;
        handle(Some(tab(1)), PageMsg::DocumentIdentity(second));
        for index in 3..=MAX_REQUESTERS as u32 {
            handle(Some(tab(1)), PageMsg::DocumentIdentity(identity(index)));
        }
        assert_eq!(
            STATE.with_borrow(|state| state.requesters.entries.len()),
            MAX_REQUESTERS
        );
        // Reading the oldest entry makes it the most recent, so the second one goes next.
        assert!(requester(first_pipeline).is_some());
        handle(Some(tab(1)), PageMsg::DocumentIdentity(identity(1_000)));

        assert!(
            requester(first_pipeline).is_some(),
            "the read entry survived"
        );
        assert!(
            requester(second_pipeline).is_none(),
            "the least recently used entry was dropped"
        );
        assert_eq!(
            STATE.with_borrow(|state| state.requesters.entries.len()),
            MAX_REQUESTERS
        );
    }

    #[test]
    fn main_response_resets_at_main_frame_load_start() {
        let tab = tab(3);
        let response = MainDocumentResponse {
            pipeline_id: identity(1).pipeline_id,
            url: "https://example.com/".to_owned(),
            status: 404,
            status_text: "Not Found".to_owned(),
            content_type: None,
            headers: Vec::new(),
        };
        handle(Some(tab), PageMsg::MainDocumentResponse(response));
        assert!(main_document_response(tab).is_some());
        main_frame_load_started(tab);
        assert!(main_document_response(tab).is_none());
    }

    #[test]
    fn hints_are_consumed_once_and_bounded_at_64_per_tab() {
        let tab = tab(4);
        for _ in 0..MAX_HINTS_PER_TAB + 1 {
            handle(
                Some(tab),
                PageMsg::OpenWebViewRequested(OpenHints {
                    user_activation: true,
                    disposition: OpenDisposition::ForegroundTab,
                    features: None,
                }),
            );
        }
        let mut taken = 0;
        while take_open_hints(tab).is_some() {
            taken += 1;
        }
        assert_eq!(taken, MAX_HINTS_PER_TAB);
        assert!(take_open_hints(tab).is_none());
    }

    #[test]
    fn unload_result_is_taken_once() {
        handle(
            Some(tab(5)),
            PageMsg::UnloadPermission {
                request_id: 7,
                allowed: false,
            },
        );
        assert_eq!(take_unload_result(7), Some(false));
        assert_eq!(take_unload_result(7), None);
    }

    #[test]
    fn page_msg_is_not_logged_with_payload() {
        let message = PageMsg::MainDocumentResponse(MainDocumentResponse {
            pipeline_id: identity(1).pipeline_id,
            url: "https://secret.example/private?token=hunter2".to_owned(),
            status: 200,
            status_text: "OK".to_owned(),
            content_type: None,
            headers: vec![("set-cookie".to_owned(), "a=b".to_owned())],
        });
        let printed = format!("{message:?}");
        assert_eq!(printed, "MainDocumentResponse");
        assert!(!printed.contains("secret") && !printed.contains("hunter2"));
    }
}
