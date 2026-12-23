// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Text runs in a live page (A11Y-2 EE6-B): a text node is a `Label` whose value is its rendered
//! text with `TextRun` children carrying the per-line metrics, text controls flatten their
//! widget's runs onto themselves, a password has no runs and no value, hidden text has no runs,
//! and a resize rewraps the runs.
//!
//! **Every test here starts a headless Servo, so every test is `#[ignore]`d** and named
//! `headless_servo_<what>` (a software rendering context on macOS is a GL context); they run with
//! `make test-a11y-pages` on a machine that renders.

mod common;

use accesskit::{Role, TextDirection};
use common::a11y_harness::A11yPage;

const WRAP_TEXT: &str = "The quick brown fox jumps over the lazy dog, and then it keeps running until the line wraps at least twice.";

/// The one visible `Label` whose value is exactly `text`.
#[track_caller]
fn label_with_value<'a>(page: &'a A11yPage, text: &str) -> accesskit_consumer::Node<'a> {
    let mut found = page
        .nodes()
        .into_iter()
        .filter(|node| node.role() == Role::Label && node.data().value() == Some(text));
    let label = found.next().expect("no Label with that value");
    assert!(found.next().is_none(), "more than one Label has that value");
    label
}

/// How many text runs the page has.
fn run_count(page: &A11yPage) -> usize {
    page.nodes()
        .into_iter()
        .filter(|node| node.role() == Role::TextRun)
        .count()
}

