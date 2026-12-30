// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The integrated title bar (task 7): whether the traffic lights sit inside the first chrome row,
//! the winit attributes that make it so, the inset they take, and the window drag / zoom a press on
//! empty chrome asks for.
//!
//! The decision is a pure function, tested without a window: macOS, an interactive run, and no
//! `MERCURY_NATIVE_TITLEBAR`. The attributes and the inset only exist on macOS; elsewhere they do
//! nothing.

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::window::WindowAttributes;

use mercury_ui::window_layout::Platform;

/// The environment variable that turns the integrated title bar off (a native title bar, as
/// elsewhere).
pub(crate) const NATIVE_TITLEBAR_VARIABLE: &str = "MERCURY_NATIVE_TITLEBAR";

/// Whether the window integrates the title bar: only an interactive macOS run does.
pub(crate) fn integrated_title_bar(platform: Platform, automated: bool, env_native: bool) -> bool {
    platform == Platform::MacOs && !automated && !env_native
}

/// `MERCURY_NATIVE_TITLEBAR` is set (to anything, even empty): the native title bar is kept.
pub(crate) fn native_title_bar_from_env() -> bool {
    std::env::var_os(NATIVE_TITLEBAR_VARIABLE).is_some()
}

/// The winit attributes of the integrated title bar: transparent, no title, content under it.
/// With `integrated` false the attributes come back unchanged.
pub(crate) fn apply_title_bar_attributes(
    attributes: WindowAttributes,
    integrated: bool,
) -> WindowAttributes {
    #[cfg(target_os = "macos")]
    {
        use slint::winit_030::winit::platform::macos::WindowAttributesExtMacOS;
        if integrated {
            return attributes
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
                .with_fullsize_content_view(true);
        }
    }
    let _ = integrated;
    attributes
}

/// The width the traffic lights take at the left of the first chrome row: the three standard
/// window buttons' frames from AppKit, or 78 px when they cannot be read.
pub(crate) fn controls_inset() -> f32 {
    #[cfg(target_os = "macos")]
    {
        if let Some(width) = traffic_light_width() {
            return width;
        }
    }
    78.0
}

/// The right edge of the close/minimise/zoom buttons, plus a margin, in logical px; `None` when the
/// `NSWindow` is not known yet.
#[cfg(target_os = "macos")]
fn traffic_light_width() -> Option<f32> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSWindow, NSWindowButton};
    MainThreadMarker::new()?;
    let window: objc2::rc::Retained<NSWindow> = crate::menus::browser_window()?;
    let mut right = 0.0_f64;
    for button in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(view) = window.standardWindowButton(button) {
            let frame = view.frame();
            right = right.max(frame.origin.x + frame.size.width);
        }
    }
    (right > 0.0).then_some(right as f32 + 14.0)
}

#[cfg(target_os = "macos")]
thread_local! {
    /// The height of the chrome row the traffic lights are centred in.
    static ROW_HEIGHT: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
    /// Set while the traffic lights are being placed, which AppKit reports like its own moves.
    static PLACING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether AppKit's moves are being followed.
    static FOLLOWING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(target_os = "macos")]
objc2::define_class!(
    /// A view without a size in the title bar, which places the traffic lights when it is laid out:
    /// after AppKit has moved them, and before anything of that is drawn.
    // SAFETY: `NSView` has no subclassing requirements, and `Placer` does not implement `Drop`.
    #[unsafe(super(objc2_app_kit::NSView))]
    #[thread_kind = objc2::MainThreadOnly]
    #[name = "MercuryTrafficLightPlacer"]
    struct Placer;

    impl Placer {
        #[unsafe(method(layout))]
        fn layout(&self) {
            // SAFETY: `NSView`'s own implementation, which takes no arguments.
            let () = unsafe { objc2::msg_send![super(self), layout] };
            place_traffic_lights();
        }
    }
);

#[cfg(target_os = "macos")]
impl Placer {
    fn new(mtm: objc2::MainThreadMarker) -> objc2::rc::Retained<Self> {
        use objc2::MainThreadOnly;
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: `NSView`'s designated initialiser, `-initWithFrame:`.
        unsafe { objc2::msg_send![super(this), initWithFrame: objc2_foundation::NSRect::ZERO] }
    }
}

/// Centres the traffic lights in the first chrome row, which is taller than the title bar AppKit
/// lays them out for. AppKit puts them back when the window is resized or its title changes, so
/// its moves are followed from the first call on.
#[cfg(target_os = "macos")]
pub(crate) fn centre_traffic_lights(row_height: f32) {
    ROW_HEIGHT.set(Some(row_height));
    place_traffic_lights();
}

