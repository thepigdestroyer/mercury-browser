/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EE24, the extension bridge). One bridge per
// document (and per content-script world): `mercuryExtension`. A call goes
// script -> constellation -> embedder; the answer comes back through
// `ScriptThreadMessage::Mercury` and resolves the promise kept here.

use std::cell::Cell;

use dom_struct::dom_struct;
use js::context::JSContext;
use js::conversions::ToJSValConvertible;
use js::jsval::UndefinedValue;
use script_bindings::cell::DomRefCell;
use script_bindings::interfaces::MercuryExtensionBridgeHelpers;
use script_bindings::reflector::{DomObject, reflect_dom_object};
use script_bindings::root::{Dom, DomRoot};
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::MercuryExtensionBridgeBinding::MercuryExtensionBridgeMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::str::DOMString;
use crate::dom::event::Event;
use crate::dom::event::messageevent::MessageEvent;
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise, TracedPromise};
use embedder_traits::{ContextWorld, ExtensionApiResult, MAX_API_PAYLOAD_BYTES, is_valid_api_name};
use servo_constellation_traits::{
    ExtScriptMsg, MercuryScriptToConstellation, ScriptToConstellationMessage,
};

/// The extension bridge of one document or content-script world (EE24): the only door from
/// script to the extension APIs.
#[dom_struct]
pub(crate) struct MercuryExtensionBridge {
    eventtarget: EventTarget,
    /// The document's (or world's) global; it also gives the sender.
    global: Dom<GlobalScope>,
    /// Whether this bridge belongs to a content-script world or to a page.
    content_script: bool,
    /// The extension of the world, if it has one.
    extension_id: Option<String>,
    /// The unanswered calls, by call id.
    calls: DomRefCell<Vec<(u64, TracedPromise)>>,
    next_call_id: Cell<u64>,
}

impl MercuryExtensionBridge {
    fn new_inherited(
        global: &GlobalScope,
        content_script: bool,
        extension_id: Option<String>,
    ) -> Self {
        Self {
            eventtarget: EventTarget::new_inherited(),
            global: Dom::from_ref(global),
            content_script,
            extension_id,
            calls: DomRefCell::new(Vec::new()),
            next_call_id: Cell::new(0),
        }
    }

    /// Create the bridge of `global` (a content-script world when `content_script`).
    pub(crate) fn new(
        cx: &mut JSContext,
        global: &GlobalScope,
        content_script: bool,
        extension_id: Option<String>,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self::new_inherited(global, content_script, extension_id)),
            global,
        )
    }

    /// Define `mercuryExtension` on `global`'s global object and return the bridge. The global
    /// object holds it, so the page's own GC keeps it (and its pending promises) alive.
    pub(crate) fn install(
        cx: &mut JSContext,
        global: &GlobalScope,
        content_script: bool,
        extension_id: Option<String>,
    ) -> DomRoot<Self> {
        use script_bindings::js::{JS_DefineProperty, PropertyFlags};

        let bridge = Self::new(cx, global, content_script, extension_id);
        rooted!(&in(cx) let mut value = UndefinedValue());
        value.set(js::jsval::ObjectValue(
            bridge.reflector().get_jsobject().get(),
        ));
        let _ = JS_DefineProperty(
            cx,
            global.reflector().get_jsobject(),
            c"mercuryExtension",
            value.handle(),
            PropertyFlags::ENUMERABLE | PropertyFlags::CONFIGURABLE,
        );
        bridge
    }

    /// Resolve (a JSON string) or reject (a message) the call `call_id`.
    pub(crate) fn answer(&self, cx: &mut JSContext, call_id: u64, result: ExtensionApiResult) {
        let Some(index) = self
            .calls
            .borrow()
            .iter()
            .position(|(id, _)| *id == call_id)
        else {
            log::debug!("ext: an answer for an unknown call id was dropped");
            return;
        };
        let (_, promise) = self.calls.borrow_mut().remove(index);
        let promise = promise.root(cx);
        match result {
            ExtensionApiResult::Ok(json) => promise.resolve_native(cx, &DOMString::from(json)),
            ExtensionApiResult::Err(message) => {
                promise.reject_native(cx, &DOMString::from(message))
            }
        }
    }

    /// Fire the event `name` with `payload_json` as its `data`, at this bridge.
    pub(crate) fn dispatch_event(&self, cx: &mut JSContext, name: &str, payload_json: &str) {
        rooted!(&in(cx) let mut data = UndefinedValue());
        DOMString::from(payload_json).to_jsval(cx, data.handle_mut());
        let event = MessageEvent::new(
            cx,
            &self.global,
            Atom::from(name),
            false,
            false,
            data.handle(),
            DOMString::new(),
            None,
            DOMString::new(),
            vec![],
        );
        event
            .upcast::<Event>()
            .fire(cx, self.upcast::<EventTarget>());
    }
}

impl MercuryExtensionBridgeHelpers for MercuryExtensionBridge {
    /// The `Func` gate of the WebIDL: an extension page, a content-script world, or nothing.
    fn is_extension_context(cx: &mut JSContext, _global: js::rust::HandleObject) -> bool {
        let mut realm = js::realm::CurrentRealm::assert(cx);
        let global_scope = GlobalScope::from_current_realm(&mut realm);
        global_scope.is::<crate::dom::contentscriptglobalscope::ContentScriptGlobalScope>()
            || global_scope.get_url().scheme() == "mercury-extension"
    }
}

impl MercuryExtensionBridgeMethods<crate::DomTypeHolder> for MercuryExtensionBridge {
    /// `mercuryExtension.call(namespace, function, argsJson)`: validate, send to the
    /// constellation, and keep the promise for the answer.
    fn Call(
        &self,
        cx: &mut JSContext,
        namespace: DOMString,
        function: DOMString,
        args_json: DOMString,
    ) -> Result<RootedPromise, crate::dom::bindings::error::Error> {
        let promise = Promise::new(cx, &self.global);
        let (namespace, function, args_json) = (
            namespace.to_string(),
            function.to_string(),
            args_json.to_string(),
        );
        if !is_valid_api_name(&namespace) || !is_valid_api_name(&function) {
            promise.reject_error(
                cx,
                crate::dom::bindings::error::Error::Type(c"invalid API name".to_owned()),
            );
            return Ok(promise);
        }
        if args_json.len() > MAX_API_PAYLOAD_BYTES {
            promise.reject_error(
                cx,
                crate::dom::bindings::error::Error::Type(c"the arguments are too long".to_owned()),
            );
            return Ok(promise);
        }

        let call_id = self.next_call_id.get();
        self.next_call_id.set(call_id + 1);
        self.calls.borrow_mut().push((call_id, promise.to_traced()));

        let message = ScriptToConstellationMessage::Mercury(MercuryScriptToConstellation::Ext(
            ExtScriptMsg::ApiCall {
                world: if self.content_script {
                    ContextWorld::ContentScript
                } else {
                    ContextWorld::Page
                },
                extension_id: self.extension_id.clone(),
                call_id,
                namespace,
                function,
                args_json,
            },
        ));
        let _ = self.global.script_to_constellation_chan().send(message);
        Ok(promise)
    }
}
