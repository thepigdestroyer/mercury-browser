/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::str::FromStr;

use data_url::mime::Mime;
use dom_struct::dom_struct;
use js::context::JSContext;
use js::realm::CurrentRealm;
use js::rust::HandleValue as SafeHandleValue;
use script_bindings::reflector::reflect_dom_object;
use servo_constellation_traits::BlobImpl;

use crate::dom::bindings::codegen::Bindings::ClipboardBinding::ClipboardMethods;
use crate::dom::bindings::conversions::{
    ConversionResult, FromJSValConvertible, StringificationBehavior,
};
use crate::dom::bindings::codegen::Bindings::WindowBinding::WindowMethods;
use crate::dom::bindings::error::Error;
use crate::dom::bindings::refcounted::TrustedPromise;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::blob::Blob;
use crate::dom::clipboard::clipboarditem::{ClipboardItem, Representation};
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise, TracedPromise};
use crate::dom::promisenativehandler::{Callback, PromiseNativeHandler};
use crate::tasks::task_source::SendableTaskSource;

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

        // Mercury: PERM-1 (EC18): the document's Permissions Policy decides.
        if !crate::dom::permissionspolicy::allows_policy_feature(
            &global.as_window().Document(),
            net_traits::permissions_policy::PolicyFeature::ClipboardRead,
        ) {
            p.reject_error(realm, Error::NotAllowed(None));
            return p;
        }

        // Step 3 Run the following steps in parallel:

        // TODO Step 3.1 Let r be the result of running check clipboard read permission.
        // Step 3.2 If r is false, then:
        // Step 3.2.1 Queue a global task on the permission task source, given realm’s global object,
        // to reject p with "NotAllowedError" DOMException in realm.
        // Step 3.2.2 Abort these steps.

        // Mercury: a read is refused unless the page has transient activation and is same-origin
        // with the top level, and the reply rejects instead of panicking if it is dropped (EB13).
        let window = global.as_window();
        if !crate::dom::mercury_clipboard::async_gate_passes(window) ||
            !crate::mercury_page::frame::document_permits_self_allowlist(&window.Document()) {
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
                    .find(|item| is_text_plain(&item.mime))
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

        // Mercury: PERM-1 (EC18): the document's Permissions Policy decides.
        if !crate::dom::permissionspolicy::allows_policy_feature(
            &global.as_window().Document(),
            net_traits::permissions_policy::PolicyFeature::ClipboardWrite,
        ) {
            p.reject_error(realm, Error::NotAllowed(None));
            return p;
        }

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
        if !crate::dom::mercury_clipboard::async_gate_passes(window) ||
            !crate::mercury_page::frame::document_permits_self_allowlist(&window.Document()) {
            p.reject_error(realm, Error::NotAllowed(None));
            return p;
        }

        // Step 3.3 Queue a global task on the clipboard task source,
        // given realm’s global object, to perform the below steps:
        // Step 3.3.1 to 3.3.5: the text is one text/plain;charset=utf-8 item, written in one request.
        let mut trusted_promise = Some(TrustedPromise::from(&p));
        let task_source = global.task_manager().clipboard_task_source().to_sendable();
        let item = embedder_traits::ClipboardItem {
            mime: TEXT_PLAIN_MIME.to_owned(),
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

    /// <https://w3c.github.io/clipboard-apis/#dom-clipboard-read>
    fn Read(&self, realm: &mut CurrentRealm) -> RootedPromise {
        let global = self.global();
        let p = Promise::new_in_realm(realm);
        let window = global.as_window();
        // Mercury: the same gate as readText (EB13, spec D7).
        if !crate::dom::permissionspolicy::allows_policy_feature(
            &window.Document(),
            net_traits::permissions_policy::PolicyFeature::ClipboardRead,
        ) || !crate::mercury_page::frame::document_permits_self_allowlist(&window.Document()) ||
            !crate::dom::mercury_clipboard::async_gate_passes(window) {
            p.reject_error(realm, Error::NotAllowed(None));
            return p;
        }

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
            let items = match reply {
                Ok(embedder_traits::ClipboardReadReply::Items(items)) => items,
                _ => Vec::new(),
            };
            task_source.queue(task!(read_reply: move |cx| {
                let promise = trusted_promise.root(cx);
                if refused {
                    promise.reject_error(cx, Error::NotAllowed(None));
                    return;
                }
                let global = promise.global();
                let window = global.as_window();
                // One item with a representation per supported type the delegate returned.
                // The item is made first and each representation is stored in its traced cell
                // as soon as it exists: a `TracedPromise` is not a GC root, and the next
                // iteration's allocations (a Blob, a resolved Promise) can collect it.
                let item = ClipboardItem::new_from_representations(cx, &window, Vec::new());
                for clipboard_item in items {
                    let mime = mime_essence(&clipboard_item.mime).to_owned();
                    if !SUPPORTED_MIME_TYPES.contains(&mime.as_str()) {
                        continue;
                    }
                    let Ok(mime_type) = Mime::from_str(&clipboard_item.mime) else {
                        continue;
                    };
                    let blob = Blob::new(
                        cx,
                        &global,
                        BlobImpl::new_from_bytes(clipboard_item.bytes, mime),
                    );
                    let data = Promise::new_resolved(cx, &global, blob).to_traced();
                    item.representations().borrow_mut().push(Representation {
                        mime_type,
                        is_custom: false,
                        data,
                    });
                }
                promise.resolve_native(cx, &vec![item]);
            }));
        };
        if crate::dom::mercury_clipboard::async_read(window, Vec::new(), on_reply).is_err() {
            p.reject_error(realm, Error::NotAllowed(None));
        }
        p
    }

    /// <https://w3c.github.io/clipboard-apis/#dom-clipboard-write>
    fn Write(&self, realm: &mut CurrentRealm, data: Vec<DomRoot<ClipboardItem>>) -> RootedPromise {
        let global = self.global();
        let p = Promise::new_in_realm(realm);
        // An empty sequence is a TypeError, as Chromium does: nothing is written and the
        // clipboard is not cleared.
        if data.is_empty() {
            p.reject_error(realm, Error::Type(c"Nothing to write".to_owned()));
            return p;
        }
        let window = global.as_window();
        // Mercury: the same gate as writeText (EB13, spec D7).
        if !crate::dom::permissionspolicy::allows_policy_feature(
            &window.Document(),
            net_traits::permissions_policy::PolicyFeature::ClipboardWrite,
        ) || !crate::mercury_page::frame::document_permits_self_allowlist(&window.Document()) ||
            !crate::dom::mercury_clipboard::async_gate_passes(window) {
            p.reject_error(realm, Error::NotAllowed(None));
            return p;
        }

        let task_source = global.task_manager().clipboard_task_source().to_sendable();
        let state = Rc::new(WriteState {
            promise: p.to_traced(),
            task_source,
            pending: Cell::new(0),
            items: RefCell::new(Vec::new()),
            refused: Cell::new(false),
            sent: Cell::new(false),
        });

        // Collect first, then attach: an already-settled promise runs its handler at once.
        let mut pending = Vec::new();
        for item in data.iter() {
            for representation in item.representations().borrow().iter() {
                let mime = mime_essence(&representation.mime_type.to_string()).to_owned();
                if !SUPPORTED_MIME_TYPES.contains(&mime.as_str()) {
                    // Like Chromium, a type the engine cannot write rejects the whole call.
                    state.refused.set(true);
                    continue;
                }
                pending.push((representation.data.root(realm), mime));
            }
        }
        state.pending.set(pending.len());
        for (representation_data_promise, mime) in pending {
            rooted!(&in(realm) let mut fulfillment_handler = Some(WriteFulfillmentHandler {
                state: state.clone(),
                mime,
            }));
            rooted!(&in(realm) let mut rejection_handler = Some(WriteRejectionHandler {
                state: state.clone(),
            }));
            let handler = PromiseNativeHandler::new(
                realm,
                &global,
                fulfillment_handler
                    .take()
                    .map(|handler| Box::new(handler) as Box<dyn Callback>),
                rejection_handler
                    .take()
                    .map(|handler| Box::new(handler) as Box<dyn Callback>),
            );
            representation_data_promise.append_native_handler(realm, &handler);
        }
        state.finish_if_done(realm);

        p
    }
}

