// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The `mercury-reader:` protocol handler: Mercury's reader pages.
//!
//! Reader mode turns a page into a clean article ([`mercury_reader::extract`]) and
//! renders it as a complete, script-free HTML document
//! ([`mercury_reader::ReaderPage`]). That document is served from this scheme so
//! that it has an origin of its own rather than running with the article's, and so
//! that nothing is written to disk. The pages made this run are kept on the
//! process-wide shelf in `mercury_reader::shelf`; [`mercury_reader::open_reader_page`]
//! puts one there and returns the URL to navigate to.
//!
//! The handler is not fetchable: a web page may link to a reader URL, but
//! `fetch()` and XMLHttpRequest of the scheme fail, so it cannot read one. It
//! grants no secure context (the page has no script to use one), which also keeps
//! an article's `http` images loading.

use std::future::{Future, ready};
use std::pin::Pin;

use http::HeaderValue;
use http::header::{CACHE_CONTROL, CONTENT_TYPE};
use mercury_reader::{READER_SCHEME, parse_reader_url, reader_shelf};
use servo::ServoUrl;
use servo::protocol_handler::{
    DoneChannel, FetchContext, HttpStatus, NetworkError, ProtocolHandler, ProtocolRegistry,
    Request, ResourceFetchTiming, Response, ResponseBody,
};

struct ReaderHandler;

impl ProtocolHandler for ReaderHandler {
    fn load<'a>(
        &'a self,
        request: &'a mut Request,
        _done_chan: &mut DoneChannel,
        _context: &FetchContext,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
        let url = request.current_url();
        let page = parse_reader_url(url.as_url().as_str()).and_then(|id| reader_shelf().get(id));
        let response = match page {
            Some(page) => reply(url, request, &page),
            None => {
                log::debug!("no reader page at {}", url.as_url());
                Response::network_error(NetworkError::ResourceLoadError(
                    "no reader page".to_owned(),
                ))
            }
        };
        Box::pin(ready(response))
    }

    /// `fetch()` and XMLHttpRequest of the scheme fail: a page cannot read a reader page.
    fn is_fetchable(&self) -> bool {
        false
    }

    /// No secure context is granted; the page has no script that could use one.
    fn is_secure(&self) -> bool {
        false
    }
}

fn reply(url: ServoUrl, request: &Request, page: &str) -> Response {
    let mut response = Response::new(url, ResourceFetchTiming::new(request.timing_type()));
    response.status = HttpStatus::new_raw(200, b"OK".to_vec());
    response.headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response
        .headers
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    *response.body.lock() = ResponseBody::Done(page.as_bytes().to_vec());
    response
}

/// Adds the reader protocol to `registry`.
pub(crate) fn register(registry: &mut ProtocolRegistry) {
    if let Err(error) = registry.register(READER_SCHEME, ReaderHandler) {
        log::error!("could not register {READER_SCHEME}: {error:?}");
    }
}
