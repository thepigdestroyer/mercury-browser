/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file is the page lane's embedder half: the calls the embedding layer makes on a
// web view, and the pipeline id of a request. Lane-only; nothing else is edited.

use std::cell::Cell;

use embedder_traits::{UnloadReason, UrlRequest};
use servo_base::id::PipelineId;
use servo_constellation_traits::{
    EmbedderToConstellationMessage, MercuryEmbedderToConstellation, PageEmbedderMsg,
};

use crate::webview::WebView;
use crate::webview_delegate::{NavigationRequest, PermissionRequest, SimpleDialog};

thread_local! {
    /// The last unload question id handed out by this thread. The constellation keys its
    /// questions by pipeline and id, so ids only have to increase.
    static LAST_UNLOAD_REQUEST_ID: Cell<u64> = const { Cell::new(0) };
}

/// The next unload question id, unique on this thread.
fn next_unload_request_id() -> u64 {
    LAST_UNLOAD_REQUEST_ID.with(|last| {
        let next = last.get().wrapping_add(1).max(1);
        last.set(next);
        next
    })
}

impl WebView {
    /// Stop loading the document of this web view: a pending load is aborted, a loading document
    /// is stopped, and the embedder gets `PageMsg::LoadStopped`.
    pub fn stop_loading(&self) {
        self.servo()
            .send_mercury_message(MercuryEmbedderToConstellation::Page(
                PageEmbedderMsg::StopLoading(self.id()),
            ));
    }

    /// Ask the page whether it may unload, and return the question's id. The answer arrives as
    /// `PageMsg::UnloadPermission` with the same id; the constellation answers it as allowed after
    /// 30 seconds if the page never does.
    pub fn permit_unload(&self, reason: UnloadReason) -> u64 {
        let request_id = next_unload_request_id();
        self.servo()
            .send_mercury_message(MercuryEmbedderToConstellation::Page(
                PageEmbedderMsg::PermitUnload {
                    webview_id: self.id(),
                    request_id,
                    reason,
                },
            ));
        request_id
    }

    /// Reload this web view, bypassing the cache.
    pub fn reload_bypassing_cache(&self) {
        self.servo()
            .send_mercury_message(MercuryEmbedderToConstellation::Page(
                PageEmbedderMsg::ReloadBypassingCache(self.id()),
            ));
    }

    /// Load `url_request` with page scripts allowed or blocked for the site.
    pub fn load_with_policy(&self, url_request: UrlRequest, scripts_allowed: bool) {
        self.servo()
            .send_mercury_message(MercuryEmbedderToConstellation::Page(
                PageEmbedderMsg::LoadWithPolicy {
                    webview_id: self.id(),
                    url_request,
                    scripts_allowed,
                },
            ));
    }

}

impl NavigationRequest {
    /// The pipeline that asked to navigate.
    pub fn pipeline_id(&self) -> PipelineId {
        self.pipeline_id
    }

    /// Allow this navigation request to proceed, applying the site's scripts policy.
    pub fn allow_with_policy(mut self, scripts_allowed: bool) {
        self.constellation_proxy
            .send(EmbedderToConstellationMessage::Mercury(
                MercuryEmbedderToConstellation::Page(
                    PageEmbedderMsg::AllowNavigationWithPolicy {
                        pipeline_id: self.pipeline_id,
                        scripts_allowed,
                    },
                ),
            ));
        self.response_sent = true;
    }
}

impl PermissionRequest {
    /// The pipeline that asked for the permission.
    pub fn pipeline_id(&self) -> PipelineId {
        self.requested_pipeline
    }
}

impl SimpleDialog {
    /// The pipeline of the document that opened the dialog.
    pub fn pipeline_id(&self) -> PipelineId {
        self.id().pipeline_id
    }
}
