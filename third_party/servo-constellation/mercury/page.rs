/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the page lane. Implement handlers here only.

use std::cell::RefCell;
use std::collections::HashMap;

use embedder_traits::{MercuryEmbedderMsg, OpenHints, PageMsg, WakeLockDelegate, WakeLockType};
use layout_api::ScriptThreadFactory;
use log::warn;
use script_traits::{
    DiscardBrowsingContext, MercuryScriptThreadMsg, PageThreadMsg, ScriptThreadMessage,
};
use servo_base::id::{BrowsingContextId, PipelineId, WebViewId};
use servo_constellation_traits::{
    LoadData, NavigationHistoryBehavior, PageEmbedderMsg, PageScriptMsg,
    ServiceWorkerManagerFactory, TargetSnapshotParams, WakeLockLedger, apply_scripts_policy,
};

use crate::constellation::{Constellation, ExitPipelineMode};
use crate::embedder::ConstellationToEmbedderMsg;

/// The most unload questions kept waiting for a page's answer.
const MAX_PENDING_UNLOADS: usize = 64;

thread_local! {
    /// The pipeline that each open unload question (by request id) was asked of.
    static PENDING_UNLOADS: RefCell<HashMap<u64, PipelineId>> = RefCell::new(HashMap::new());
    /// The screen wake locks held by each pipeline.
    static WAKE_LOCKS: RefCell<WakeLockLedger> = RefCell::new(WakeLockLedger::default());
}

/// Acquires the screen wake lock of `pipeline_id` when it is the first lock of all pipelines and
/// the pipeline is still alive. A late acquire from a pipeline that has exited is ignored: no
/// message will ever release it again.
fn acquire_screen_wake_lock(
    ledger: &mut WakeLockLedger,
    provider: &dyn WakeLockDelegate,
    pipeline_id: PipelineId,
    pipeline_alive: bool,
) {
    if !pipeline_alive {
        return warn!("{pipeline_id}: screen wake lock acquired after the pipeline exited");
    }
    if ledger.acquire(pipeline_id) &&
        let Err(error) = provider.acquire(WakeLockType::Screen)
    {
        warn!("Failed to acquire screen wake lock: {error}");
    }
}

/// Releases one screen wake lock of `pipeline_id`, releasing the provider on the last lock.
fn release_screen_wake_lock(
    ledger: &mut WakeLockLedger,
    provider: &dyn WakeLockDelegate,
    pipeline_id: PipelineId,
) {
    if ledger.release(pipeline_id) &&
        let Err(error) = provider.release(WakeLockType::Screen)
    {
        warn!("Failed to release screen wake lock: {error}");
    }
}

/// Drops every screen wake lock of an exited pipeline, releasing the provider if it held any.
fn release_screen_wake_locks_of_pipeline(
    ledger: &mut WakeLockLedger,
    provider: &dyn WakeLockDelegate,
    pipeline_id: PipelineId,
) {
    if ledger.pipeline_gone(pipeline_id) &&
        let Err(error) = provider.release(WakeLockType::Screen)
    {
        warn!("Failed to release screen wake lock: {error}");
    }
}