/// The MIME types the engine writes and reads through the clipboard request (spec D5, ED16).
const SUPPORTED_MIME_TYPES: &[&str] = &["text/plain", "text/html", "image/png"];

/// The one MIME type of plain text: `writeText` writes it and every lookup compares its
/// essence (a delegate may answer `text/plain;charset=utf-8`).
const TEXT_PLAIN_MIME: &str = "text/plain";

/// The essence of a MIME type, without its parameters: `text/plain;charset=utf-8` gives
/// `text/plain`.
fn mime_essence(mime: &str) -> &str {
    mime.split(';').next().unwrap_or(mime).trim()
}

/// Whether `mime` is plain text, whatever its parameters.
fn is_text_plain(mime: &str) -> bool {
    mime_essence(mime).eq_ignore_ascii_case(TEXT_PLAIN_MIME)
}

/// The shared state of one `Clipboard.write()`: the page's promise and the representations still
/// to convert. Every representation promise settles into here; the last one sends the request.
#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
struct WriteState {
    promise: TracedPromise,
    task_source: SendableTaskSource,
    pending: Cell<usize>,
    #[no_trace]
    #[ignore_malloc_size_of = "plain clipboard bytes"]
    items: RefCell<Vec<embedder_traits::ClipboardItem>>,
    refused: Cell<bool>,
    sent: Cell<bool>,
}

