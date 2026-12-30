// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! A window that closes drops its AccessKit adapter while AppKit's Touch Bar code may still observe
//! the window's view. `accesskit_macos` 0.26.3 as published then took the observer's class off the
//! view, and AppKit ended the app when it removed that observer. `third_party/accesskit_macos`
//! carries the fix.
//!
//! There is no test harness, because AppKit wants the main thread. A failure ends the process.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    macos::an_observer_can_be_removed_after_the_adapter();
    macos::a_view_that_nothing_observes_gets_its_class_back();
    println!("kvo_teardown: ok");
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;
    use std::ptr;

    use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
    use accesskit_macos::SubclassingAdapter;
    use objc2::rc::Id;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send, msg_send_id};
    use objc2_app_kit::NSView;
    use objc2_foundation::{NSObject, NSString};

    struct NoTree;

    impl ActivationHandler for NoTree {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            None
        }
    }

    struct NoActions;

    impl ActionHandler for NoActions {
        fn do_action(&mut self, _request: ActionRequest) {}
    }

    fn new_view() -> Id<NSView> {
        // SAFETY: `+new` of NSView takes no arguments and gives an owned view.
        unsafe { msg_send_id![class!(NSView), new] }
    }

    fn adapter_for(view: &NSView) -> SubclassingAdapter {
        // SAFETY: every caller keeps the view longer than its adapter.
        unsafe { SubclassingAdapter::new(ptr::from_ref(view) as *mut c_void, NoTree, NoActions) }
    }

    /// The class that the runtime sees. `-class` hides the one that an observer adds.
    fn class_name(view: &NSView) -> &'static str {
        let object: &AnyObject = view;
        object.class().name()
    }

    pub fn an_observer_can_be_removed_after_the_adapter() {
        let view = new_view();
        let adapter = adapter_for(&view);
        let observer = NSObject::new();
        let key_path = NSString::from_str("nextResponder");
        // SAFETY: the observer and the view live until the observer is removed below.
        let () = unsafe {
            msg_send![
                &*view,
                addObserver: &*observer,
                forKeyPath: &*key_path,
                options: 0usize,
                context: ptr::null_mut::<c_void>()
            ]
        };
        let observed = class_name(&view);
        assert!(observed.starts_with("NSKVONotifying_"), "{observed}");

        drop(adapter);
        assert_eq!(class_name(&view), observed, "the observer keeps its class");
        // SAFETY: this is the observer that was added above.
        let () = unsafe { msg_send![&*view, removeObserver: &*observer, forKeyPath: &*key_path] };
        assert_ne!(class_name(&view), observed);
    }

    pub fn a_view_that_nothing_observes_gets_its_class_back() {
        let view = new_view();
        let adapter = adapter_for(&view);
        assert_ne!(class_name(&view), "NSView");
        drop(adapter);
        assert_eq!(class_name(&view), "NSView");
    }
}
