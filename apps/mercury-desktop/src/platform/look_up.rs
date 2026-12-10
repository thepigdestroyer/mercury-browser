// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Look Up (MD41): the dictionary popover for the selected text.
//!
//! The selection comes from the PDF viewer when one is in front (its text is there already),
//! else from the page: a `ReadSelection` command goes to the engine and the answer is polled
//! for at most [`ANSWER_TIMEOUT`]. The text is trimmed and collapsed, and only 1 to
//! [`MAX_LOOK_UP_CHARS`] characters are looked up.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use mercury_ui::MainWindow;
use slint::ComponentHandle;
use talaria_core::BrowserController;

/// How often the shell checks for the page's answer.
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// How long the page has to answer, in polls of [`POLL_INTERVAL`] (2 s).
pub(crate) const POLL_ATTEMPTS: u32 = 40;
/// Longest text looked up, in characters.
pub(crate) const MAX_LOOK_UP_CHARS: usize = 250;

/// The text to look up for a selection, or `None` if there is nothing sensible to look up.
pub(crate) fn look_up_text(selection: &str) -> Option<String> {
    let collapsed = selection.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() || collapsed.chars().count() > MAX_LOOK_UP_CHARS {
        return None;
    }
    Some(collapsed)
}

pub(crate) trait Dictionary {
    /// True if the popover was shown.
    fn show(&self, text: &str) -> bool;
}

#[derive(Default)]
pub(crate) struct RecordingDictionary {
    pub(crate) shown: RefCell<Vec<String>>,
}

impl Dictionary for RecordingDictionary {
    fn show(&self, text: &str) -> bool {
        self.shown.borrow_mut().push(text.to_owned());
        false
    }
}

/// Where a selection can come from: the PDF viewer in front, or the page.
pub(crate) struct SelectionSource {
    /// The PDF viewer's selection, when a PDF is in front.
    pub(crate) pdf: Box<dyn Fn() -> Option<String>>,
    /// The page's selection, by request id (`take_selection_read` until it answers).
    pub(crate) page: Box<dyn Fn(u64) -> Option<Option<String>>>,
    /// Asks the page for its selection; returns the request id.
    pub(crate) request: Box<dyn FnMut() -> u64>,
}

/// The first selection available: the PDF's if it has one, else the page's.
pub(crate) fn first_selection(source: &mut SelectionSource) -> Selection {
    if let Some(text) = (source.pdf)() {
        return Selection::Ready(Some(text));
    }
    Selection::Waiting((source.request)())
}

/// What `first_selection` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    /// The PDF's selection (or nothing to wait for).
    Ready(Option<String>),
    /// The page was asked; poll for its answer to this request.
    Waiting(u64),
}

/// The page's answer to `request_id`, polled `attempts` times with `poll` (the caller waits
/// between the calls). `None` when it does not answer in time. The window polls with a Slint
/// timer (`poll_later`); this synchronous form is what its tests drive.
#[cfg(test)]
pub(crate) fn poll_selection(
    take: impl Fn(u64) -> Option<Option<String>>,
    request_id: u64,
    attempts: u32,
) -> Option<String> {
    for _ in 0..attempts {
        if let Some(answer) = take(request_id) {
            return answer;
        }
    }
    None
}

/// Looks up the selection of the PDF viewer or of the page.
pub(crate) fn look_up_selection(
    window: &MainWindow,
    controller: Rc<RefCell<BrowserController>>,
    dictionary: Rc<dyn Dictionary>,
) {
    let pdf_in_front = crate::pdf::keyboard_is_in_viewer();
    let mut source = SelectionSource {
        pdf: Box::new(move || {
            if pdf_in_front {
                crate::pdf::selected_text_for_look_up()
            } else {
                None
            }
        }),
        page: {
            let controller = controller.clone();
            Box::new(move |request_id| {
                controller
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut controller| controller.take_selection_read(request_id))
            })
        },
        request: Box::new(move || {
            controller
                .try_borrow_mut()
                .map_or(0, |mut controller| controller.request_selection())
        }),
    };
    match first_selection(&mut source) {
        Selection::Ready(text) => show(window, text.as_deref(), &dictionary),
        Selection::Waiting(request_id) => {
            poll_later(window, source, request_id, POLL_ATTEMPTS, dictionary)
        }
    }
}