impl WriteState {
    fn settle_one(&self, cx: &mut CurrentRealm) {
        self.pending.set(self.pending.get().saturating_sub(1));
        self.finish_if_done(cx);
    }

    fn finish_if_done(&self, cx: &mut CurrentRealm) {
        if self.pending.get() > 0 || self.sent.get() {
            return;
        }
        self.sent.set(true);
        let promise = self.promise.root(cx);
        if self.refused.get() {
            promise.reject_error(cx, Error::NotAllowed(None));
            return;
        }
        let global = promise.global();
        let window = global.as_window();
        let items = self.items.borrow().clone();
        let task_source = self.task_source.clone();
        let mut trusted_promise = Some(TrustedPromise::from(&promise));
        let reply_source = task_source.clone();
        let on_reply = move |reply: Result<embedder_traits::ClipboardWriteReply, _>| {
            let Some(trusted_promise) = trusted_promise.take() else {
                return;
            };
            let written = matches!(reply, Ok(embedder_traits::ClipboardWriteReply::Written));
            reply_source.queue(task!(write_reply: move |cx| {
                let promise = trusted_promise.root(cx);
                if written {
                    promise.resolve_native(cx, &());
                } else {
                    promise.reject_error(cx, Error::NotAllowed(None));
                }
            }));
        };
        if crate::dom::mercury_clipboard::async_write(&window, items, on_reply).is_err() {
            promise.reject_error(cx, Error::NotAllowed(None));
        }
    }
}

/// Turns one representation's data promise (a `Blob` or a `DOMString`) into clipboard bytes.
#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
struct WriteFulfillmentHandler {
    #[conditional_malloc_size_of]
    state: Rc<WriteState>,
    mime: String,
}

impl js::gc::Rootable for WriteFulfillmentHandler {}

impl Callback for WriteFulfillmentHandler {
    fn callback(&self, cx: &mut CurrentRealm, v: SafeHandleValue) {
        let mut item = None;
        // A string first only when it is a string: an object would stringify to "[object Blob]".
        if v.get().is_string() {
            if let Ok(ConversionResult::Success(string)) =
                DOMString::from_jsval(cx, v, StringificationBehavior::Default)
            {
                item = Some(embedder_traits::ClipboardItem {
                    mime: self.mime.clone(),
                    bytes: string.as_bytes(cx.no_gc()).to_owned(),
                });
            }
        } else if let Ok(result) = DomRoot::<Blob>::from_jsval(cx, v, ()) &&
            let Some(blob) = result.get_success_value() &&
            // Check the size before reading, and refuse file-backed data: its bytes are a
            // blocking file-manager round trip on this thread, and anything over the item cap
            // would be refused after the read anyway.
            blob.size() <= embedder_traits::MAX_CLIPBOARD_ITEM_BYTES as u64 &&
            !blob.is_file_backed() &&
            let Ok(bytes) = blob.get_bytes()
        {
            item = Some(embedder_traits::ClipboardItem {
                mime: self.mime.clone(),
                bytes,
            });
        }
        match item {
            Some(item) => self.state.items.borrow_mut().push(item),
            None => self.state.refused.set(true),
        }
        self.state.settle_one(cx);
    }
}

/// A representation's data promise failed: the whole write rejects.
#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
struct WriteRejectionHandler {
    #[conditional_malloc_size_of]
    state: Rc<WriteState>,
}

impl js::gc::Rootable for WriteRejectionHandler {}

impl Callback for WriteRejectionHandler {
    fn callback(&self, cx: &mut CurrentRealm, _v: SafeHandleValue) {
        self.state.refused.set(true);
        self.state.settle_one(cx);
    }
}
