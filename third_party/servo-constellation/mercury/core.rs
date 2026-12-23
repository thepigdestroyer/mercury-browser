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

// Mercury: url-clean. See `rewrite_pending_navigation`.
fn is_http(url: &ServoUrl) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// Whether the embedder may replace the URL of a pending navigation from `method` in a top-level
/// document with `new`. Only a top-level `GET` between two `http(s)` addresses qualifies: a form
/// `POST` keeps its body, and an iframe does not move the page. An https page is never moved to
/// http, and the new address never carries credentials.
fn may_rewrite(method: &str, is_top_level: bool, old: &ServoUrl, new: &ServoUrl) -> bool {
    method == "GET"
        && is_top_level
        && is_http(old)
        && is_http(new)
        && !(old.scheme() == "https" && new.scheme() == "http")
        && new.username().is_empty()
        && new.password().is_none()
        && old.as_str() != new.as_str()
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn url(input: &str) -> ServoUrl {
        ServoUrl::parse(input).expect("a test URL parses")
    }

    #[test]
    fn a_top_level_get_between_http_addresses_may_be_rewritten() {
        assert!(may_rewrite(
            "GET",
            true,
            &url("https://click.example/r?q=1"),
            &url("https://news.example/a")
        ));
    }

    #[test]
    fn a_post_is_never_rewritten() {
        assert!(!may_rewrite(
            "POST",
            true,
            &url("https://form.example/submit?utm_source=x"),
            &url("https://form.example/submit")
        ));
    }

    #[test]
    fn an_iframe_is_never_rewritten() {
        assert!(!may_rewrite(
            "GET",
            false,
            &url("https://ad.example/r?utm_source=x"),
            &url("https://ad.example/r")
        ));
    }

    #[test]
    fn a_non_http_address_is_never_rewritten() {
        assert!(!may_rewrite(
            "GET",
            true,
            &url("file:///tmp/a.html"),
            &url("https://news.example/a")
        ));
        assert!(!may_rewrite(
            "GET",
            true,
            &url("https://news.example/a"),
            &url("about:blank")
        ));
    }

    #[test]
    fn an_https_address_is_never_rewritten_to_http() {
        assert!(!may_rewrite(
            "GET",
            true,
            &url("https://click.example/r?q=1"),
            &url("http://news.example/a")
        ));
        assert!(may_rewrite(
            "GET",
            true,
            &url("http://click.example/r?q=1"),
            &url("http://news.example/a")
        ));
    }

    #[test]
    fn an_address_with_credentials_is_never_rewritten_to() {
        assert!(!may_rewrite(
            "GET",
            true,
            &url("https://click.example/r?q=1"),
            &url("https://user:pass@news.example/a")
        ));
        assert!(!may_rewrite(
            "GET",
            true,
            &url("https://click.example/r?q=1"),
            &url("https://user@news.example/a")
        ));
    }

    #[test]
    fn an_unchanged_address_is_not_a_rewrite() {
        assert!(!may_rewrite(
            "GET",
            true,
            &url("https://news.example/a"),
            &url("https://news.example/a")
        ));
    }
}
