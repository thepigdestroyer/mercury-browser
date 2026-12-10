/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file is the page lane's embedder half: the calls the embedding layer makes on a
// web view, and the pipeline id of a request. Lane-only; nothing else is edited.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use embedder_traits::{MercuryEmbedderMsg, PageMsg, UnloadReason, UrlRequest};
use servo_base::id::PipelineId;
use servo_constellation_traits::{
    EmbedderToConstellationMessage, MercuryEmbedderToConstellation, PageEmbedderMsg,
    UnloadTracker,
};

use crate::webview::WebView;
use crate::webview_delegate::{NavigationRequest, PermissionRequest, SimpleDialog};

thread_local! {
    /// The unload questions asked by this thread, by request id, and when they were asked.
    static UNLOAD_TRACKER: RefCell<UnloadTracker> = RefCell::new(UnloadTracker::default());
    /// The clock of the tracker: every time is a duration since this instant.
    static CLOCK_START: Instant = Instant::now();
}

/// The tracker's clock, now.
fn now() -> Duration {
    CLOCK_START.with(|start| start.elapsed())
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
    /// `PageMsg::UnloadPermission` with the same id, or as allowed after 30 s through
    /// [`Self::unload_expired`].
    pub fn permit_unload(&self, reason: UnloadReason) -> u64 {
        let request_id = UNLOAD_TRACKER.with_borrow_mut(|tracker| tracker.begin(self.id(), now()));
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

    /// Answers every unload question of this web view that waited more than 30 s as allowed, and
    /// returns their ids. The answer goes to the delegate as `PageMsg::UnloadPermission`, exactly
    /// like the page's own answer; the embedder calls this from its event loop.
    pub fn unload_expired(&self) -> Vec<u64> {
        let expired = UNLOAD_TRACKER
            .with_borrow_mut(|tracker| tracker.expired_for(self.id(), now()));
        for request_id in &expired {
            self.delegate().notify_mercury_message(
                self.clone(),
                MercuryEmbedderMsg::Page(PageMsg::UnloadPermission {
                    request_id: *request_id,
                    allowed: true,
                }),
            );
        }
        expired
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
