/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the page lane's wake-lock release on hide and unload (EB33). The sentinels are kept
// by the document's `WakeLock`, so they are traced with the rest of the DOM.

use js::context::JSContext;

use crate::dom::bindings::codegen::Bindings::NavigatorBinding::Navigator_Binding::NavigatorMethods;
use crate::dom::bindings::codegen::Bindings::WindowBinding::WindowMethods;
use crate::dom::window::Window;

/// Releases every screen wake lock the document of `window` still holds. Called when the
/// document becomes hidden and when it unloads.
pub(crate) fn release_all(cx: &mut JSContext, window: &Window) {
    window.Navigator(cx).WakeLock(cx).release_all(cx);
}
