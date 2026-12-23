/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EXT-1/EXT-3, EE24 and EE31). Implement handlers here
// only, never in constellation.rs.

//! The extension bridge and the frame tree in the constellation (EE24, EE31).
//!
//! * A `GetFrames` request walks the browsing contexts of the web view and answers with
//!   [`FrameInfo`]s, top frame first, depth first, each frame's children in creation order.
//! * An `EvaluateInFrame` request resolves a [`FrameTarget`] to that frame's current pipeline and
//!   reuses the existing `ScriptThreadMessage::EvaluateJavaScript` for the page world.
//! * An `ApiCall` from a script thread is turned into an [`ExtensionApiRequest`] whose sender comes
//!   from the constellation's own records (never from script, spec D11) and handed to the embedder.
//!
//! The reply paths (`ExtToScriptMsg::ApiResponse`, `DispatchEvent`, `EvaluateInWorld`) go to the
//! script thread through `ScriptThreadMessage::Mercury`, the variant of the vendored
//! `servo-script-traits` (spec D3).

use embedder_traits::{
    EmbedderMsg, EvalWorld, ExtMsg, ExtensionApiRequest, ExtensionSender, FrameId, FrameInfo,
    FrameTarget, JavaScriptEvaluationError, MercuryEmbedderMsg,
};
use layout_api::ScriptThreadFactory;
use script_traits::{ExtToScriptMsg, MercuryConstellationToScript, ScriptThreadMessage};
use servo_base::id::{BrowsingContextId, PipelineId, WebViewId};
use servo_constellation_traits::{ExtEmbedderMsg, ExtScriptMsg, ServiceWorkerManagerFactory};

use crate::constellation::Constellation;

