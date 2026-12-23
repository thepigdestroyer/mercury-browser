// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The print lane's side of the engine messages: the requests to print that pages (and the
//! browser) have made, waiting for the browser to act on them.
//!
//! The router (`mercury_messages.rs`) hands the lane's `PrintMsg` to [`handle`], which queues a
//! [`PrintRequest`]. The desktop drains the queue with [`take`] on its own schedule, so nothing
//! here opens a dialog or prints. The queue is bounded: a page that asks in a loop cannot fill
//! memory, and its old script requests are dropped first. When only user requests wait, the
//! oldest one is dropped (the newest request is the one the user means).
//!
//! Nothing here logs a payload.

use std::collections::VecDeque;
use std::sync::Mutex;

use servo::PrintMsg;
use talaria_core::TabId;

/// The most requests that wait at once.
const MAX_PENDING: usize = 8;

/// A request to print a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrintRequest {
    pub tab: TabId,
    pub initiated_by_script: bool,
}

static QUEUE: Mutex<VecDeque<PrintRequest>> = Mutex::new(VecDeque::new());

/// Handles one print lane message for `tab`. A message with no tab names no page, so it is dropped.
pub(crate) fn handle(tab: Option<TabId>, message: PrintMsg) {
    let PrintMsg::Requested {
        initiated_by_script,
    } = message;
    match tab {
        Some(tab) => push(PrintRequest {
            tab,
            initiated_by_script,
        }),
        None => log::debug!("a print request named no tab; dropped"),
    }
}

/// Queues a request. When the queue is full, the oldest script request goes; if there is none,
/// the oldest request goes.
pub fn push(request: PrintRequest) {
    let mut queue = QUEUE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if queue.len() >= MAX_PENDING {
        let oldest_script = queue.iter().position(|pending| pending.initiated_by_script);
        match oldest_script {
            Some(index) => {
                queue.remove(index);
            }
            None => {
                queue.pop_front();
            }
        }
    }
    queue.push_back(request);
}

/// Takes every waiting request, oldest first, and empties the queue.
pub fn take() -> Vec<PrintRequest> {
    let mut queue = QUEUE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    queue.drain(..).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The queue is one static, so the tests share it: each takes what it pushed and holds this
    /// lock for its whole run.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn request(tab: u64, initiated_by_script: bool) -> PrintRequest {
        PrintRequest {
            tab: TabId::new(tab),
            initiated_by_script,
        }
    }

    #[test]
    fn push_then_take_returns_in_order_and_empties() {
        let _serial = SERIAL.lock().unwrap();
        take();
        push(request(1, true));
        push(request(2, false));
        assert_eq!(take(), vec![request(1, true), request(2, false)]);
        assert!(take().is_empty());
    }

    #[test]
    fn the_queue_is_bounded() {
        let _serial = SERIAL.lock().unwrap();
        take();
        for tab in 0..(MAX_PENDING as u64 * 2) {
            push(request(tab, true));
        }
        let waiting = take();
        assert_eq!(waiting.len(), MAX_PENDING);
        assert!(!waiting.contains(&request(0, true)));
        assert_eq!(
            waiting.last(),
            Some(&request(MAX_PENDING as u64 * 2 - 1, true))
        );
    }

    #[test]
    fn older_script_requests_are_dropped_first() {
        let _serial = SERIAL.lock().unwrap();
        take();
        push(request(100, false));
        for tab in 0..MAX_PENDING as u64 {
            push(request(tab, true));
        }
        let waiting = take();
        assert_eq!(waiting.len(), MAX_PENDING);
        assert_eq!(waiting.first(), Some(&request(100, false)));
        assert!(!waiting.contains(&request(0, true)));
    }

    #[test]
    fn a_full_queue_of_user_requests_drops_the_oldest() {
        let _serial = SERIAL.lock().unwrap();
        take();
        for tab in 0..MAX_PENDING as u64 {
            push(request(tab, false));
        }
        push(request(99, false));
        let waiting = take();
        assert_eq!(waiting.len(), MAX_PENDING);
        assert_eq!(waiting.first(), Some(&request(1, false)));
    }

    #[test]
    fn handle_routes_a_print_message_for_a_tab() {
        let _serial = SERIAL.lock().unwrap();
        take();
        handle(
            Some(TabId::new(5)),
            PrintMsg::Requested {
                initiated_by_script: true,
            },
        );
        assert_eq!(take(), vec![request(5, true)]);
    }

    #[test]
    fn a_message_with_no_tab_is_dropped() {
        let _serial = SERIAL.lock().unwrap();
        take();
        handle(
            None,
            PrintMsg::Requested {
                initiated_by_script: true,
            },
        );
        assert!(take().is_empty());
    }
}
