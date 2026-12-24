/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the core lane (the scaffold itself). Add variants (and the payload
// types they need) here only, never in another lane's file or in a shared enum.

use std::fmt;

use serde::{Deserialize, Serialize};
use servo_base::id::PipelineId;
use servo_url::ServoUrl;
use strum::IntoStaticStr;

/// Messages from a script thread to the constellation that belong to no feature lane.
///
/// `Debug` prints only the variant name, never a payload.
#[derive(Deserialize, IntoStaticStr, Serialize)]
pub enum CoreScriptMsg {
    /// Test only: nothing sends it in the product. It lets the scaffold's types be constructed,
    /// serialised and routed in tests while every lane's enum is still empty. The constellation
    /// only traces it.
    Probe(u64),
}

impl fmt::Debug for CoreScriptMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

/// Messages from the embedding layer to the constellation that belong to no feature lane.
///
/// `Debug` prints only the variant name, never a payload.
#[derive(IntoStaticStr)]
pub enum CoreEmbedderMsg {
    /// Test only: nothing sends it in the product. It lets the scaffold's types be constructed
    /// and routed in tests while every lane's enum is still empty. The constellation only traces
    /// it.
    Probe(u64),
    // Mercury: url-clean. Changes the URL of the navigation that the pipeline asked to make and
    // that is waiting for `NavigationRequest::allow`. The constellation applies it only where
    // `may_rewrite` allows (servo-constellation `mercury/core.rs`).
    /// Replace the URL of a pending top-level navigation before it is allowed.
    RewriteNavigation(PipelineId, ServoUrl),
}

impl fmt::Debug for CoreEmbedderMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

// Mercury: shared guard for the constellation rewrite handler.
fn is_http(url: &ServoUrl) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// Whether the embedder may replace the URL of a pending navigation from `method` in a top-level
/// document with `new`. Only a top-level `GET` between two `http(s)` addresses qualifies: a form
/// `POST` keeps its body, and an iframe does not move the page. An https page is never moved to
/// http, and the new address never carries credentials.
pub fn may_rewrite(method: &str, is_top_level: bool, old: &ServoUrl, new: &ServoUrl) -> bool {
    method == "GET"
        && is_top_level
        && is_http(old)
        && is_http(new)
        && !(old.scheme() == "https" && new.scheme() == "http")
        && new.username().is_empty()
        && new.password().is_none()
        && old.as_str() != new.as_str()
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
