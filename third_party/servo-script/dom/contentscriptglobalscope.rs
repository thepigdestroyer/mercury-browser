/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EE21, the content-script world). It is the one
// global per (window, extension), in a compartment of its own. Its prototype chain reaches the
// page window through a cross-compartment wrapper, so the page's DOM and web APIs are used in
// the page's realm while the content script's own names, `var`s and built-ins stay separate.

use std::ptr;

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::wrappers2::{JS_GetPrototype, JS_SetPrototype, JS_WrapObject};
use log::warn;
use script_bindings::inheritance::Castable;
use script_bindings::interfaces::HasOrigin;
use script_bindings::reflector::DomObject;
use script_bindings::root::DomRoot;
use servo_base::id::{PipelineId, WebViewId};
use servo_url::MutableOrigin;

use crate::dom::bindings::codegen::Bindings::ContentScriptGlobalScopeBinding;
use crate::dom::bindings::root::MutNullableDom;
use crate::dom::bindings::utils::define_all_exposed_interfaces;
use crate::dom::globalscope::GlobalScope;
use crate::dom::mercuryextensionbridge::MercuryExtensionBridge;
use crate::dom::window::Window;
use crate::realms::enter_auto_realm;

/// The content-script world of one extension in one window (EE21, level 1).
#[dom_struct]
pub(crate) struct ContentScriptGlobalScope {
    global_scope: GlobalScope,
    #[no_trace]
    pipeline_id: PipelineId,
    #[no_trace]
    webview_id: WebViewId,
    #[no_trace]
    origin: MutableOrigin,
    /// The extension bridge of this world (EE24).
    bridge: MutNullableDom<MercuryExtensionBridge>,
}

impl ContentScriptGlobalScope {
    /// Create the world for `extension_id` in `window`'s page: a new global in a new
    /// compartment, whose interface prototype's prototype is the page window seen through a
    /// cross-compartment wrapper.
    #[expect(unsafe_code)]
    pub(crate) fn new(cx: &mut JSContext, window: &Window, extension_id: &str) -> DomRoot<Self> {
        let page = window.as_global_scope();
        let origin = page.origin();
        let global = Box::new(Self {
            global_scope: GlobalScope::new_inherited(
                #[cfg(feature = "devtools")]
                page.devtools_chan().cloned(),
                page.mem_profiler_chan().clone(),
                page.time_profiler_chan().clone(),
                page.script_to_constellation_chan().sender,
                page.script_to_embedder_chan().clone(),
                page.resource_threads().clone(),
                page.storage_threads().clone(),
                page.creation_url(),
                page.top_level_creation_url(),
                #[cfg(feature = "webgpu")]
                page.wgpu_id_hub(),
                page.inherited_secure_context(),
                page.upgrade_insecure_navigations_set().clone(),
                false,
            ),
            pipeline_id: window.pipeline_id(),
            webview_id: window.webview_id(),
            origin: origin.clone(),
            bridge: Default::default(),
        });

        // The compartment request (interface.rs reads it in create_global_object).
        script_bindings::mercury::world::request_isolated_compartment();
        let global =
            ContentScriptGlobalScopeBinding::Wrap::<crate::DomTypeHolder>(cx, &origin, global);

        let mut realm = enter_auto_realm(cx, &*global);
        let cx = &mut realm.current_realm();
        define_all_exposed_interfaces(cx, global.upcast());

        // The page window as the prototype of the interface prototype object, through a
        // cross-compartment wrapper: every Window-exposed name (`document`, `fetch`, ...) is
        // then found on the page, in the page's realm. The global's own prototype is immutable
        // (the binding generator makes it so), but the interface prototype object's is not.
        rooted!(&in(cx) let mut page_window = page.reflector().get_jsobject().get());
        if !unsafe { JS_WrapObject(cx, page_window.handle_mut()) } {
            warn!("ext: the page window could not be wrapped into the content-script world");
            return global;
        }
        rooted!(&in(cx) let mut prototype = ptr::null_mut::<js::jsapi::JSObject>());
        if !unsafe {
            JS_GetPrototype(
                cx,
                global.global_scope.reflector().get_jsobject(),
                prototype.handle_mut(),
            )
        } {
            warn!("ext: the content-script global has no prototype");
            return global;
        }
        if !unsafe { JS_SetPrototype(cx, prototype.handle(), page_window.handle()) } {
            warn!("ext: the page window could not become the content-script world's prototype");
        }

        // The bridge of this world, in this realm (EE24).
        let bridge = MercuryExtensionBridge::install(
            cx,
            global.upcast::<GlobalScope>(),
            true,
            Some(extension_id.to_owned()),
        );
        global.bridge().set(Some(&bridge));
        global
    }

    /// The extension bridge of this world (EE24).
    pub(crate) fn bridge(&self) -> &MutNullableDom<MercuryExtensionBridge> {
        &self.bridge
    }

    pub(crate) fn as_global_scope(&self) -> &GlobalScope {
        self.upcast::<GlobalScope>()
    }

    pub(crate) fn pipeline_id(&self) -> PipelineId {
        self.pipeline_id
    }

    pub(crate) fn webview_id(&self) -> WebViewId {
        self.webview_id
    }

    pub(crate) fn origin(&self) -> MutableOrigin {
        self.origin.clone()
    }
}

impl HasOrigin for ContentScriptGlobalScope {
    fn origin(&self) -> MutableOrigin {
        ContentScriptGlobalScope::origin(self)
    }
}
