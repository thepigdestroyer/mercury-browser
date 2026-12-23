/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the page lane. Add variants (and the payload types they need) here
// only, never in another lane's file or in a shared enum.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use content_security_policy::sandboxing_directive::SandboxingFlagSet;
use embedder_traits::{UnloadReason, UrlRequest};
use serde::{Deserialize, Serialize};
use servo_base::id::{PipelineId, WebViewId};
use strum::IntoStaticStr;

/// How long a page may keep an unload question open before Mercury lets it unload.
pub const UNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// Messages from a script thread to the constellation for the `page` lane.
#[derive(Deserialize, IntoStaticStr, Serialize)]
pub enum PageScriptMsg {
    UnloadChecked {
        request_id: u64,
        allowed: bool,
    },
    /// The constellation's timer for `request_id` fired before the page answered; sent by the
    /// constellation to itself over the script channel.
    UnloadTimeout {
        request_id: u64,
    },
}

impl fmt::Debug for PageScriptMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

/// Messages from the embedding layer to the constellation for the `page` lane.
#[derive(IntoStaticStr)]
pub enum PageEmbedderMsg {
    StopLoading(WebViewId),
    PermitUnload {
        webview_id: WebViewId,
        request_id: u64,
        reason: UnloadReason,
    },
    ReloadBypassingCache(WebViewId),
    LoadWithPolicy {
        webview_id: WebViewId,
        url_request: UrlRequest,
        scripts_allowed: bool,
    },
    AllowNavigationWithPolicy {
        pipeline_id: PipelineId,
        scripts_allowed: bool,
    },
}

impl fmt::Debug for PageEmbedderMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

/// The sandboxing flags of a browsing context, with the scripts flag set when scripts are not
/// allowed. Unchanged when they are allowed.
pub fn apply_scripts_policy(flags: SandboxingFlagSet, scripts_allowed: bool) -> SandboxingFlagSet {
    if scripts_allowed {
        flags
    } else {
        flags | SandboxingFlagSet::SANDBOXED_SCRIPTS_BROWSING_CONTEXT_FLAG
    }
}

/// The screen wake locks held by each pipeline.
#[derive(Default)]
pub struct WakeLockLedger {
    per_pipeline: HashMap<PipelineId, u32>,
}

impl WakeLockLedger {
    /// Counts one more lock of `pipeline`. Returns `true` when it is the first lock of all pipelines.
    pub fn acquire(&mut self, pipeline: PipelineId) -> bool {
        let was_idle = self.total() == 0;
        *self.per_pipeline.entry(pipeline).or_insert(0) += 1;
        was_idle
    }

    /// Drops one lock of `pipeline`. Returns `true` when it was the last lock of all pipelines.
    /// A release with no lock held is ignored and returns `false`.
    pub fn release(&mut self, pipeline: PipelineId) -> bool {
        let Some(count) = self.per_pipeline.get_mut(&pipeline) else {
            return false;
        };
        *count -= 1;
        if *count == 0 {
            self.per_pipeline.remove(&pipeline);
        }
        self.total() == 0
    }

    /// Drops every lock of `pipeline`, which has closed or crashed. Returns `true` when all locks
    /// are now gone and some were held.
    pub fn pipeline_gone(&mut self, pipeline: PipelineId) -> bool {
        let had_locks = self.per_pipeline.remove(&pipeline).is_some();
        had_locks && self.total() == 0
    }

    /// The number of locks held by all pipelines.
    pub fn total(&self) -> u32 {
        self.per_pipeline.values().sum()
    }
}

/// The unload questions asked of pages, by request id (the embedder assigns the ids). The clock is
/// passed in, so the tracker is testable without sleeping.
#[derive(Default)]
pub struct UnloadTracker {
    /// Keyed by the pipeline asked and the request id: request ids need only be unique per
    /// webview, and the pipeline is the asker that must also send the answer.
    pending: HashMap<(PipelineId, u64), (WebViewId, Duration)>,
}