impl<STF, SWF> Constellation<STF, SWF>
where
    STF: ScriptThreadFactory,
    SWF: ServiceWorkerManagerFactory,
{
    /// Handle a message of the `ext` lane from the embedding layer.
    pub(super) fn handle_ext_embedder_message(&mut self, message: ExtEmbedderMsg) {
        match message {
            ExtEmbedderMsg::GetFrames {
                webview_id,
                request_id,
            } => {
                let frames = self.ext_frames(webview_id);
                self.embedder_proxy.send(EmbedderMsg::Mercury(
                    Some(webview_id),
                    MercuryEmbedderMsg::Ext(ExtMsg::frames(request_id, frames)),
                ));
            }
            ExtEmbedderMsg::EvaluateInFrame {
                webview_id,
                target,
                world,
                evaluation_id,
                script,
            } => {
                let Some(pipeline_id) = self.ext_pipeline_for_target(webview_id, target) else {
                    self.handle_finish_javascript_evaluation(
                        evaluation_id,
                        Err(JavaScriptEvaluationError::InternalError),
                    );
                    return;
                };
                match world {
                    EvalWorld::Page => {
                        let Some(pipeline) = self.pipelines.get(&pipeline_id) else {
                            self.handle_finish_javascript_evaluation(
                                evaluation_id,
                                Err(JavaScriptEvaluationError::InternalError),
                            );
                            return;
                        };
                        if pipeline
                            .event_loop
                            .send(ScriptThreadMessage::EvaluateJavaScript(
                                webview_id,
                                pipeline_id,
                                evaluation_id,
                                script,
                            ))
                            .is_err()
                        {
                            self.handle_finish_javascript_evaluation(
                                evaluation_id,
                                Err(JavaScriptEvaluationError::InternalError),
                            );
                        }
                    }
                    EvalWorld::Isolated { extension_id } => {
                        // The world lives in the script thread: ask it to evaluate and to
                        // report on the existing `FinishJavaScriptEvaluation` path (the
                        // constellation-to-script channel is `servo-script-traits`, spec D3).
                        let Some(pipeline) = self.pipelines.get(&pipeline_id) else {
                            self.handle_finish_javascript_evaluation(
                                evaluation_id,
                                Err(JavaScriptEvaluationError::InternalError),
                            );
                            return;
                        };
                        let _ = pipeline.event_loop.send(ScriptThreadMessage::Mercury(
                            MercuryConstellationToScript::Ext(ExtToScriptMsg::EvaluateInWorld {
                                webview_id,
                                pipeline_id,
                                extension_id,
                                evaluation_id,
                                script,
                            }),
                        ));
                    }
                }
            }
            ExtEmbedderMsg::ApiResponse {
                webview_id: _,
                pipeline_id,
                world,
                extension_id,
                call_id,
                result,
            } => {
                if let Some(pipeline) = self.pipelines.get(&pipeline_id) {
                    let _ = pipeline.event_loop.send(ScriptThreadMessage::Mercury(
                        MercuryConstellationToScript::Ext(ExtToScriptMsg::ApiResponse {
                            pipeline_id,
                            world,
                            extension_id,
                            call_id,
                            result,
                        }),
                    ));
                }
            }
            ExtEmbedderMsg::DispatchEvent {
                webview_id,
                target,
                world,
                extension_id,
                name,
                payload_json,
            } => {
                // The target frame is resolved to its current pipeline, then the bridge of
                // that document gets the event.
                if let Some(pipeline_id) = self.ext_pipeline_for_target(webview_id, target) {
                    if let Some(pipeline) = self.pipelines.get(&pipeline_id) {
                        let _ = pipeline.event_loop.send(ScriptThreadMessage::Mercury(
                            MercuryConstellationToScript::Ext(ExtToScriptMsg::DispatchEvent {
                                pipeline_id,
                                world,
                                extension_id,
                                name,
                                payload_json,
                            }),
                        ));
                    }
                }
            }
        }
    }

    /// Handle a message of the `ext` lane from the script thread of `source_pipeline_id`.
    pub(super) fn handle_ext_script_message(
        &mut self,
        webview_id: WebViewId,
        source_pipeline_id: PipelineId,
        message: ExtScriptMsg,
    ) {
        match message {
            ExtScriptMsg::ApiCall {
                world,
                extension_id,
                call_id,
                namespace,
                function,
                args_json,
            } => {
                let Some(pipeline) = self.pipelines.get(&source_pipeline_id) else {
                    return;
                };
                // The sender is built from the constellation's own records (spec D11), never from
                // what script or the page claims.
                let browsing_context_id = pipeline.browsing_context_id;
                let parent_frame_id = self
                    .browsing_contexts
                    .get(&browsing_context_id)
                    .and_then(|browsing_context| browsing_context.parent_pipeline_id)
                    .and_then(|parent| self.pipelines.get(&parent))
                    .map(|parent| self.ext_frame_id_of(parent.browsing_context_id));
                let request = ExtensionApiRequest {
                    sender: ExtensionSender {
                        webview_id,
                        pipeline_id: source_pipeline_id,
                        frame_id: self.ext_frame_id_of(browsing_context_id),
                        parent_frame_id,
                        url: pipeline.url.to_string(),
                        origin: pipeline.url.origin().ascii_serialization().into_owned(),
                        world,
                        extension_id,
                    },
                    call_id,
                    namespace,
                    function,
                    args_json,
                };
                self.embedder_proxy.send(EmbedderMsg::Mercury(
                    Some(webview_id),
                    MercuryEmbedderMsg::Ext(ExtMsg::api_call(request)),
                ));
            }
        }
    }

    /// The frame tree of one web view: top frame first, depth first, children in creation order.
    fn ext_frames(&self, webview_id: WebViewId) -> Vec<FrameInfo> {
        let mut frames = Vec::new();
        self.collect_ext_frames(BrowsingContextId::from(webview_id), None, &mut frames);
        frames
    }

    fn collect_ext_frames(
        &self,
        browsing_context_id: BrowsingContextId,
        parent_frame_id: Option<FrameId>,
        frames: &mut Vec<FrameInfo>,
    ) {
        let Some(browsing_context) = self.browsing_contexts.get(&browsing_context_id) else {
            return;
        };
        let frame_id = parent_frame_id.map_or(FrameId(0), |_| {
            ext_frame_id_from_browsing_context(browsing_context_id)
        });
        let url = self
            .pipelines
            .get(&browsing_context.pipeline_id)
            .map(|pipeline| pipeline.url.to_string())
            .unwrap_or_default();
        frames.push(FrameInfo {
            frame_id,
            parent_frame_id,
            pipeline_id: browsing_context.pipeline_id,
            url,
        });

        let mut children: Vec<BrowsingContextId> = self
            .browsing_contexts
            .values()
            .filter(|child| child.parent_pipeline_id == Some(browsing_context.pipeline_id))
            .map(|child| child.id)
            .collect();
        // Creation order: a browsing context's index grows as contexts are created.
        children.sort_by_key(|child| ext_frame_id_from_browsing_context(*child));
        for child in children {
            self.collect_ext_frames(child, Some(frame_id), frames);
        }
    }

    /// The frame id of one browsing context: 0 for a web view's top frame, the namespace and
    /// index otherwise (spec D13).
    fn ext_frame_id_of(&self, browsing_context_id: BrowsingContextId) -> FrameId {
        let is_top = self
            .browsing_contexts
            .get(&browsing_context_id)
            .is_some_and(|browsing_context| browsing_context.parent_pipeline_id.is_none());
        if is_top {
            FrameId(0)
        } else {
            ext_frame_id_from_browsing_context(browsing_context_id)
        }
    }

    /// The current pipeline of the frame a target names, if the frame exists.
    fn ext_pipeline_for_target(
        &self,
        webview_id: WebViewId,
        target: FrameTarget,
    ) -> Option<PipelineId> {
        match target {
            FrameTarget::Top => self
                .browsing_contexts
                .get(&BrowsingContextId::from(webview_id))
                .map(|browsing_context| browsing_context.pipeline_id),
            FrameTarget::Frame(wanted) => self
                .browsing_contexts
                .values()
                .find(|browsing_context| {
                    browsing_context.webview_id == webview_id
                        && browsing_context.parent_pipeline_id.is_some()
                        && ext_frame_id_from_browsing_context(browsing_context.id) == wanted
                })
                .map(|browsing_context| browsing_context.pipeline_id),
        }
    }
}

/// `FrameId(((namespace as u64) << 32) | index)` of a browsing context (spec D13). The top frame
/// is `FrameId(0)` and is handled by the caller.
fn ext_frame_id_from_browsing_context(browsing_context_id: BrowsingContextId) -> FrameId {
    FrameId(
        ((browsing_context_id.namespace_id.0 as u64) << 32)
            | browsing_context_id.index.0.get() as u64,
    )
}
