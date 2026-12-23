/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this whole directory is Mercury's own (lane ext-engine-a, EXT-1/EXT-3). It holds the
// one variant, `ScriptThreadMessage::Mercury`, through which Mercury's lanes send their own
// messages from the constellation to a script thread, so that a lane adds variants in its own
// file here and never in a shared enum. Nothing in upstream Servo refers to it.

//! Messages from the constellation to a script thread, for Mercury's lanes.
//!
//! [`ScriptThreadMessage::Mercury`](crate::ScriptThreadMessage) carries a
//! [`MercuryConstellationToScript`]. Each lane owns one file in this directory and adds its
//! variants, and the payload types they need, only there.
//!
//! The `Debug` implementations in this directory print only the variant path, for example
//! `Ext::ApiResponse`, and never a payload: what a page sent must not reach a log.

mod ext;
mod page;
pub use self::page::PageThreadMsg;
pub use MercuryConstellationToScript as MercuryScriptThreadMsg;

use std::fmt;

use serde::{Deserialize, Serialize};
use strum::IntoStaticStr;

pub use self::ext::*;

/// A message from the constellation to a script thread, grouped by the lane that owns it.
///
/// Sent as [`ScriptThreadMessage::Mercury`](crate::ScriptThreadMessage).
#[derive(Deserialize, IntoStaticStr, Serialize)]
pub enum MercuryConstellationToScript {
    /// User scripts, content scripts and the extension bridge (the `ext` lane).
    Ext(ExtToScriptMsg),
    /// Page lifecycle messages.
    Page(PageThreadMsg),
}

impl MercuryConstellationToScript {
    /// The pipeline the message is for, for the script thread's bookkeeping.
    pub fn pipeline_id(&self) -> Option<servo_base::id::PipelineId> {
        match self {
            Self::Ext(message) => message.pipeline_id(),
            Self::Page(message) => Some(message.pipeline_id()),
        }
    }
}

impl fmt::Debug for MercuryConstellationToScript {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let lane: &'static str = self.into();
        let variant: &'static str = match self {
            Self::Ext(message) => message.into(),
            Self::Page(message) => message.into(),
        };
        write!(formatter, "{lane}::{variant}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_prints_only_the_variant_path() {
        servo_base::id::PipelineNamespace::install(servo_base::id::PipelineNamespaceId(11));
        let message = MercuryConstellationToScript::Ext(ExtToScriptMsg::ApiResponse {
            pipeline_id: servo_base::id::PipelineId::new(),
            world: embedder_traits::ContextWorld::ContentScript,
            extension_id: Some("example".to_owned()),
            call_id: 1,
            result: embedder_traits::ExtensionApiResult::Ok("{\"secret\":true}".to_owned()),
        });
        assert_eq!(format!("{message:?}"), "Ext::ApiResponse");
    }

    #[test]
    fn the_message_crosses_the_process_boundary() {
        fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned + Send + 'static>() {}
        assert_serde::<MercuryConstellationToScript>();
    }
}