impl UnloadTracker {
    /// Records the question `request_id` about `webview`, asked of `pipeline` at time `now`.
    /// Returns `false` when the pipeline already has that id open, so the first question is kept.
    pub fn begin(
        &mut self,
        webview: WebViewId,
        request_id: u64,
        pipeline: PipelineId,
        now: Duration,
    ) -> bool {
        let entry = self.pending.entry((pipeline, request_id));
        match entry {
            std::collections::hash_map::Entry::Occupied(_) => false,
            std::collections::hash_map::Entry::Vacant(vacant) => {
                vacant.insert((webview, now));
                true
            }
        }
    }

    /// Answers the question `request_id` if `pipeline` is the one it was asked of, and returns the
    /// webview it was asked of. An answer from another pipeline, or for an unknown or answered id,
    /// removes nothing and returns `None`.
    pub fn finish(&mut self, request_id: u64, pipeline: PipelineId) -> Option<WebViewId> {
        self.pending
            .remove(&(pipeline, request_id))
            .map(|(webview, _)| webview)
    }

    /// Removes and returns the questions asked more than [`UNLOAD_TIMEOUT`] before `now`, by
    /// request id.
    pub fn expired(&mut self, now: Duration) -> Vec<(u64, WebViewId, PipelineId)> {
        let keys: Vec<(PipelineId, u64)> = self
            .pending
            .iter()
            .filter(|(_, (_, asked))| now.saturating_sub(*asked) > UNLOAD_TIMEOUT)
            .map(|(key, _)| *key)
            .collect();
        let mut expired: Vec<(u64, WebViewId, PipelineId)> = keys
            .into_iter()
            .filter_map(|(pipeline, request_id)| {
                self.pending
                    .remove(&(pipeline, request_id))
                    .map(|(webview, _)| (request_id, webview, pipeline))
            })
            .collect();
        expired.sort_unstable_by_key(|(request_id, _, _)| *request_id);
        expired
    }

    /// Removes and returns the questions asked of `pipeline`, which has exited, by request id.
    pub fn pipeline_gone(&mut self, pipeline: PipelineId) -> Vec<(u64, WebViewId)> {
        let keys: Vec<(PipelineId, u64)> = self
            .pending
            .keys()
            .filter(|(asked_of, _)| *asked_of == pipeline)
            .copied()
            .collect();
        let mut gone: Vec<(u64, WebViewId)> = keys
            .into_iter()
            .filter_map(|(pipeline, request_id)| {
                self.pending
                    .remove(&(pipeline, request_id))
                    .map(|(webview, _)| (request_id, webview))
            })
            .collect();
        gone.sort_unstable_by_key(|(request_id, _)| *request_id);
        gone
    }

