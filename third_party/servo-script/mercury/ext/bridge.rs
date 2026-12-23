/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EE24, the bridge's engine side). It delivers the
// constellation's messages to the bridge of a document or world and evaluates scripts in an
// isolated world, reporting through the existing evaluation path.

use js::context::JSContext;
use js::jsval::UndefinedValue;
use script_bindings::root::DomRoot;
use script_traits::{ExtToScriptMsg, MercuryConstellationToScript};
use servo_base::id::PipelineId;
use servo_constellation_traits::ScriptToConstellationMessage;

use crate::dom::globalscope::GlobalScope;
use crate::dom::mercuryextensionbridge::MercuryExtensionBridge;
use crate::dom::window::Window;
use crate::event_loop::script_thread::ScriptThread;
use crate::event_loop::webdriver_handlers::jsval_to_webdriver;
use crate::mercury::ext::world::world_for;
use crate::realms::enter_auto_realm;
use embedder_traits::{ContextWorld, JavaScriptEvaluationError};

/// Handle one `ScriptThreadMessage::Mercury` message.
pub(crate) fn handle_constellation_message(
    cx: &mut JSContext,
    message: MercuryConstellationToScript,
) {
    match message {
        MercuryConstellationToScript::Ext(message) => match message {
            ExtToScriptMsg::ApiResponse {
                pipeline_id,
                world,
                extension_id,
                call_id,
                result,
            } => {
                if let Some(bridge) = find_bridge(pipeline_id, world, extension_id.as_deref()) {
                    bridge.answer(cx, call_id, result);
                } else {
                    log::debug!("ext: an answer for a document that is gone was dropped");
                }
            }
            ExtToScriptMsg::DispatchEvent {
                pipeline_id,
                world,
                extension_id,
                name,
                payload_json,
            } => {
                if let Some(bridge) = find_bridge(pipeline_id, world, extension_id.as_deref()) {
                    bridge.dispatch_event(cx, &name, &payload_json);
                } else {
                    log::debug!("ext: an event for a document that is gone was dropped");
                }
            }
            ExtToScriptMsg::EvaluateInWorld {
                pipeline_id,
                extension_id,
                evaluation_id,
                script,
                ..
            } => {
                evaluate_in_world(cx, pipeline_id, &extension_id, evaluation_id, script);
            }
        },
    }
}

/// The bridge of `pipeline_id`'s document: the content-script world's when `world` is
/// `ContentScript` (the extension's world), else the page's own.
fn find_bridge(
    pipeline_id: PipelineId,
    world: ContextWorld,
    extension_id: Option<&str>,
) -> Option<DomRoot<MercuryExtensionBridge>> {
    let window = window_for(pipeline_id)?;
    match world {
        ContextWorld::Page => window.extension_bridge().get(),
        ContextWorld::ContentScript => {
            let extension_id = extension_id?;
            let worlds = window.content_script_globals().borrow();
            worlds
                .iter()
                .find(|(id, _)| id == extension_id)
                .and_then(|(_, world)| world.bridge().get())
        }
    }
}

fn window_for(pipeline_id: PipelineId) -> Option<DomRoot<Window>> {
    let document = ScriptThread::find_document(pipeline_id)?;
    Some(DomRoot::from_ref(document.window()))
}

/// Evaluate `script` in `extension_id`'s world of the document and report the result on the
/// existing `FinishJavaScriptEvaluation` path.
fn evaluate_in_world(
    cx: &mut JSContext,
    pipeline_id: PipelineId,
    extension_id: &str,
    evaluation_id: embedder_traits::JavaScriptEvaluationId,
    script: String,
) {
    let Some(window) = window_for(pipeline_id) else {
        log::debug!("ext: an evaluation for a document that is gone was dropped");
        return;
    };
    let send =
        |global_scope: &GlobalScope,
         result: Result<embedder_traits::JSValue, JavaScriptEvaluationError>| {
            let _ = global_scope.script_to_constellation_chan().send(
                ScriptToConstellationMessage::FinishJavaScriptEvaluation(evaluation_id, result),
            );
        };

    let Some(world) = world_for(cx, &window, extension_id) else {
        send(
            window.as_global_scope(),
            Err(JavaScriptEvaluationError::InternalError),
        );
        return;
    };
    let global_scope = world.as_global_scope();
    let mut realm = enter_auto_realm(cx, global_scope);
    let cx = &mut realm.current_realm();
    rooted!(&in(cx) let mut return_value = UndefinedValue());
    if let Err(error) = global_scope.evaluate_js_on_global(
        cx,
        script.into(),
        "",
        None,
        Some(return_value.handle_mut()),
    ) {
        send(global_scope, Err(error));
        return;
    }
    send(
        global_scope,
        jsval_to_webdriver(cx, global_scope, return_value.handle()),
    );
}

/// The bridge of an extension page (`mercury-extension://`), installed on its window.
pub(crate) fn install_for_window(cx: &mut JSContext, window: &Window) {
    if window.as_global_scope().get_url().scheme() != "mercury-extension" {
        return;
    }
    if window.extension_bridge().get().is_some() {
        return;
    }
    let host = window
        .as_global_scope()
        .get_url()
        .host_str()
        .unwrap_or("")
        .to_owned();
    let mut realm = enter_auto_realm(cx, window.as_global_scope());
    let cx = &mut realm.current_realm();
    let bridge = MercuryExtensionBridge::install(cx, window.as_global_scope(), false, Some(host));
    window.extension_bridge().set(Some(&bridge));
}
