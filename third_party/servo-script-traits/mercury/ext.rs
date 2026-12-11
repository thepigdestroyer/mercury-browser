/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EXT-1/EXT-3, EE24 and EE31). Add variants here
// only, never in another lane's file or in a shared enum.

use std::fmt;

use embedder_traits::{ContextWorld, ExtensionApiResult, JavaScriptEvaluationId};
use serde::{Deserialize, Serialize};
use servo_base::id::{PipelineId, WebViewId};
use strum::IntoStaticStr;

/// Messages from the constellation to a script thread for the `ext` lane (EE24, EE31).
///
/// It crosses a process boundary, so it is `Serialize + Deserialize`; `Debug` prints only the
/// variant name, never a payload.
#[derive(Deserialize, IntoStaticStr, Serialize)]
pub enum ExtToScriptMsg {
    /// The embedder's answer to an API call the bridge sent.
    ApiResponse {
        /// The pipeline of the document that made the call.
        pipeline_id: PipelineId,
        /// The world it was made from.
        world: ContextWorld,
        /// The extension it claimed to be.
        extension_id: Option<String>,
        /// The id the bridge gave the call.
        call_id: u64,
        /// The answer.
        result: ExtensionApiResult,
    },
    /// An extension event for the bridge's `onevent`.
    DispatchEvent {
        /// The pipeline of the document to deliver it to.
        pipeline_id: PipelineId,
        /// The world whose bridge gets it.
        world: ContextWorld,
        /// The extension the event is for, if any.
        extension_id: Option<String>,
        /// The event name (for example `mercury-extension-event`).
        name: String,
        /// Its `data`, a JSON string.
        payload_json: String,
    },
    /// Evaluate a script in an isolated world of a document.
    EvaluateInWorld {
        /// The web view the document belongs to.
        webview_id: WebViewId,
        /// The document's pipeline.
        pipeline_id: PipelineId,
        /// The extension whose world it runs in (created if needed).
        extension_id: String,
        /// The id the embedder gave the evaluation; the result goes back through
        /// `ScriptToConstellationMessage::FinishJavaScriptEvaluation`.
        evaluation_id: JavaScriptEvaluationId,
        /// The script source.
        script: String,
    },
}

impl ExtToScriptMsg {
    /// The pipeline the message is for.
    pub fn pipeline_id(&self) -> Option<PipelineId> {
        match self {
            Self::ApiResponse { pipeline_id, .. }
            | Self::DispatchEvent { pipeline_id, .. }
            | Self::EvaluateInWorld { pipeline_id, .. } => Some(*pipeline_id),
        }
    }
}

impl fmt::Debug for ExtToScriptMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}
