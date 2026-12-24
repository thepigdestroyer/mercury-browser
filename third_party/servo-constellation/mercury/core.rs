/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the core lane (the scaffold itself). Implement handlers here only.

use layout_api::ScriptThreadFactory;
use log::{debug, trace};
use servo_base::id::{PipelineId, WebViewId};
use servo_constellation_traits::{CoreEmbedderMsg, CoreScriptMsg, ServiceWorkerManagerFactory};
use servo_url::ServoUrl;

use crate::constellation::Constellation;

// Mercury: guard and its tests live with the rewrite request.
use servo_constellation_traits::may_rewrite;

impl<STF, SWF> Constellation<STF, SWF>
where
    STF: ScriptThreadFactory,
    SWF: ServiceWorkerManagerFactory,
{
    /// Handle a message of the `core` lane from the embedding layer.
    pub(super) fn handle_core_embedder_message(&mut self, message: CoreEmbedderMsg) {
        match message {
            CoreEmbedderMsg::Probe(value) => {
                trace!("Mercury core probe {value} from the embedder");
            },
            CoreEmbedderMsg::RewriteNavigation(pipeline_id, url) => {
                self.rewrite_pending_navigation(pipeline_id, url);
            },
        }
    }

    /// Replace the URL of the navigation that `pipeline_id` asked to make and that is still waiting
    /// for the embedder's answer, if `may_rewrite` allows it. Nothing else of the navigation changes.
    fn rewrite_pending_navigation(&mut self, pipeline_id: PipelineId, url: ServoUrl) {
        let is_top_level = self
            .pipelines
            .get(&pipeline_id)
            .and_then(|pipeline| self.browsing_contexts.get(&pipeline.browsing_context_id))
            .is_some_and(|browsing_context| browsing_context.is_top_level());
        let Some(pending) = self.pending_approval_navigations.get_mut(&pipeline_id) else {
            return debug!("{pipeline_id}: no navigation is waiting for a rewrite");
        };
        if !may_rewrite(
            pending.load_data.method.as_str(),
            is_top_level,
            &pending.load_data.url,
            &url,
        ) {
            return debug!("{pipeline_id}: the navigation is not rewritten");
        }
        pending.load_data.url = url;
    }

    /// Handle a message of the `core` lane from the script thread of `source_pipeline_id`.
    pub(super) fn handle_core_script_message(
        &mut self,
        _webview_id: WebViewId,
        source_pipeline_id: PipelineId,
        message: CoreScriptMsg,
    ) {
        match message {
            CoreScriptMsg::Probe(value) => {
                trace!("Mercury core probe {value} from {source_pipeline_id}");
            },
        }
    }
}