/// Polls once, then again with a timer until the answer arrives or the attempts run out.
fn poll_later(
    window: &MainWindow,
    source: SelectionSource,
    request_id: u64,
    attempts: u32,
    dictionary: Rc<dyn Dictionary>,
) {
    if attempts == 0 {
        log::debug!("look up: the page did not answer in time");
        return;
    }
    if let Some(answer) = (source.page)(request_id) {
        show(window, answer.as_deref(), &dictionary);
        return;
    }
    let weak = window.as_weak();
    let mut next = Some(source);
    // slint-callback: unguarded (only polls the controller; no Slint property is read)
    slint::Timer::single_shot(POLL_INTERVAL, move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if let Some(source) = next.take() {
            poll_later(&window, source, request_id, attempts - 1, dictionary);
        }
    });
}

fn show(_window: &MainWindow, selection: Option<&str>, dictionary: &Rc<dyn Dictionary>) {
    let Some(text) = selection.and_then(look_up_text) else {
        return;
    };
    dictionary.show(&text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_trimmed_and_collapsed() {
        assert_eq!(look_up_text("  word \n"), Some("word".to_owned()));
        assert_eq!(look_up_text("two\n\n words"), Some("two words".to_owned()));
        assert_eq!(look_up_text(""), None);
        assert_eq!(look_up_text("  \t\n"), None);
    }

    #[test]
    fn the_text_is_limited_to_250_characters() {
        assert!(look_up_text(&"a".repeat(250)).is_some());
        assert_eq!(look_up_text(&"a".repeat(251)), None);
        // Characters, not bytes: 250 combining sequences are 250 chars.
        let combining = "e\u{301}".repeat(125);
        assert_eq!(combining.chars().count(), 250);
        assert!(look_up_text(&combining).is_some());
        // An RTL word survives unchanged.
        assert_eq!(look_up_text("שלום"), Some("שלום".to_owned()));
    }

    #[test]
    fn a_pdf_selection_wins_over_the_page() {
        let mut source = SelectionSource {
            pdf: Box::new(|| Some("a".to_owned())),
            page: Box::new(|_| Some(Some("b".to_owned()))),
            request: Box::new(|| 1),
        };
        assert_eq!(
            first_selection(&mut source),
            Selection::Ready(Some("a".to_owned()))
        );
    }

    #[test]
    fn without_a_pdf_selection_the_page_is_asked() {
        let mut source = SelectionSource {
            pdf: Box::new(|| None),
            page: Box::new(|_| None),
            request: Box::new(|| 7),
        };
        assert_eq!(first_selection(&mut source), Selection::Waiting(7));
    }

    #[test]
    fn the_page_selection_is_read_after_the_answer_arrives() {
        let mut controller = BrowserController::default();
        let tab = controller.active_tab_id();
        let request = controller.request_selection();
        assert_eq!(controller.take_selection_read(request), None);
        controller.handle_event(
            tab,
            talaria_core::BrowserEvent::SelectionRead {
                request_id: request,
                text: Some("w".to_owned()),
            },
        );
        assert_eq!(
            controller.take_selection_read(request),
            Some(Some("w".to_owned()))
        );
        assert_eq!(controller.take_selection_read(request), None);
    }

    #[test]
    fn a_timeout_shows_nothing() {
        let answers = RefCell::new(Vec::new());
        let polled = poll_selection(
            |id| {
                answers
                    .borrow_mut()
                    .pop()
                    .map(|_: String| Some(id.to_string()))
            },
            3,
            5,
        );
        assert_eq!(polled, None);
        assert_eq!(answers.borrow().len(), 0);
    }
}
