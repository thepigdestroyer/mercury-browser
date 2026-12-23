/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the media lane. Implement handlers here only.

use embedder_traits::{MediaSessionActionType, MediaSessionEvent};
use layout_api::ScriptThreadFactory;
use log::error;
use script_traits::ScriptThreadMessage;
use servo_base::id::{PipelineId, WebViewId};
use servo_constellation_traits::{MediaEmbedderMsg, MediaScriptMsg, ServiceWorkerManagerFactory};

use crate::constellation::Constellation;

impl<STF, SWF> Constellation<STF, SWF>
where
    STF: ScriptThreadFactory,
    SWF: ServiceWorkerManagerFactory,
{
    /// Handle a message of the `media` lane from the embedding layer. The enum is still empty.
    pub(super) fn handle_media_embedder_message(&mut self, message: MediaEmbedderMsg) {
        match message {}
    }

    /// Handle a message of the `media` lane from the script thread of `source_pipeline_id` in
    /// `webview_id`. The enum is still empty.
    pub(super) fn handle_media_script_message(
        &mut self,
        _webview_id: WebViewId,
        _source_pipeline_id: PipelineId,
        message: MediaScriptMsg,
    ) {
        match message {}
    }

    /// Record a media-session event in its web view's own session; returns whether to forward it.
    ///
    /// Upstream keeps one session for all web views. This one is per web view: a playback-state
    /// change is dropped only when the sending web view already has a session (MED-7).
    pub(crate) fn note_media_session_event(
        &mut self,
        webview_id: WebViewId,
        pipeline_id: PipelineId,
        event: &MediaSessionEvent,
    ) -> bool {
        self.media_sessions
            .note_event(webview_id, pipeline_id, event)
    }

    /// Send a media-session action to the web view it came from (MED-7).
    pub(crate) fn media_session_action(
        &mut self,
        webview_id: WebViewId,
        action: MediaSessionActionType,
    ) {
        if let Some(media_session_pipeline_id) = self.media_sessions.action_target(webview_id) {
            self.send_message_to_pipeline(
                media_session_pipeline_id,
                ScriptThreadMessage::MediaSessionAction(media_session_pipeline_id, action),
                "Got media session action request after closure",
            );
        } else {
            error!(
                "Got a media session action but no active media session is registered for {webview_id:?}"
            );
        }
    }

    /// Forget a closed pipeline's media session (MED-7).
    pub(crate) fn forget_media_session(&mut self, pipeline_id: PipelineId) {
        self.media_sessions.forget_pipeline(pipeline_id);
    }
}
