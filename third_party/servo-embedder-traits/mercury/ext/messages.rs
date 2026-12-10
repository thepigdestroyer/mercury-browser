/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane. Add types here only, never in a shared file.

use std::fmt;

use serde::{Deserialize, Serialize};
use servo_base::id::{PipelineId, WebViewId};

/// A frame of a web view: `0` is the top frame, every other id is stable for the life of the
/// browsing context and unique within the web view (spec D13).
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
pub struct FrameId(pub u64);

/// The kind of world a message is for.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum ContextWorld {
    /// The page's own world.
    Page,
    /// A content-script world (EE21).
    ContentScript,
}

/// One frame of a web view, as `WebView::frames` reports it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FrameInfo {
    pub frame_id: FrameId,
    pub parent_frame_id: Option<FrameId>,
    pub pipeline_id: PipelineId,
    /// The frame's current URL, serialised (never a `Url`, so a hostile page cannot make a
    /// message fail to deserialise).
    pub url: String,
}

/// Who made an extension API call, as the constellation fills it (spec D11): never from what
/// script or the page claims.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ExtensionSender {
    pub webview_id: WebViewId,
    pub pipeline_id: PipelineId,
    pub frame_id: FrameId,
    pub parent_frame_id: Option<FrameId>,
    /// The calling document's URL, serialised.
    pub url: String,
    /// Its origin, serialised.
    pub origin: String,
    pub world: ContextWorld,
    /// The extension the caller claims to be; the embedder revalidates it against its
    /// registrations.
    pub extension_id: Option<String>,
}

/// The maximum size of one JSON payload (arguments or result) in bytes (spec D12).
pub const MAX_API_PAYLOAD_BYTES: usize = 1 << 20;

/// The maximum number of unanswered calls per (pipeline, world) (spec D12).
pub const MAX_PENDING_API_CALLS: usize = 256;

/// The longest namespace or function name, and the most dot-separated parts.
const MAX_API_NAME_BYTES: usize = 64;
const MAX_API_NAME_PARTS: usize = 4;

/// Why an API request was refused before it was sent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtensionApiError {
    /// A namespace or function that is not `[A-Za-z][A-Za-z0-9_]{0,63}` joined by up to three
    /// dots.
    InvalidName,
    /// An arguments or result payload over [`MAX_API_PAYLOAD_BYTES`].
    PayloadTooLong,
}

impl fmt::Display for ExtensionApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::InvalidName => write!(formatter, "the namespace or function name is invalid"),
            Self::PayloadTooLong => write!(
                formatter,
                "the payload is over {MAX_API_PAYLOAD_BYTES} bytes"
            ),
        }
    }
}

impl std::error::Error for ExtensionApiError {}

/// Whether `name` is one `[A-Za-z][A-Za-z0-9_]{0,63}` part, or up to four such parts joined by
/// dots (for example `storage.local`).
pub fn is_valid_api_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    !parts.is_empty()
        && parts.len() <= MAX_API_NAME_PARTS
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= MAX_API_NAME_BYTES
                && part.starts_with(|first: char| first.is_ascii_alphabetic())
                && part
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_')
        })
}

/// One API call from a content script or extension page to the embedder (EE24).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ExtensionApiRequest {
    pub sender: ExtensionSender,
    pub call_id: u64,
    pub namespace: String,
    pub function: String,
    /// The arguments as a JSON string; the engine never parses them.
    pub args_json: String,
}

impl ExtensionApiRequest {
    /// Refuse a bad name or an over-long payload (both sides check, spec D12).
    pub fn validate(&self) -> Result<(), ExtensionApiError> {
        if !is_valid_api_name(&self.namespace) || !is_valid_api_name(&self.function) {
            return Err(ExtensionApiError::InvalidName);
        }
        if self.args_json.len() > MAX_API_PAYLOAD_BYTES {
            return Err(ExtensionApiError::PayloadTooLong);
        }
        Ok(())
    }
}

/// The answer to one [`ExtensionApiRequest`].
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub enum ExtensionApiResult {
    /// A JSON string.
    Ok(String),
    /// A message for the caller, never page data.
    Err(String),
}

impl fmt::Debug for ExtensionApiResult {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Ok(_) => write!(formatter, "Ok"),
            Self::Err(_) => write!(formatter, "Err"),
        }
    }
}

/// The frame an operation targets.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum FrameTarget {
    Top,
    Frame(FrameId),
}

/// The world an evaluation runs in.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum EvalWorld {
    Page,
    Isolated { extension_id: String },
}

/// Messages from the engine to Mercury for the `ext` lane (EE24, EE31).
///
/// It is a boxed newtype of [`ExtMessage`], not the plain enum the spec sketches: K0 pins
/// `(Option<WebViewId>, MercuryEmbedderMsg)` at 32 bytes (`mercury/mod.rs` and `mercury/net.rs`
/// test it), and a two-variant enum with these payloads is 40. The wire format is unchanged:
/// serde sees through the `Box` and writes the inner enum exactly as if it were `ExtMsg`.
#[derive(Deserialize, Serialize)]
pub struct ExtMsg(Box<ExtMessage>);

