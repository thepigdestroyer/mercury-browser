/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EE21, isolated worlds, level 1). One content-script
// global per (window, extension id), created lazily, held by the window, dropped with the
// document.

use js::context::JSContext;
use script_bindings::root::{Dom, DomRoot};

use crate::dom::contentscriptglobalscope::ContentScriptGlobalScope;
use crate::dom::window::Window;
use crate::realms::enter_auto_realm;

/// The world of `extension_id` in `window`, created on first use. `None` when it cannot be
/// created: the caller then skips the script (it must never fall back to the page world, spec D6).
pub(crate) fn world_for(
    cx: &mut JSContext,
    window: &Window,
    extension_id: &str,
) -> Option<DomRoot<ContentScriptGlobalScope>> {
    if let Some(existing) = window
        .content_script_globals()
        .borrow()
        .iter()
        .find(|(id, _)| id == extension_id)
    {
        return Some(DomRoot::from_ref(&existing.1));
    }
    let world = ContentScriptGlobalScope::new(cx, window, extension_id);
    window
        .content_script_globals()
        .borrow_mut()
        .push((extension_id.to_owned(), Dom::from_ref(&*world)));
    Some(world)
}

/// Run `source` in `extension_id`'s world of `window`, in order with the other scripts.
pub(crate) fn run_in_world(
    cx: &mut JSContext,
    window: &Window,
    extension_id: &str,
    source: &str,
    filename: &str,
) {
    let Some(world) = world_for(cx, window, extension_id) else {
        log::warn!("ext: the content-script world could not be created; the script was skipped");
        return;
    };
    let global_scope = world.as_global_scope();
    let mut realm = enter_auto_realm(cx, global_scope);
    let cx = &mut realm.current_realm();
    if global_scope
        .evaluate_js_on_global(cx, source.into(), filename, None, None)
        .is_err()
    {
        // Never the error's text: it can quote the page.
        log::warn!("ext: a content script from {filename} threw");
    }
}
