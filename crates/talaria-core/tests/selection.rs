// SPDX-License-Identifier: MPL-2.0
//! Look Up's selection read (macos-1): the command the controller queues, and taking the
//! page's answer once.

use talaria_core::{BrowserCommand, BrowserController, BrowserEvent, TabCommand};

fn drain(controller: &mut BrowserController) -> Vec<BrowserCommand> {
    std::iter::from_fn(|| controller.next_command())
        .map(TabCommand::into_command)
        .collect()
}

/// A controller whose active tab accepts commands (the tab is engine-ready after an event).
fn ready_controller() -> BrowserController {
    let mut controller = BrowserController::default();
    let tab = controller.active_tab_id();
    controller.handle_event(
        tab,
        BrowserEvent::AddressChanged {
            url: "https://a.test/".to_owned(),
        },
    );
    drain(&mut controller);
    controller
}

#[test]
fn request_selection_queues_one_command_for_the_active_tab() {
    let mut controller = ready_controller();
    let first = controller.request_selection();
    let second = controller.request_selection();

    assert!(second > first);
    assert_eq!(
        drain(&mut controller),
        vec![
            BrowserCommand::ReadSelection { request_id: first },
            BrowserCommand::ReadSelection { request_id: second },
        ]
    );
}

#[test]
fn an_answer_is_kept_until_taken_once() {
    let mut controller = ready_controller();
    let tab = controller.active_tab_id();
    let request = controller.request_selection();
    assert_eq!(controller.take_selection_read(request), None);

    controller.handle_event(
        tab,
        BrowserEvent::SelectionRead {
            request_id: request,
            text: Some("word".to_owned()),
        },
    );

    assert_eq!(
        controller.take_selection_read(request),
        Some(Some("word".to_owned()))
    );
    assert_eq!(controller.take_selection_read(request), None);
}

#[test]
fn an_answer_for_another_request_id_is_ignored_by_take() {
    let mut controller = ready_controller();
    let tab = controller.active_tab_id();
    let first = controller.request_selection();
    let second = controller.request_selection();
    controller.handle_event(
        tab,
        BrowserEvent::SelectionRead {
            request_id: first,
            text: Some("one".to_owned()),
        },
    );

    assert_eq!(controller.take_selection_read(second), None);
    assert_eq!(
        controller.take_selection_read(first),
        Some(Some("one".to_owned()))
    );
}

#[test]
fn at_most_eight_answers_are_kept_oldest_dropped() {
    let mut controller = ready_controller();
    let tab = controller.active_tab_id();
    let requests = (0..10)
        .map(|_| controller.request_selection())
        .collect::<Vec<_>>();
    for request in &requests {
        controller.handle_event(
            tab,
            BrowserEvent::SelectionRead {
                request_id: *request,
                text: Some(format!("answer {request}")),
            },
        );
    }

    assert_eq!(controller.take_selection_read(requests[0]), None);
    assert_eq!(controller.take_selection_read(requests[1]), None);
    for request in &requests[2..] {
        assert_eq!(
            controller.take_selection_read(*request),
            Some(Some(format!("answer {request}")))
        );
    }
}

#[test]
fn a_lookup_accepts_one_answer_only_from_the_requesting_tab() {
    let mut controller = ready_controller();
    let requester = controller.active_tab_id();
    let request_id = controller.request_selection();
    let other = controller.open_tab();
    let answer = |text: &str| BrowserEvent::SelectionRead {
        request_id,
        text: Some(text.into()),
    };
    controller.handle_event(other, answer("other tab"));
    assert_eq!(controller.take_selection_read(request_id), None);
    controller.handle_event(
        requester,
        BrowserEvent::MenuSelectionRead {
            request_id,
            text: Some("menu".into()),
        },
    );
    assert_eq!(controller.take_selection_read(request_id), None);
    controller.handle_event(requester, answer("selected"));
    controller.handle_event(requester, answer("late"));
    assert_eq!(
        controller.take_selection_read(request_id),
        Some(Some("selected".into()))
    );
    assert_eq!(controller.take_selection_read(request_id), None);
}

#[test]
fn a_closed_tab_answer_is_dropped() {
    let mut controller = ready_controller();
    let tab = controller.active_tab_id();
    let request = controller.request_selection();
    controller.open_tab();
    let _ = controller.close_tab(tab);

    controller.handle_event(
        tab,
        BrowserEvent::SelectionRead {
            request_id: request,
            text: Some("gone".to_owned()),
        },
    );

    assert_eq!(controller.take_selection_read(request), None);
}