/// What an [`ExtMsg`] carries.
#[derive(Deserialize, Serialize)]
pub enum ExtMessage {
    /// An extension API call to answer.
    ApiCall(ExtensionApiRequest),
    /// The answer to an earlier `GetFrames`.
    Frames {
        request_id: u64,
        frames: Vec<FrameInfo>,
    },
}

impl ExtMsg {
    pub fn api_call(request: ExtensionApiRequest) -> Self {
        Self(Box::new(ExtMessage::ApiCall(request)))
    }

    pub fn frames(request_id: u64, frames: Vec<FrameInfo>) -> Self {
        Self(Box::new(ExtMessage::Frames { request_id, frames }))
    }

    pub fn message(&self) -> &ExtMessage {
        &self.0
    }

    /// The variant's name, for the containing enum's `Debug` (which prints no payload).
    pub fn variant_name(&self) -> &'static str {
        match &*self.0 {
            ExtMessage::ApiCall(_) => "ApiCall",
            ExtMessage::Frames { .. } => "Frames",
        }
    }
}

impl fmt::Debug for ExtMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        fmt::Debug::fmt(&self.0, formatter)
    }
}

impl fmt::Debug for ExtMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::ApiCall(_) => write!(formatter, "ApiCall"),
            Self::Frames { .. } => write!(formatter, "Frames"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use servo_base::id::{PainterId, PipelineNamespace, PipelineNamespaceId};

    thread_local! {
        /// The pipeline namespace is per thread and installs once; every test helper reuses it.
        static IDS: Cell<Option<(WebViewId, PipelineId)>> = const { Cell::new(None) };
    }

    fn ids() -> (WebViewId, PipelineId) {
        IDS.with(|slot| {
            if let Some(ids) = slot.get() {
                return ids;
            }
            PipelineNamespace::install(PipelineNamespaceId(7));
            let ids = (WebViewId::new(PainterId::next()), PipelineId::new());
            slot.set(Some(ids));
            ids
        })
    }

    fn sender() -> ExtensionSender {
        let (webview_id, pipeline_id) = ids();
        ExtensionSender {
            webview_id,
            pipeline_id,
            frame_id: FrameId(0),
            parent_frame_id: None,
            url: "https://example.com/".to_owned(),
            origin: "https://example.com".to_owned(),
            world: ContextWorld::ContentScript,
            extension_id: Some("example".to_owned()),
        }
    }

    fn request() -> ExtensionApiRequest {
        ExtensionApiRequest {
            sender: sender(),
            call_id: 1,
            namespace: "storage".to_owned(),
            function: "local.get".to_owned(),
            args_json: "[]".to_owned(),
        }
    }

    #[test]
    fn the_api_names_are_checked() {
        for name in ["a", "storage", "local.get", "a.b.c.d", "A_1.b2"] {
            assert!(is_valid_api_name(name), "{name}");
        }
        for name in [
            "",
            "1a",
            "a.",
            ".a",
            "a..b",
            "a.b.c.d.e",
            "a-b",
            "ä",
            &"a".repeat(MAX_API_NAME_BYTES + 1),
        ] {
            assert!(!is_valid_api_name(name), "{name}");
        }
    }

    #[test]
    fn a_request_is_validated() {
        assert_eq!(request().validate(), Ok(()));
        let mut bad_name = request();
        bad_name.namespace = "not a name".to_owned();
        assert_eq!(bad_name.validate(), Err(ExtensionApiError::InvalidName));
        let mut long = request();
        long.args_json = "x".repeat(MAX_API_PAYLOAD_BYTES + 1);
        assert_eq!(long.validate(), Err(ExtensionApiError::PayloadTooLong));
    }

    #[test]
    fn messages_are_serialisable_and_deserialisable() {
        // The crate crosses a process boundary, so every message must stay serde-friendly. The
        // crate has no serde_json dependency of its own (only its build script does), so this
        // pins the trait bounds rather than a literal encoding; talaria-servo's router tests
        // round-trip the messages through serde_json.
        fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}
        assert_serde::<ExtMsg>();
        assert_serde::<ExtensionApiResult>();
        assert_serde::<FrameTarget>();
        assert_serde::<EvalWorld>();
    }

    #[test]
    fn debug_prints_only_the_variant_path() {
        let message = ExtMsg::api_call(ExtensionApiRequest {
            args_json: "secret page data".to_owned(),
            ..request()
        });
        assert_eq!(format!("{message:?}"), "ApiCall");
        assert_eq!(format!("{:?}", ExtMsg::frames(0, vec![])), "Frames");
        assert_eq!(
            format!("{:?}", ExtensionApiResult::Ok("page data".to_owned())),
            "Ok"
        );
        assert_eq!(
            format!("{:?}", ExtensionApiResult::Err("x".to_owned())),
            "Err"
        );
    }

    #[test]
    fn the_world_types_are_small_and_copyable() {
        fn copy<T: Copy>() {}
        copy::<FrameId>();
        copy::<ContextWorld>();
        copy::<FrameTarget>();
    }
}