    /// The number of open questions.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether no question is open.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Drops every open question without answering it (the constellation owning them is gone).
    pub fn clear(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use servo_base::id::{BrowsingContextId, PipelineNamespace, PipelineNamespaceId, WebViewId};

    use super::*;

    thread_local! {
        static NAMESPACE_INSTALLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Installs the test namespace once per test thread: `PipelineNamespace::install` asserts it
    /// was not installed yet, and every test runs on its own thread.
    fn install_namespace() {
        NAMESPACE_INSTALLED.with(|installed| {
            if installed.get() {
                return;
            }
            PipelineNamespace::install(PipelineNamespaceId(7));
            installed.set(true);
        });
    }

    fn pipeline() -> PipelineId {
        install_namespace();
        PipelineId::new()
    }

    fn webview() -> WebViewId {
        install_namespace();
        WebViewId::mock_for_testing(BrowsingContextId::new())
    }

    #[test]
    fn apply_scripts_policy_adds_flag_only_when_blocked() {
        let flags = SandboxingFlagSet::SANDBOXED_ORIGIN_BROWSING_CONTEXT_FLAG;
        assert_eq!(apply_scripts_policy(flags, true), flags);
        assert!(
            apply_scripts_policy(flags, false)
                .contains(SandboxingFlagSet::SANDBOXED_SCRIPTS_BROWSING_CONTEXT_FLAG)
        );
        assert!(
            apply_scripts_policy(flags, false)
                .contains(SandboxingFlagSet::SANDBOXED_ORIGIN_BROWSING_CONTEXT_FLAG)
        );
    }

    #[test]
    fn ledger_counts_per_pipeline() {
        let a = pipeline();
        let b = pipeline();
        let mut ledger = WakeLockLedger::default();

        assert!(ledger.acquire(a));
        assert!(!ledger.acquire(b));
        assert_eq!(ledger.total(), 2);
        assert!(!ledger.release(a));
        assert!(ledger.release(b));
        assert_eq!(ledger.total(), 0);
        assert!(!ledger.release(b));

        ledger.acquire(a);
        ledger.acquire(a);
        assert!(!ledger.pipeline_gone(b));
        assert!(ledger.pipeline_gone(a));
        assert_eq!(ledger.total(), 0);
    }

    #[test]
    fn tracker_answers_only_the_pipeline_asked() {
        let webview = webview();
        let asked = pipeline();
        let other = pipeline();
        let mut tracker = UnloadTracker::default();

        assert!(tracker.begin(webview, 1, asked, Duration::from_secs(0)));
        // The same pipeline cannot open the same id twice.
        assert!(!tracker.begin(webview, 1, asked, Duration::from_secs(1)));
        // An answer from another pipeline removes nothing.
        assert_eq!(tracker.finish(1, other), None);
        assert_eq!(tracker.len(), 1);
        assert_eq!(tracker.finish(1, asked), Some(webview));
        assert_eq!(tracker.finish(1, asked), None);
        assert!(tracker.is_empty());
    }

    #[test]
    fn tracker_keeps_request_ids_of_different_webviews_apart() {
        // The embedder numbers requests per webview, so id 1 can be open in two of them.
        let first_webview = webview();
        let second_webview = webview();
        let first = pipeline();
        let second = pipeline();
        let mut tracker = UnloadTracker::default();

        assert!(tracker.begin(first_webview, 1, first, Duration::from_secs(0)));
        assert!(tracker.begin(second_webview, 1, second, Duration::from_secs(0)));
        assert_eq!(tracker.len(), 2);
        assert_eq!(tracker.finish(1, second), Some(second_webview));
        assert_eq!(tracker.finish(1, first), Some(first_webview));
    }

    #[test]
    fn tracker_expires_after_the_timeout() {
        let webview = webview();
        let pipeline = pipeline();
        let mut tracker = UnloadTracker::default();
        assert!(tracker.begin(webview, 4, pipeline, Duration::from_secs(10)));

        assert!(tracker.expired(Duration::from_secs(40)).is_empty());
        let expired = tracker.expired(Duration::from_secs(41));
        assert_eq!(expired, vec![(4, webview, pipeline)]);
        assert!(tracker.expired(Duration::from_secs(90)).is_empty());
    }

    #[test]
    fn tracker_drops_the_questions_of_an_exited_pipeline() {
        let webview = webview();
        let gone = pipeline();
        let alive = pipeline();
        let mut tracker = UnloadTracker::default();
        tracker.begin(webview, 1, gone, Duration::from_secs(0));
        tracker.begin(webview, 2, alive, Duration::from_secs(0));
        tracker.begin(webview, 3, gone, Duration::from_secs(0));

        assert_eq!(
            tracker.pipeline_gone(gone),
            vec![(1, webview), (3, webview)]
        );
        assert_eq!(tracker.len(), 1);
        assert_eq!(tracker.finish(2, alive), Some(webview));

        tracker.begin(webview, 4, alive, Duration::from_secs(0));
        tracker.clear();
        assert!(tracker.is_empty());
    }

    #[test]
    fn page_embedder_debug_names_only() {
        let message = PageEmbedderMsg::PermitUnload {
            webview_id: webview(),
            request_id: 3,
            reason: UnloadReason::Quit,
        };
        assert_eq!(format!("{message:?}"), "PermitUnload");
        let message = PageScriptMsg::UnloadChecked {
            request_id: 3,
            allowed: true,
        };
        assert_eq!(format!("{message:?}"), "UnloadChecked");
        let message = PageScriptMsg::UnloadTimeout { request_id: 3 };
        assert_eq!(format!("{message:?}"), "UnloadTimeout");
    }
}
