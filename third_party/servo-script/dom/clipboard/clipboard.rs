/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use js::realm::CurrentRealm;
use script_bindings::reflector::reflect_dom_object;

use crate::dom::bindings::codegen::Bindings::ClipboardBinding::ClipboardMethods;
use crate::dom::bindings::error::Error;
use crate::dom::bindings::refcounted::TrustedPromise;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise};

#[dom_struct]
pub(crate) struct Clipboard {
    event_target: EventTarget,
}

impl Clipboard {
    fn new_inherited() -> Clipboard {
        Clipboard {
            event_target: EventTarget::new_inherited(),
        }
    }

    pub(crate) fn new(cx: &mut JSContext, global: &GlobalScope) -> DomRoot<Clipboard> {
        reflect_dom_object(cx, Box::new(Clipboard::new_inherited()), global)
    }
}

impl ClipboardMethods<crate::DomTypeHolder> for Clipboard {
    /// <https://w3c.github.io/clipboard-apis/#dom-clipboard-readtext>
    fn ReadText(&self, realm: &mut CurrentRealm) -> RootedPromise {
        // Step 1 Let realm be this's relevant realm.
        let global = self.global();

        // Step 2 Let p be a new promise in realm.
        let p = Promise::new_in_realm(realm);

        // Step 3 Run the following steps in parallel:

        // TODO Step 3.1 Let r be the result of running check clipboard read permission.
        // Step 3.2 If r is false, then:
        // Step 3.2.1 Queue a global task on the permission task source, given realm’s global object,
        // to reject p with "NotAllowedError" DOMException in realm.
        // Step 3.2.2 Abort these steps.

        // Mercury: a read is refused unless the page has transient activation and is same-origin
        // with the top level, and the reply rejects instead of panicking if it is dropped (EB13).
        let window = global.as_window();
        if !crate::dom::mercury_clipboard::async_gate_passes(window) {
            p.reject_error(realm, Error::NotAllowed(None));
            return p;
        }

        // Step 3.3 Let data be a copy of the system clipboard data.
        let mut trusted_promise = Some(TrustedPromise::from(&p));
        let task_source = global.task_manager().clipboard_task_source().to_sendable();
        let on_reply = move |reply: Result<embedder_traits::ClipboardReadReply, _>| {
            let Some(trusted_promise) = trusted_promise.take() else {
                return;
            };
            let refused = matches!(
                &reply,
                Ok(embedder_traits::ClipboardReadReply::Refused(_)) | Err(_)
            );
            let text = match reply {
                Ok(embedder_traits::ClipboardReadReply::Items(items)) => items
                    .into_iter()
                    .find(|item| item.mime == "text/plain")
                    .map(|item| String::from_utf8_lossy(&item.bytes).into_owned())
                    .unwrap_or_default(),
                _ => String::new(),
            };
            task_source.queue(task!(readtext_reply: move |cx| {
                let promise = trusted_promise.root(cx);
                if refused {
                    promise.reject_error(cx, Error::NotAllowed(None));
                } else {
                    promise.resolve_native(cx, &DOMString::from(text));
                }
            }));
        };
        if crate::dom::mercury_clipboard::async_read(window, Vec::new(), on_reply).is_err() {
            p.reject_error(realm, Error::NotAllowed(None));
        }

        // Step 3.4 Queue a global task on the clipboard task source,
        // given realm’s global object, to perform the below steps:
        // NOTE: The reply is queued on the clipboard task source above.

        p
    }

    /// <https://w3c.github.io/clipboard-apis/#dom-clipboard-writetext>
    fn WriteText(&self, realm: &mut CurrentRealm, data: DOMString) -> RootedPromise {
        // Step 1 Let realm be this's relevant realm.
        let global = self.global();
        // Step 2 Let p be a new promise in realm.
        let p = Promise::new_in_realm(realm);

        // Step 3 Run the following steps in parallel:

        // TODO write permission could be removed from spec
        // Step 3.1 Let r be the result of running check clipboard write permission.
        // Step 3.2 If r is false, then:
        // Step 3.2.1 Queue a global task on the permission task source, given realm’s global object,
        // to reject p with "NotAllowedError" DOMException in realm.
        // Step 3.2.2 Abort these steps.

        // Mercury: a write is refused unless the page has transient activation and is same-origin
        // with the top level; a dropped reply rejects instead of panicking (EB13).
        let window = global.as_window();
        if !crate::dom::mercury_clipboard::async_gate_passes(window) {
            p.reject_error(realm, Error::NotAllowed(None));
            return p;
        }

        // Step 3.3 Queue a global task on the clipboard task source,
        // given realm’s global object, to perform the below steps:
        // Step 3.3.1 to 3.3.5: the text is one text/plain;charset=utf-8 item, written in one request.
        let mut trusted_promise = Some(TrustedPromise::from(&p));
        let task_source = global.task_manager().clipboard_task_source().to_sendable();
        let item = embedder_traits::ClipboardItem {
            mime: "text/plain;charset=utf-8".to_owned(),
            bytes: Vec::from(data),
        };
        let on_reply = move |reply: Result<embedder_traits::ClipboardWriteReply, _>| {
            let Some(trusted_promise) = trusted_promise.take() else {
                return;
            };
            let written = matches!(reply, Ok(embedder_traits::ClipboardWriteReply::Written));
            task_source.queue(task!(writetext_reply: move |cx| {
                let promise = trusted_promise.root(cx);
                // Step 3.3.6 Resolve p, or reject with NotAllowedError when refused or dropped.
                if written {
                    promise.resolve_native(cx, &());
                } else {
                    promise.reject_error(cx, Error::NotAllowed(None));
                }
            }));
        };
        if crate::dom::mercury_clipboard::async_write(window, vec![item], on_reply).is_err() {
            p.reject_error(realm, Error::NotAllowed(None));
        }

        // Step 3.4 Return p.
        p
    }
}
