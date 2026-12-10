// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The Print window (`ui/print/print-window.slint`), read the way an assistive technology reads
//! it (Slint's testing backend, no window): every control has a label, the primary button says
//! what it does and is disabled while the pages are being prepared, Escape cancels, the picture
//! note is visible, and a thumbnail shows its page number, marked selected or not. The reading
//! order is frozen in `tests/a11y-snapshots/print-window.txt`; bless it with `MERCURY_A11Y_BLESS=1`.
//!
//! The pixels are checked in `print_window_pixels.rs`, which needs the process to itself (one
//! Slint platform per process).
//!
//! `cargo test --release -p mercury-ui --features test-support --test print_window_render`.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::a11y;
use i_slint_backend_testing::{AccessibleRole as Role, ElementHandle};
use mercury_ui::{PrintThumb, PrintWindow};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, ModelRc, VecModel};

fn thumbnail(number: usize, selected: bool) -> PrintThumb {
    // Short pages, so that three fit in the window (the list scrolls otherwise).
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(60, 40);
    buffer.make_mut_bytes().fill(200);
    PrintThumb {
        image: slint::Image::from_rgba8(buffer),
        number: number as i32,
        selected,
    }
}

struct Fixture {
    print: PrintWindow,
    primary: Rc<RefCell<u32>>,
    cancels: Rc<RefCell<u32>>,
    setup_changes: Rc<RefCell<u32>>,
}

impl Fixture {
    fn new() -> Self {
        a11y::init();
        let print = PrintWindow::new().expect("the window builds");
        a11y::open_window(&print, 880.0, 640.0);
        print.set_pages(ModelRc::new(VecModel::from(vec![
            thumbnail(1, true),
            thumbnail(2, false),
            thumbnail(3, true),
        ])));
        print.set_printers(ModelRc::new(VecModel::from(vec![
            "Save as PDF".into(),
            "Brother HL".into(),
        ])));
        print.set_destinations(ModelRc::new(VecModel::from(vec![
            "Save as PDF".into(),
            "Brother HL".into(),
        ])));
        print.set_paper_names(ModelRc::new(VecModel::from(vec!["A3".into(), "A4".into()])));
        print.set_orientation_names(ModelRc::new(VecModel::from(vec![
            "Portrait".into(),
            "Landscape".into(),
        ])));
        print.set_margins_names(ModelRc::new(VecModel::from(vec![
            "Default margins".into(),
            "No margins".into(),
        ])));
        let primary = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&primary);
        print.on_primary_clicked(move || *counted.borrow_mut() += 1);
        let cancels = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&cancels);
        print.on_cancel_clicked(move || *counted.borrow_mut() += 1);
        let setup_changes = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&setup_changes);
        print.on_setup_changed(move || *counted.borrow_mut() += 1);
        Self {
            print,
            primary,
            cancels,
            setup_changes,
        }
    }

    fn nodes(&self) -> Vec<a11y::Node> {
        a11y::reading_order(&self.print)
    }

    fn control(&self, role: Role, label: &str) -> ElementHandle {
        a11y::control(&self.print, role, label)
    }

    fn press_escape(&self) {
        self.print.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Escape.into(),
        });
    }
}

#[test]
fn render_ready_light_and_dark() {
    // The pixels (in both colour schemes) are in `print_window_pixels.rs`; here the window is
    // checked as assistive technology reads it.
    let fixture = Fixture::new();
    let nodes = fixture.nodes();
    assert!(
        nodes
            .iter()
            .any(|node| node.label.contains("Printed as pictures")),
        "the picture note is read:\n{}",
        a11y::dump(&nodes)
    );
    let primary = fixture.control(Role::Button, "Save as PDF");
    assert_eq!(primary.accessible_enabled(), Some(true));
}

#[test]
fn preparing_disables_the_primary_button() {
    let fixture = Fixture::new();
    fixture.print.set_preparing(true);
    let nodes = fixture.nodes();
    assert!(
        nodes.iter().any(|node| node.label == "Preparing…"),
        "the preparing label is shown:\n{}",
        a11y::dump(&nodes)
    );
    // The button keeps its place but is disabled and says "Preparing…".
    let primary = fixture.control(Role::Button, "Preparing…");
    assert_eq!(primary.accessible_enabled(), Some(false));
    primary.invoke_accessible_default_action();
    assert_eq!(
        *fixture.primary.borrow(),
        0,
        "a disabled button does nothing"
    );
}

#[test]
fn every_control_has_an_accessible_label() {
    let fixture = Fixture::new();
    let nodes = fixture.nodes();
    a11y::assert_labelled_except(&nodes, "print window", &[]);
    // Each control is found by its role and label.
    fixture.control(Role::Combobox, "Destination");
    fixture.control(Role::TextInput, "Pages");
    fixture.control(Role::Spinbox, "Copies");
    fixture.control(Role::Combobox, "Paper size");
    fixture.control(Role::Combobox, "Orientation");
    fixture.control(Role::Combobox, "Margins");
    fixture.control(Role::Slider, "Scale");
    fixture.control(Role::Button, "Cancel");
    fixture.control(Role::Button, "Save as PDF");
    a11y::assert_bounds(&nodes, a11y::window_size(&fixture.print));
}

#[test]
fn escape_cancels() {
    let fixture = Fixture::new();
    fixture.press_escape();
    assert_eq!(*fixture.cancels.borrow(), 1);
}

#[test]
fn the_picture_note_is_visible() {
    let fixture = Fixture::new();
    let nodes = fixture.nodes();
    assert!(
        nodes.iter().any(|node| node.label
            == "Printed as pictures: text in the PDF cannot be selected or searched."),
        "the note is in the reading order:\n{}",
        a11y::dump(&nodes)
    );
}

#[test]
fn thumbnails_show_the_page_number_and_mark_unselected_pages_dimmed() {
    let fixture = Fixture::new();
    let nodes = fixture.nodes();
    let first = a11y::node_in(&nodes, Role::ListItem, "Page 1");
    let second = a11y::node_in(&nodes, Role::ListItem, "Page 2");
    assert_eq!(first.selected, Some(true));
    assert_eq!(second.selected, Some(false));
    assert!(
        nodes
            .iter()
            .any(|node| node.role == Role::ListItem && node.label == "Page 3"),
        "every page is listed"
    );
}

#[test]
fn changing_the_setup_reports_it() {
    let fixture = Fixture::new();
    // The callback is declared, connected to the Rust handler, and reachable: the desktop
    // answers it by setting the window's values and starting a new capture.
    fixture.print.invoke_setup_changed();
    assert_eq!(*fixture.setup_changes.borrow(), 1);
}

#[test]
fn the_reading_order_is_frozen() {
    let fixture = Fixture::new();
    a11y::assert_snapshot("print-window", &fixture.nodes());
}
