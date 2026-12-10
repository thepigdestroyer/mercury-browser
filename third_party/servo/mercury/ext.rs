/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EXT-1/EXT-3, EE24 and EE31). It is the public
// engine API of the extension bridge and the frame tree, and the private table that answers
// `frames()` requests. Add types here only, never in a shared file.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use embedder_traits::{
    ContextWorld, EvalWorld, ExtMessage, ExtMsg, ExtensionApiRequest, ExtensionApiResult,
    FrameInfo, FrameTarget, JSValue, JavaScriptEvaluationError,
};
use servo_constellation_traits::{ExtEmbedderMsg, MercuryEmbedderToConstellation};

use crate::webview::WebView;

thread_local! {
    /// The callbacks of `WebView::frames` waiting for their `ExtMsg::Frames` reply, by request id.
    /// A thread-local table keeps it out of `ServoInner` (no upstream field) and the ids are
    /// process-unique, so two `Servo` instances in one process cannot collide.
    static FRAME_REQUESTS: RefCell<HashMap<u64, Box<dyn FnOnce(Vec<FrameInfo>)>>> =
        RefCell::new(HashMap::new());
    static NEXT_FRAME_REQUEST_ID: Cell<u64> = const { Cell::new(0) };
}

/// Answer a `Frames` reply, if `ext` is one: run the callback that asked for it and return `None`.
/// Any other message comes back unchanged for the delegate.
pub(crate) fn answer_frame_request(ext: ExtMsg) -> Option<ExtMsg> {
    let ExtMessage::Frames { request_id, frames } = ext.message() else {
        return Some(ext);
    };
    let (request_id, frames) = (*request_id, frames.clone());
    let callback = FRAME_REQUESTS.with(|requests| requests.borrow_mut().remove(&request_id));
    if let Some(callback) = callback {
        callback(frames);
    }
    None
}

impl WebView {
    /// The frame tree of this web view, top frame first; the callback runs once, on the
    /// embedder thread (EE31).
    pub fn frames(&self, callback: impl FnOnce(Vec<FrameInfo>) + 'static) {
        let request_id = NEXT_FRAME_REQUEST_ID.with(|next| {
            let id = next.get();
            next.set(id + 1);
            id
        });
        FRAME_REQUESTS.with(|requests| {
            requests.borrow_mut().insert(request_id, Box::new(callback));
        });
        self.servo()
            .send_mercury_message(MercuryEmbedderToConstellation::Ext(
                ExtEmbedderMsg::GetFrames {
                    webview_id: self.id(),
                    request_id,
                },
            ));
    }

    /// Evaluate `script` in one frame and world of this web view; the callback gets the same
    /// result type as `evaluate_javascript` (EE31).
    pub fn evaluate_javascript_in_frame<T: ToString>(
        &self,
        target: FrameTarget,
        world: EvalWorld,
        script: T,
        callback: impl FnOnce(Result<JSValue, JavaScriptEvaluationError>) + 'static,
    ) {
        self.servo().javascript_evaluator_mut().evaluate_in_frame(
            self.id(),
            target,
            world,
            script.to_string(),
            Box::new(callback),
        );
    }

    /// Deliver an event to the bridge of every matching context of this web view (no reply).
    pub fn dispatch_extension_event(
        &self,
        target: FrameTarget,
        world: ContextWorld,
        extension_id: Option<String>,
        name: &str,
        payload_json: &str,
    ) {
        self.servo()
            .send_mercury_message(MercuryEmbedderToConstellation::Ext(
                ExtEmbedderMsg::DispatchEvent {
                    webview_id: self.id(),
                    target,
                    world,
                    extension_id,
                    name: name.to_owned(),
                    payload_json: payload_json.to_owned(),
                },
            ));
    }

    /// Answer a call that `ExtMsg::ApiCall` reported; an unanswered call is rejected when its
    /// pipeline goes away.
    pub fn answer_extension_api_call(
        &self,
        request: &ExtensionApiRequest,
        result: ExtensionApiResult,
    ) {
        let sender = &request.sender;
        self.servo()
            .send_mercury_message(MercuryEmbedderToConstellation::Ext(
                ExtEmbedderMsg::ApiResponse {
                    webview_id: sender.webview_id,
                    pipeline_id: sender.pipeline_id,
                    world: sender.world,
                    extension_id: sender.extension_id.clone(),
                    call_id: request.call_id,
                    result,
                },
            ));
    }
}
