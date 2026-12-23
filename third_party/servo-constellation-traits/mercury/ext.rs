/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EXT-1/EXT-3, EE24 and EE31). Add variants here
// only, never in another lane's file or in a shared enum.

use std::fmt;

use embedder_traits::{
    ContextWorld, EvalWorld, ExtensionApiResult, FrameTarget, JavaScriptEvaluationId,
};
use serde::{Deserialize, Serialize};
use servo_base::id::{PipelineId, WebViewId};
use strum::IntoStaticStr;

/// Messages from a script thread to the constellation for the `ext` lane (EE24).
///
/// It crosses a process boundary, so it is `Serialize + Deserialize`; `Debug` prints only the
/// variant name, never a payload.
#[derive(Deserialize, IntoStaticStr, Serialize)]
pub enum ExtScriptMsg {
    /// A call from the extension bridge of a document: the constellation fills in who made it
    /// from its own records (spec D11) and asks the embedder.
    ApiCall {
        world: ContextWorld,
        extension_id: Option<String>,
        call_id: u64,
        namespace: String,
        function: String,
        /// The arguments as a JSON string; the engine never parses them.
        args_json: String,
    },
}

impl fmt::Debug for ExtScriptMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::ApiCall { .. } => write!(formatter, "ApiCall"),
        }
    }
}

/// Messages from the embedding layer to the constellation for the `ext` lane (EE24, EE31):
/// the answers to bridge calls, events for the bridge, frame-tree requests and targeted
/// evaluations. It stays in one process and is not serialised; `Debug` prints only the
/// variant name.
#[derive(IntoStaticStr)]
pub enum ExtEmbedderMsg {
    /// The embedder's answer to an `ExtScriptMsg::ApiCall`.
    ApiResponse {
        webview_id: WebViewId,
        pipeline_id: PipelineId,
        world: ContextWorld,
        extension_id: Option<String>,
        call_id: u64,
        result: ExtensionApiResult,
    },
    /// An extension event to deliver to the bridge of every matching context.
    DispatchEvent {
        webview_id: WebViewId,
        target: FrameTarget,
        world: ContextWorld,
        extension_id: Option<String>,
        name: String,
        payload_json: String,
    },
    /// Ask for the frame tree of a web view; answered with `ExtMsg::Frames`.
    GetFrames {
        webview_id: WebViewId,
        request_id: u64,
    },
    /// Evaluate a script in one frame and world of a web view.
    EvaluateInFrame {
        webview_id: WebViewId,
        target: FrameTarget,
        world: EvalWorld,
        evaluation_id: JavaScriptEvaluationId,
        script: String,
    },
}

impl fmt::Debug for ExtEmbedderMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_prints_only_the_variant_path() {
        // A pipeline namespace is per thread and installs once; this test is alone in needing ids.
        servo_base::id::PipelineNamespace::install(servo_base::id::PipelineNamespaceId(9));
        let message = ExtScriptMsg::ApiCall {
            world: ContextWorld::ContentScript,
            extension_id: Some("example".to_owned()),
            call_id: 1,
            namespace: "storage".to_owned(),
            function: "local.get".to_owned(),
            args_json: "[\"secret page data\"]".to_owned(),
        };
        assert_eq!(format!("{message:?}"), "ApiCall");
        let message = ExtEmbedderMsg::GetFrames {
            webview_id: servo_base::id::WebViewId::new(servo_base::id::PainterId::next()),
            request_id: 0,
        };
        assert!(!format!("{message:?}").contains("WebViewId"));
        assert_eq!(format!("{message:?}"), "GetFrames");
    }

    #[test]
    fn the_script_message_crosses_the_process_boundary() {
        fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned + Send + 'static>() {}
        assert_serde::<ExtScriptMsg>();
        fn assert_send<T: Send + 'static>() {}
        assert_send::<ExtEmbedderMsg>();
    }
}