/// Whether the node or anything under it has this role.
fn subtree_has_role(node: &accesskit_consumer::Node<'_>, role: Role) -> bool {
    let mut stack = vec![*node];
    while let Some(node) = stack.pop() {
        if node.role() == role {
            return true;
        }
        stack.extend(node.children());
    }
    false
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_paragraph_is_a_label_the_platform_can_see() {
    let page = A11yPage::load_page("text-runs-wrap.html");
    let label = label_with_value(&page, WRAP_TEXT);
    assert!(
        label.supports_text_ranges(),
        "the Label has TextRun children, so the platform can read its text"
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_wrapped_paragraph_has_one_run_per_line() {
    let page = A11yPage::load_page("text-runs-wrap.html");
    let label = label_with_value(&page, WRAP_TEXT);
    let runs: Vec<_> = label
        .children()
        .filter(|child| child.role() == Role::TextRun)
        .collect();
    assert!(
        runs.len() >= 2,
        "a paragraph wider than the viewport wraps into several lines, got {}",
        runs.len()
    );

    let text: String = runs.iter().filter_map(|run| run.data().value()).collect();
    assert_eq!(text, WRAP_TEXT, "the runs' values are the paragraph's text");

    for run in &runs {
        let value = run.data().value().unwrap_or_default();
        let lengths: usize = run
            .data()
            .character_lengths()
            .iter()
            .map(|length| *length as usize)
            .sum();
        assert_eq!(
            lengths,
            value.len(),
            "a run's character lengths are the UTF-8 bytes of its value"
        );
    }

    let mut previous_bottom = f64::NEG_INFINITY;
    for run in &runs {
        let bounds = run.data().bounds().expect("a run has bounds");
        assert!(
            bounds.y0 >= previous_bottom - 1.0,
            "the runs are top to bottom and do not overlap: {bounds:?}"
        );
        previous_bottom = bounds.y1;
    }
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_an_rtl_paragraph_has_rtl_runs() {
    let page = A11yPage::load_page("text-runs-bidi.html");
    let label = label_with_value(&page, "שלום עולם");
    let run = label
        .children()
        .find(|child| child.role() == Role::TextRun)
        .expect("the Hebrew text has a run");
    assert_eq!(
        run.data().text_direction(),
        Some(TextDirection::RightToLeft)
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_text_input_has_runs_and_its_value() {
    let page = A11yPage::load_page("text-controls.html");
    let input = page.node(page.find(Role::TextInput, "Name"));
    assert_eq!(input.data().value(), Some("Ada"));
    // The widget's text is flattened onto the control: TextRun children, no wrapper nodes.
    let runs: Vec<_> = input
        .children()
        .filter(|child| child.role() == Role::TextRun)
        .collect();
    assert!(!runs.is_empty(), "the input's text is a run");
    let text: String = runs.iter().filter_map(|run| run.data().value()).collect();
    assert_eq!(text, "Ada");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_password_has_no_runs_and_no_value() {
    let page = A11yPage::load_page("text-controls.html");
    let password = page.node(page.find(Role::PasswordInput, "Password"));
    assert_eq!(password.data().value(), None);
    assert!(
        !subtree_has_role(&password, Role::TextRun),
        "a password field has no runs"
    );
    for node in page.all_nodes() {
        assert_ne!(node.data().value(), Some("hunter2"));
    }
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_hidden_text_has_no_runs() {
    let page = A11yPage::load_page("text-controls.html");
    for node in page.all_nodes() {
        if node.role() != Role::TextRun {
            continue;
        }
        let value = node.data().value().unwrap_or_default();
        assert!(
            !value.contains("Hidden words") && !value.contains("Gone words"),
            "hidden text has no runs, found {value:?}"
        );
    }
    assert!(
        page.nodes().iter().all(|node| node
            .data()
            .value()
            .is_none_or(|value| !value.contains("Hidden words"))),
        "the aria-hidden text is not among the nodes the platform sees"
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_resizing_the_window_rewraps_the_runs() {
    let mut page = A11yPage::load_page("text-runs-wrap.html");
    let before = run_count(&page);
    page.webview().resize(dpi::PhysicalSize::new(250, 500));
    page.spin_until(|page| run_count(page) > before);
    let label = label_with_value(&page, WRAP_TEXT);
    let text: String = label
        .children()
        .filter(|child| child.role() == Role::TextRun)
        .filter_map(|run| run.data().value())
        .collect();
    assert_eq!(text, WRAP_TEXT, "the narrower window keeps all the text");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_text_run_bounds_follow_the_label_transform() {
    let page = A11yPage::load_page("text-runs-transform.html");
    let run = page
        .nodes()
        .into_iter()
        .find(|node| node.role() == Role::TextRun && node.data().value() == Some("Rotated words"))
        .expect("the text has a run");
    let bounds = run.data().bounds().expect("the run has bounds");
    // The text is rotated by 90 degrees: the axis-aligned box of the run is taller than it is
    // wide (untransformed it is wider than tall).
    assert!(
        bounds.height() > bounds.width(),
        "the run's bounds are transformed with its label: {bounds:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// selection and caret (EE6-C)
// ---------------------------------------------------------------------------------------------

use accesskit::{Action, ActionData, TextPosition, TextSelection};

/// A `SetTextSelection` request for `anchor..focus` characters of the run `run`.
fn set_text_selection(run: accesskit::NodeId, anchor: usize, focus: usize) -> ActionData {
    ActionData::SetTextSelection(TextSelection {
        anchor: TextPosition {
            node: run,
            character_index: anchor,
        },
        focus: TextPosition {
            node: run,
            character_index: focus,
        },
    })
}

/// The first text run under `node`.
#[track_caller]
fn first_run(node: &accesskit_consumer::Node<'_>) -> accesskit::NodeId {
    node.children()
        .find(|child| child.role() == Role::TextRun)
        .map(|child| child.locate().0)
        .expect("the node has a text run")
}

/// The one text input (or multiline one) with this value.
#[track_caller]
fn text_control<'a>(page: &'a A11yPage, role: Role, value: &str) -> accesskit_consumer::Node<'a> {
    let mut found = page
        .nodes()
        .into_iter()
        .filter(|node| node.role() == role && node.data().value() == Some(value));
    let node = found.next().expect("no text control with that value");
    assert!(found.next().is_none(), "two text controls have it");
    node
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_selection_inside_one_paragraph_is_on_its_label() {
    let mut page = A11yPage::load_page("selection-document.html");
    page.eval(
        "const n = document.getElementById('one').firstChild; \
         document.getSelection().setBaseAndExtent(n, 6, n, 17)",
    );
    page.spin_until(|page| {
        page.nodes().into_iter().any(|node| {
            node.role() == Role::Label
                && node.data().value() == Some("First paragraph for the selection.")
                && node.data().text_selection().is_some_and(|selection| {
                    selection.anchor.character_index == 6 && selection.focus.character_index == 17
                })
        })
    });
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_selection_across_two_paragraphs_clips_each_label() {
    let mut page = A11yPage::load_page("selection-document.html");
    page.eval(
        "document.getSelection().setBaseAndExtent(\
           document.getElementById('one').firstChild, 6, \
           document.getElementById('two').firstChild, 5)",
    );
    let first = "First paragraph for the selection.";
    let second = "Second paragraph for the selection.";
    page.spin_until(|page| {
        let labels: Vec<_> = page
            .nodes()
            .into_iter()
            .filter(|node| node.role() == Role::Label)
            .collect();
        let one = labels
            .iter()
            .find(|node| node.data().value() == Some(first));
        let two = labels
            .iter()
            .find(|node| node.data().value() == Some(second));
        one.is_some_and(|node| {
            node.data().text_selection().is_some_and(|selection| {
                selection.anchor.character_index == 6
                    && selection.focus.character_index == first.chars().count()
            })
        }) && two.is_some_and(|node| {
            node.data().text_selection().is_some_and(|selection| {
                selection.anchor.character_index == 0 && selection.focus.character_index == 5
            })
        })
    });
    // The untouched paragraph has no selection.
    assert!(page.nodes().into_iter().all(|node| {
        node.data().value() != Some("A third paragraph that is not touched.")
            || node.data().text_selection().is_none()
    }));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_selection_in_a_text_input_is_on_the_input() {
    let mut page = A11yPage::load_page("selection-control.html");
    page.eval(
        "const field = document.getElementById('field'); \
         field.focus(); field.setSelectionRange(2, 7)",
    );
    page.spin_until(|page| {
        page.nodes().into_iter().any(|node| {
            node.role() == Role::TextInput
                && node.data().text_selection().is_some_and(|selection| {
                    selection.anchor.character_index == 2 && selection.focus.character_index == 7
                })
        })
    });
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_caret_in_a_textarea_is_a_collapsed_selection() {
    let mut page = A11yPage::load_page("selection-control.html");
    page.eval(
        "const area = document.getElementById('area'); \
         area.focus(); area.setSelectionRange(10, 10)",
    );
    page.spin_until(|page| {
        page.nodes().into_iter().any(|node| {
            node.role() == Role::MultilineTextInput
                && node.data().text_selection().is_some_and(|selection| {
                    selection.anchor.character_index == 10 && selection.focus.character_index == 10
                })
        })
    });
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_set_text_selection_moves_the_dom_selection() {
    let mut page = A11yPage::load_page("selection-control.html");
    let field = text_control(&page, Role::TextInput, "hello world");
    let target = field.locate().0;
    let run = first_run(&field);
    page.act(
        target,
        Action::SetTextSelection,
        Some(set_text_selection(run, 2, 5)),
    );
    assert_eq!(
        page.eval("document.getElementById('field').selectionStart")
            .as_u64(),
        Some(2)
    );
    assert_eq!(
        page.eval("document.getElementById('field').selectionEnd")
            .as_u64(),
        Some(5)
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_set_text_selection_on_a_disabled_input_does_nothing() {
    let mut page = A11yPage::load_page("selection-control.html");
    let disabled = text_control(&page, Role::TextInput, "cannot select");
    let target = disabled.locate().0;
    let before = page
        .eval("document.getElementById('disabled').selectionStart")
        .as_u64();
    page.act(
        target,
        Action::SetTextSelection,
        Some(set_text_selection(accesskit::NodeId(0), 2, 5)),
    );
    assert_eq!(
        page.eval("document.getElementById('disabled').selectionStart")
            .as_u64(),
        before
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_set_text_selection_focuses_the_page_first() {
    let mut page = A11yPage::load_page("selection-control.html");
    assert_eq!(
        page.eval("document.activeElement.tagName").as_str(),
        Some("BODY")
    );
    let field = text_control(&page, Role::TextInput, "hello world");
    let target = field.locate().0;
    let run = first_run(&field);
    page.act(
        target,
        Action::SetTextSelection,
        Some(set_text_selection(run, 0, 3)),
    );
    assert_eq!(
        page.eval("document.activeElement.id").as_str(),
        Some("field")
    );
}