impl<STF, SWF> Constellation<STF, SWF>
where
    STF: ScriptThreadFactory,
    SWF: ServiceWorkerManagerFactory,
{
    /// Handle a message of the `page` lane from the embedding layer.
    pub(super) fn handle_page_embedder_message(&mut self, message: PageEmbedderMsg) {
        match message {
            PageEmbedderMsg::StopLoading(webview_id) => self.handle_page_stop_loading(webview_id),
            PageEmbedderMsg::PermitUnload {
                webview_id,
                request_id,
                reason: _,
            } => self.handle_page_permit_unload(webview_id, request_id),
            PageEmbedderMsg::ReloadBypassingCache(webview_id) => {
                let Some(pipeline_id) = self.top_level_pipeline_of(webview_id) else {
                    return warn!("{}: ReloadBypassingCache for unknown browsing context", webview_id);
                };
                self.send_page_thread_message(
                    pipeline_id,
                    PageThreadMsg::ReloadBypassingCache(pipeline_id),
                    "ReloadBypassingCache",
                );
            }
            PageEmbedderMsg::LoadWithPolicy {
                webview_id,
                url_request,
                scripts_allowed,
            } => {
                let mut load_data = LoadData::new_for_new_unrelated_webview(url_request.url);
                if !url_request.headers.is_empty() {
                    load_data.headers.extend(url_request.headers);
                }
                // The policy goes in both places: the creation flags of the new document and the
                // target snapshot flags of the navigation (spec D2).
                load_data.creation_sandboxing_flag_set =
                    apply_scripts_policy(load_data.creation_sandboxing_flag_set, scripts_allowed);
                let Some(pipeline_id) = self.top_level_pipeline_of(webview_id) else {
                    return warn!(
                        "{}: LoadWithPolicy for unknown browsing context",
                        webview_id
                    );
                };
                let target_snapshot_params = TargetSnapshotParams {
                    sandboxing_flags: apply_scripts_policy(
                        TargetSnapshotParams::default().sandboxing_flags,
                        scripts_allowed,
                    ),
                    ..TargetSnapshotParams::default()
                };
                self.load_url(
                    webview_id,
                    pipeline_id,
                    load_data,
                    NavigationHistoryBehavior::Push,
                    target_snapshot_params,
                );
            }
            PageEmbedderMsg::AllowNavigationWithPolicy {
                pipeline_id,
                scripts_allowed,
            } => self.handle_page_allow_navigation(pipeline_id, scripts_allowed),
        }
    }

    /// Handle a message of the `page` lane from the script thread of `source_pipeline_id` in
    /// `webview_id`.
    pub(super) fn handle_page_script_message(
        &mut self,
        _webview_id: WebViewId,
        source_pipeline_id: PipelineId,
        message: PageScriptMsg,
    ) {
        match message {
            PageScriptMsg::UnloadChecked {
                request_id,
                allowed,
            } => {
                let asked_of =
                    PENDING_UNLOADS.with(|pending| pending.borrow_mut().remove(&request_id));
                if asked_of != Some(source_pipeline_id) {
                    return warn!("{}: UnloadChecked for unknown request", source_pipeline_id);
                }
                let Some(webview_id) = self
                    .pipelines
                    .get(&source_pipeline_id)
                    .map(|p| p.webview_id)
                else {
                    return;
                };
                self.constellation_to_embedder_proxy
                    .send(ConstellationToEmbedderMsg::Mercury(
                        Some(webview_id),
                        MercuryEmbedderMsg::Page(PageMsg::UnloadPermission {
                            request_id,
                            allowed,
                        }),
                    ));
            }
        }
    }

    /// Forward the open hints of an auxiliary webview request to the embedder.
    pub(crate) fn mercury_send_open_hints(&mut self, opener: WebViewId, hints: OpenHints) {
        self.constellation_to_embedder_proxy
            .send(ConstellationToEmbedderMsg::Mercury(
                Some(opener),
                MercuryEmbedderMsg::Page(PageMsg::OpenWebViewRequested(hints)),
            ));
    }

    /// Count a screen wake lock of `pipeline_id`.
    pub(crate) fn mercury_wake_lock_acquire(&mut self, pipeline_id: PipelineId) {
        let pipeline_alive = self.pipelines.contains_key(&pipeline_id);
        WAKE_LOCKS.with(|ledger| {
            acquire_screen_wake_lock(
                &mut ledger.borrow_mut(),
                &*self.wake_lock_provider,
                pipeline_id,
                pipeline_alive,
            );
        });
    }

    /// Count the release of a screen wake lock of `pipeline_id`.
    pub(crate) fn mercury_wake_lock_release(&mut self, pipeline_id: PipelineId) {
        WAKE_LOCKS.with(|ledger| {
            release_screen_wake_lock(
                &mut ledger.borrow_mut(),
                &*self.wake_lock_provider,
                pipeline_id,
            );
        });
    }

    /// Drop the wake locks of an exited pipeline; the display sleeps when none are left.
    pub(crate) fn mercury_wake_lock_pipeline_gone(&mut self, pipeline_id: PipelineId) {
        WAKE_LOCKS.with(|ledger| {
            release_screen_wake_locks_of_pipeline(
                &mut ledger.borrow_mut(),
                &*self.wake_lock_provider,
                pipeline_id,
            );
        });
    }

    /// Report a refused navigation of `pipeline_id`, when it is the top-level document.
    pub(crate) fn mercury_navigation_refused(
        &mut self,
        pipeline_id: PipelineId,
        webview_id: WebViewId,
    ) {
        let is_top_level = self
            .browsing_contexts
            .get(&BrowsingContextId::from(webview_id))
            .is_some_and(|ctx| ctx.pipeline_id == pipeline_id);
        if is_top_level {
            self.send_page_thread_message(
                pipeline_id,
                PageThreadMsg::NavigationRefused(pipeline_id),
                "NavigationRefused",
            );
        }
    }

    fn handle_page_stop_loading(&mut self, webview_id: WebViewId) {
        let Some(pipeline_id) = self.top_level_pipeline_of(webview_id) else {
            return warn!("{}: StopLoading for unknown browsing context", webview_id);
        };
        let pending = self
            .webviews
            .get_mut(&webview_id)
            .map(|webview| {
                webview.remove_pending_changes_for_browsing_context_id(BrowsingContextId::from(
                    webview_id,
                ))
            })
            .unwrap_or_default();

        let had_pending_navigation = !pending.is_empty();
        for change in pending {
            self.close_pipeline(
                change.new_pipeline_id,
                DiscardBrowsingContext::No,
                ExitPipelineMode::Normal,
            );
        }
        if !had_pending_navigation {
            self.send_page_thread_message(
                pipeline_id,
                PageThreadMsg::StopLoading(pipeline_id),
                "StopLoading",
            );
        }
        self.constellation_to_embedder_proxy
            .send(ConstellationToEmbedderMsg::Mercury(
                Some(webview_id),
                MercuryEmbedderMsg::Page(PageMsg::LoadStopped {
                    had_pending_navigation,
                }),
            ));
    }

    fn handle_page_permit_unload(&mut self, webview_id: WebViewId, request_id: u64) {
        let Some(pipeline_id) = self.top_level_pipeline_of(webview_id) else {
            return warn!("{}: PermitUnload for unknown browsing context", webview_id);
        };
        let full = PENDING_UNLOADS.with(|pending| pending.borrow().len() >= MAX_PENDING_UNLOADS);
        if full {
            return warn!("{}: too many unload questions open", webview_id);
        }
        PENDING_UNLOADS.with(|pending| pending.borrow_mut().insert(request_id, pipeline_id));
        self.send_page_thread_message(
            pipeline_id,
            PageThreadMsg::PermitUnload {
                pipeline_id,
                request_id,
            },
            "PermitUnload",
        );
    }

    fn handle_page_allow_navigation(&mut self, pipeline_id: PipelineId, scripts_allowed: bool) {
        let Some(pending) = self.pending_approval_navigations.remove(&pipeline_id) else {
            return warn!(
                "{}: AllowNavigationWithPolicy for unknown request",
                pipeline_id
            );
        };
        let Some(webview_id) = self.pipelines.get(&pipeline_id).map(|p| p.webview_id) else {
            return warn!("{}: Attempted to navigate after closure", pipeline_id);
        };
        let mut target_snapshot_params = pending.target_snapshot_params;
        target_snapshot_params.sandboxing_flags =
            apply_scripts_policy(target_snapshot_params.sandboxing_flags, scripts_allowed);
        self.load_url(
            webview_id,
            pipeline_id,
            pending.load_data,
            pending.history_behaviour,
            target_snapshot_params,
        );
    }

    /// The active document of the top-level browsing context of `webview_id`.
    fn top_level_pipeline_of(&self, webview_id: WebViewId) -> Option<PipelineId> {
        self.browsing_contexts
            .get(&BrowsingContextId::from(webview_id))
            .map(|ctx| ctx.pipeline_id)
    }

    fn send_page_thread_message(
        &self,
        pipeline_id: PipelineId,
        message: PageThreadMsg,
        name: &str,
    ) {
        if let Some(pipeline) = self.pipelines.get(&pipeline_id) {
            let _ = pipeline.event_loop.send(ScriptThreadMessage::Mercury(
                MercuryScriptThreadMsg::Page(message),
            ));
        } else {
            warn!("{}: {} for unknown pipeline", pipeline_id, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use servo_base::id::{PipelineNamespace, PipelineNamespaceId};

    use super::*;

    fn pipelines<const N: usize>() -> [PipelineId; N] {
        PipelineNamespace::install(PipelineNamespaceId(3));
        std::array::from_fn(|_| PipelineId::new())
    }

    #[derive(Default)]
    struct FakeWakeLock {
        acquires: AtomicUsize,
        releases: AtomicUsize,
    }

    impl WakeLockDelegate for FakeWakeLock {
        fn acquire(&self, _type: WakeLockType) -> Result<(), Box<dyn std::error::Error>> {
            self.acquires.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn release(&self, _type: WakeLockType) -> Result<(), Box<dyn std::error::Error>> {
            self.releases.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn the_final_release_calls_the_provider_once() {
        let provider = FakeWakeLock::default();
        let mut ledger = WakeLockLedger::default();
        let [a, b] = pipelines();

        acquire_screen_wake_lock(&mut ledger, &provider, a, true);
        acquire_screen_wake_lock(&mut ledger, &provider, b, true);
        assert_eq!(provider.acquires.load(Ordering::SeqCst), 1);

        release_screen_wake_lock(&mut ledger, &provider, a);
        assert_eq!(provider.releases.load(Ordering::SeqCst), 0);
        release_screen_wake_lock(&mut ledger, &provider, b);
        assert_eq!(provider.releases.load(Ordering::SeqCst), 1);
        // A stale release does not release the provider again.
        release_screen_wake_lock(&mut ledger, &provider, b);
        assert_eq!(provider.releases.load(Ordering::SeqCst), 1);
        assert_eq!(ledger.total(), 0);
    }

    #[test]
    fn a_late_acquire_after_the_pipeline_exited_is_ignored() {
        let provider = FakeWakeLock::default();
        let mut ledger = WakeLockLedger::default();
        let [a] = pipelines();

        acquire_screen_wake_lock(&mut ledger, &provider, a, true);
        release_screen_wake_locks_of_pipeline(&mut ledger, &provider, a);
        assert_eq!(provider.releases.load(Ordering::SeqCst), 1);

        // The pipeline-exit message was handled before its queued acquire arrived.
        acquire_screen_wake_lock(&mut ledger, &provider, a, false);
        assert_eq!(provider.acquires.load(Ordering::SeqCst), 1);
        assert_eq!(provider.releases.load(Ordering::SeqCst), 1);
        assert_eq!(ledger.total(), 0);
    }
}