#[cfg(target_os = "macos")]
fn place_traffic_lights() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSWindow, NSWindowButton, NSWindowStyleMask};
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if PLACING.get() {
        return;
    }
    let Some(row_height) = ROW_HEIGHT.get() else {
        return;
    };
    let Some(window): Option<objc2::rc::Retained<NSWindow>> = crate::menus::browser_window() else {
        return;
    };
    // In full screen the title bar is a separate strip that slides in from the top.
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return;
    }
    let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) else {
        return;
    };
    // SAFETY: on the main thread, and the views are retained while they are used.
    let Some(title_bar) = (unsafe { close.superview() }) else {
        return;
    };
    // SAFETY: as above.
    let Some(container) = (unsafe { title_bar.superview() }) else {
        return;
    };
    let buttons: Vec<_> = [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ]
    .into_iter()
    .filter_map(|button| window.standardWindowButton(button))
    .collect();
    if !FOLLOWING.replace(true) {
        let placer = Placer::new(mtm);
        title_bar.addSubview(&placer);
        follow_frame(&container, &placer);
        follow_frame(&title_bar, &placer);
        for button in &buttons {
            follow_frame(button, &placer);
        }
    }

    PLACING.set(true);
    let button_height = close.frame().size.height;
    let height = title_bar_height(f64::from(row_height), button_height);
    let mut frame = container.frame();
    frame.size.height = height;
    frame.origin.y = window.frame().size.height - height;
    container.setFrame(frame);

    for button in &buttons {
        let mut origin = button.frame().origin;
        origin.y = 0.0;
        button.setFrameOrigin(origin);
    }
    PLACING.set(false);
}

/// Has `placer` place the traffic lights again whenever AppKit changes the frame of `view`. Not at
/// once: a button that is moved inside its own notification is drawn where AppKit had put it.
#[cfg(target_os = "macos")]
fn follow_frame(view: &objc2_app_kit::NSView, placer: &objc2::rc::Retained<Placer>) {
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;

    let Some(class) = AnyClass::get(c"NSNotificationCenter") else {
        return;
    };
    // SAFETY: `+defaultCenter` takes no arguments and returns the shared centre.
    let center: Option<Retained<AnyObject>> = unsafe { msg_send![class, defaultCenter] };
    let Some(center) = center else {
        return;
    };
    view.setPostsFrameChangedNotifications(true);
    let name = NSString::from_str("NSViewFrameDidChangeNotification");
    let placer = placer.clone();
    let block = RcBlock::new(move |_notification: NonNull<AnyObject>| {
        if !PLACING.get() {
            placer.setNeedsLayout(true);
        }
    });
    // SAFETY: `-addObserverForName:object:queue:usingBlock:` takes a notification name, an
    // optional sender, an optional queue (nil: the block runs on the posting thread, which is the
    // main thread for views) and a block `void (^)(NSNotification *)`, which the centre copies.
    // The observer it returns is never removed: the browser window lives as long as the app.
    let _observer: Option<Retained<AnyObject>> = unsafe {
        msg_send![
            &*center,
            addObserverForName: &*name,
            object: view,
            queue: None::<&AnyObject>,
            usingBlock: &*block
        ]
    };
}

/// The title bar height that puts buttons standing on its bottom edge in the middle of the row.
#[cfg(any(target_os = "macos", test))]
fn title_bar_height(row_height: f64, button_height: f64) -> f64 {
    ((row_height + button_height) / 2.0).round()
}

/// Drags the window by its title bar (the drag area of empty chrome).
pub(crate) fn drag(window: &slint::Window) {
    // The OS may refuse (no title bar, wrong thread): nothing else to do then.
    window.with_winit_window(|winit_window| {
        let _ = winit_window.drag_window();
    });
}

/// Double click on the title bar: the system's zoom (maximise; the minimise preference is not
/// followed).
pub(crate) fn zoom(window: &slint::Window) {
    window.with_winit_window(|winit_window| {
        winit_window.set_maximized(!winit_window.is_maximized());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_bar_only_on_interactive_macos() {
        assert!(integrated_title_bar(Platform::MacOs, false, false));
        assert!(
            !integrated_title_bar(Platform::MacOs, true, false),
            "automated"
        );
        assert!(
            !integrated_title_bar(Platform::Other, false, false),
            "elsewhere"
        );
        assert!(!integrated_title_bar(Platform::Other, true, false));
    }

    #[test]
    fn native_title_bar_env_switches_it_off() {
        assert!(!integrated_title_bar(Platform::MacOs, false, true));
        assert!(!integrated_title_bar(Platform::MacOs, true, true));
    }

    #[test]
    fn traffic_lights_are_centred_in_the_row() {
        let height = title_bar_height(60.0, 14.0);
        let (above, below) = (height - 14.0, 60.0 - height);
        assert!((above - below).abs() <= 1.0, "{above} above, {below} below");
    }

    #[test]
    fn the_inset_is_a_plausible_traffic_lights_width() {
        let inset = controls_inset();
        assert!((60.0..=120.0).contains(&inset), "{inset}");
    }
}
