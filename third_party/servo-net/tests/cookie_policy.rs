// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: tests for third-party cookies blocked, SameSite enforced and Sec-GPC sent; see net_policy.rs and
// mercury_cookies.rs.

//! Third-party cookie blocking, SameSite and Global Privacy Control, end to end through the fetch path.
//!
//! Each test starts a local server that records what it was sent (`Cookie`, `Sec-GPC`) and answers with the
//! `Set-Cookie` lines and redirects the test asks for in the URL. A request is built by hand as script
//! would build it: a client whose partition key is the top-level site, an origin (the document that made it),
//! a mode and a destination. The server is reached as `localhost` and as `127.0.0.1`, two different sites,
//! so no host table is needed; the page the request is "made from" is only an origin and is never contacted.
//!
//! The groups, in order: the third-party rules for `Cookie` and `Set-Cookie`; the web view record that a
//! top-level navigation writes; SameSite for sending and for storing; `Sec-GPC`; the messages of the
//! resource thread (`document.cookie` and `cookieStore`); and the policy that does nothing. The last test
//! scans `http_loader.rs` and fails if a cookie is attached or stored outside the policy check.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use http::header::{self, HeaderValue};
use http::{Method, StatusCode};
use http_body_util::combinators::BoxBody;
use hyper::body::{Bytes, Incoming};
use hyper::{Request as HyperRequest, Response as HyperResponse};
use hyper_serde::Serde;
use net::connector::CACertificates;
use net::fetch::methods::FetchContext;
use net::net_policy::{NetPolicy, Party};
use net::protocols::ProtocolRegistry;
use net::resource_thread::new_core_resource_thread;
use net::test_util::Server;
use net_traits::request::{CredentialsMode, Referrer, RequestBuilder, RequestMode};
use net_traits::response::Response;
use net_traits::{
    CookieAsyncResponse, CookieData, CookieSource, CoreResourceMsg, CoreResourceThread,
};
use parking_lot::Mutex;
use profile_traits::mem::ProfilerChan as MemProfilerChan;
use profile_traits::time::ProfilerChan;
use servo_base::generic_channel::{self, GenericCallback, GenericReceiver};
use servo_base::id::{
    CookieStoreId, Index, PipelineNamespaceId, TEST_PIPELINE_ID, TEST_WEBVIEW_ID, WebViewId,
};

use crate::net_policy::{
    PROCESS_POLICY_LOCK, claim, client, navigation, nested_navigation,
    nested_navigation_without_key, origin_of, parse, script_navigation_from_opaque_origin, site_of,
    subresource, top_level_navigation, web_view, worker_request,
};
use crate::{
    create_generic_embedder_proxy, fetch_with_context, make_body, make_server, make_ssl_server,
    new_fetch_context,
};

// ---------------------------------------------------------------------------------------------------
// The server and the helpers.
// ---------------------------------------------------------------------------------------------------

/// The page a request is made from. Only its origin and its site matter; nothing listens there.
const PAGE_LOCALHOST: &str = "http://localhost:1/";
const PAGE_LOOPBACK: &str = "http://127.0.0.1:1/";

/// One request as the server saw it.
#[derive(Clone, Debug)]
struct Seen {
    method: Method,
    /// The path and the query.
    path: String,
    cookie: Option<String>,
    sec_gpc: Option<String>,
}

impl Seen {
    fn cookie_names(&self) -> Vec<String> {
        cookie_names(self.cookie.as_deref())
    }
}

/// The names in a `Cookie` header (or in a cookie string), sorted.
fn cookie_names(header: Option<&str>) -> Vec<String> {
    let mut names: Vec<String> = header
        .unwrap_or("")
        .split("; ")
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split('=').next().unwrap_or("").to_owned())
        .collect();
    names.sort();
    names
}

/// A sorted list of names, to compare with `cookie_names`.
fn names(list: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = list.iter().map(|name| (*name).to_owned()).collect();
    names.sort();
    names
}

/// Answers every request with 200, or with the `Set-Cookie` lines (`set=`) and the redirect (`to=`) that the
/// query asks for, and records it. Every answer allows any origin to read it (the CORS test needs that) and
/// forbids caching, so that no test is served from the HTTP cache.
fn answer_probe(
    seen: Arc<Mutex<Vec<Seen>>>,
    tls: bool,
) -> impl Fn(HyperRequest<Incoming>, &mut HyperResponse<BoxBody<Bytes, hyper::Error>>)
+ Send
+ Sync
+ 'static {
    move |request, response| {
        let header_of = |name: &str| {
            request
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        seen.lock().push(Seen {
            method: request.method().clone(),
            path: request
                .uri()
                .path_and_query()
                .map(|path| path.as_str().to_owned())
                .unwrap_or_default(),
            cookie: header_of("cookie"),
            sec_gpc: header_of("sec-gpc"),
        });

        let mut location = None;
        let mut status = None;
        for (key, value) in
            url::form_urlencoded::parse(request.uri().query().unwrap_or("").as_bytes())
        {
            match &*key {
                "set" => {
                    response
                        .headers_mut()
                        .append(header::SET_COOKIE, HeaderValue::from_str(&value).unwrap());
                }
                "to" => location = Some(value.into_owned()),
                // A navigation that does not commit: 204 No Content (the page stays), or a download.
                "status" => status = value.parse::<u16>().ok(),
                "attachment" => {
                    response.headers_mut().insert(
                        header::CONTENT_DISPOSITION,
                        HeaderValue::from_static("attachment; filename=\"x.bin\""),
                    );
                }
                _ => {}
            }
        }
        let headers = response.headers_mut();
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
        if request.method() == Method::OPTIONS {
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, PUT, POST"),
            );
        }
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if tls {
            // The TLS test server serves one connection at a time.
            headers.insert(header::CONNECTION, HeaderValue::from_static("close"));
        }
        match location {
            Some(location) => {
                *response.status_mut() = StatusCode::FOUND;
                response
                    .headers_mut()
                    .insert(header::LOCATION, HeaderValue::from_str(&location).unwrap());
            }
            None => match status {
                Some(status) => {
                    *response.status_mut() = StatusCode::from_u16(status).unwrap();
                }
                None => *response.body_mut() = make_body(b"ok".to_vec()),
            },
        }
    }
}

/// The recording server. Closed when dropped.
struct Probe {
    server: Option<Server>,
    scheme: &'static str,
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    counter: AtomicUsize,
}

impl Probe {
    fn new() -> Probe {
        Probe::start(false)
    }

    fn tls() -> Probe {
        Probe::start(true)
    }

    fn start(tls: bool) -> Probe {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handler = answer_probe(seen.clone(), tls);
        let (server, url) = if tls {
            make_ssl_server(handler)
        } else {
            make_server(handler)
        };
        Probe {
            server: Some(server),
            scheme: if tls { "https" } else { "http" },
            port: url.port().expect("the server has a port"),
            seen,
            counter: AtomicUsize::new(0),
        }
    }

    /// A URL of the server under a host name, made unique so that nothing is answered from a cache.
    fn url(&self, host: &str, path: &str) -> String {
        let n = self.counter.fetch_add(1, Ordering::SeqCst);
        let separator = if path.contains('?') { '&' } else { '?' };
        format!(
            "{}://{host}:{}{path}{separator}k={n}",
            self.scheme, self.port
        )
    }

    fn localhost(&self, path: &str) -> String {
        self.url("localhost", path)
    }

    fn loopback(&self, path: &str) -> String {
        self.url("127.0.0.1", path)
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().clone()
    }

    /// The requests whose path starts with `prefix`.
    fn requests(&self, prefix: &str) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|seen| seen.path.starts_with(prefix))
            .collect()
    }

    /// The only request whose path starts with `prefix`.
    fn only(&self, prefix: &str) -> Seen {
        let mut requests = self.requests(prefix);
        assert_eq!(
            requests.len(),
            1,
            "one request for {prefix}, saw {:?}",
            self.seen()
        );
        requests.remove(0)
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        if let Some(server) = self.server.take() {
            let _ = server.close_channel.send(());
        }
    }
}

fn query(pairs: &[(&str, &str)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        serializer.append_pair(key, value);
    }
    serializer.finish()
}

/// A path that answers with these `Set-Cookie` lines.
fn sets(path: &str, cookies: &[&str]) -> String {
    let pairs: Vec<(&str, &str)> = cookies.iter().map(|cookie| ("set", *cookie)).collect();
    format!("{path}?{}", query(&pairs))
}

/// A path that redirects to `to` (and sets these cookies on the redirect response itself).
fn redirect(path: &str, to: &str, cookies: &[&str]) -> String {
    let mut pairs = vec![("to", to)];
    pairs.extend(cookies.iter().map(|cookie| ("set", *cookie)));
    format!("{path}?{}", query(&pairs))
}

/// A fetch context whose policy has been set up by `setup`. The tests' contexts never use the process policy.
fn context_with(setup: impl FnOnce(&NetPolicy)) -> FetchContext {
    let context = new_fetch_context(None, None);
    setup(&context.state.net_policy);
    context
}

/// Third-party cookies blocked.
fn blocking() -> FetchContext {
    context_with(|policy| policy.set_block_third_party_cookies(true))
}

/// Third-party cookies blocked, with partitioned cookies (CHIPS) on.
fn chips() -> FetchContext {
    context_with(|policy| {
        policy.set_block_third_party_cookies(true);
        policy.set_chips_enabled(true);
    })
}

/// SameSite enforced, third-party cookies not blocked: what is under test is the SameSite rule alone.
fn same_site() -> FetchContext {
    context_with(|policy| policy.set_same_site_enforcement(true))
}

/// Puts cookies in the jar as an earlier visit would have.
fn seed(context: &FetchContext, url: &str, cookies: &[&str]) {
    let url = parse(url);
    for cookie in cookies {
        let cookie = net::cookie::ServoCookie::from_cookie_string(cookie, &url, CookieSource::HTTP)
            .unwrap_or_else(|| panic!("{cookie} is a cookie for {url}"));
        context
            .state
            .cookie_jar
            .write()
            .push(cookie, &url, CookieSource::HTTP);
    }
}

/// The names of the cookies the jar holds for a URL (read without the policy).
fn jar(context: &FetchContext, url: &str) -> Vec<String> {
    let cookies = context
        .state
        .cookie_jar
        .write()
        .cookies_for_url(&parse(url), CookieSource::HTTP);
    cookie_names(cookies.as_deref())
}

fn with_credentials(builder: RequestBuilder) -> RequestBuilder {
    builder
        .credentials_mode(CredentialsMode::Include)
        .pipeline_id(Some(TEST_PIPELINE_ID))
        .policy_container(Default::default())
}

/// A subresource of a document at `page`, whose page is also the top level.
fn in_page(url: &str, page: &str) -> RequestBuilder {
    with_credentials(subresource(url, page, page))
}

/// A URL typed in the address bar of a web view: a top-level navigation with no initiator.
fn typed(url: &str) -> RequestBuilder {
    with_credentials(top_level_navigation(url, TEST_WEBVIEW_ID))
}

/// A top-level navigation that a page started (a link, `location.href`).
fn from_page(url: &str, page: &str) -> RequestBuilder {
    with_credentials(navigation(url, Some(page), false, TEST_WEBVIEW_ID))
}

/// A frame of the page `parent` that navigates: the request carries the parent's key.
fn in_frame(url: &str, parent: &str) -> RequestBuilder {
    with_credentials(nested_navigation(url, parent, TEST_WEBVIEW_ID))
}

fn run(context: &mut FetchContext, builder: RequestBuilder) -> Response {
    let url = builder.url.to_string();
    let response = fetch_with_context(builder.build(), context);
    assert!(
        !response.is_network_error(),
        "{url} must load: {:?}",
        response.get_network_error()
    );
    response
}

// ---------------------------------------------------------------------------------------------------
// Third-party cookies blocked (EC5).
// ---------------------------------------------------------------------------------------------------

#[test]
fn a_third_party_set_cookie_is_not_stored_and_a_first_party_one_is() {
    let probe = Probe::new();
    let mut context = blocking();

    // A page on localhost loads something from 127.0.0.1, which answers with a cookie.
    let third = probe.loopback(&sets("/third", &["tracker=1"]));
    run(&mut context, in_page(&third, PAGE_LOCALHOST));
    assert_eq!(jar(&context, &probe.loopback("/")), names(&[]));

    // The control: the same answer from the page's own site is stored.
    let first = probe.localhost(&sets("/first", &["session=1"]));
    run(&mut context, in_page(&first, PAGE_LOCALHOST));
    assert_eq!(jar(&context, &probe.localhost("/")), names(&["session"]));

    // The third-party request was refused twice: for the `Cookie` header it would have had, and for the
    // `Set-Cookie` of its answer. The first-party one was never refused.
    assert_eq!(
        context.state.net_policy.stats().third_party_cookies_blocked,
        2
    );
}

#[test]
fn a_capped_cookie_is_not_sent_after_the_cap() {
    let probe = Probe::new();
    // A cap of zero expires every persistent cookie at once, so the effect is visible end to end: the
    // answer is stored, then never sent back.
    let mut context = context_with(|policy| policy.set_cookie_lifetime_cap(Some(Duration::ZERO)));
    let set = probe.localhost(&sets("/capped-set", &["long=1; Max-Age=31536000"]));
    run(&mut context, in_page(&set, PAGE_LOCALHOST));
    run(&mut context, in_page(&probe.localhost("/capped-get"), PAGE_LOCALHOST));
    assert_eq!(probe.only("/capped-get").cookie, None);

    // A session cookie has no expiry to cap: it is sent back.
    let set = probe.localhost(&sets("/session-set", &["short=1"]));
    run(&mut context, in_page(&set, PAGE_LOCALHOST));
    run(&mut context, in_page(&probe.localhost("/session-get"), PAGE_LOCALHOST));
    assert_eq!(probe.only("/session-get").cookie.as_deref(), Some("short=1"));

    // Without the cap the same persistent cookie is sent back.
    let mut context = context_with(|_| {});
    let set = probe.localhost(&sets("/plain-set", &["long=1; Max-Age=31536000"]));
    run(&mut context, in_page(&set, PAGE_LOCALHOST));
    run(&mut context, in_page(&probe.localhost("/plain-get"), PAGE_LOCALHOST));
    assert_eq!(probe.only("/plain-get").cookie.as_deref(), Some("long=1"));
}

/// The request's client with the ancestor-chain flag set (EC6b), as script sets it for a document whose
/// ancestor chain crosses sites. `document` is the request's origin, `top_level` its top-level site.
fn cross_site_ancestor(
    builder: RequestBuilder,
    document: &str,
    top_level: &str,
) -> RequestBuilder {
    let origin = origin_of(document);
    let mut client = client(origin, false, Some(site_of(top_level)));
    client.cross_site_ancestor = true;
    builder.client(client)
}

#[test]
fn a_frame_of_a_in_b_in_a_does_not_get_strict_cookies() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(
        &context,
        &probe.localhost("/"),
        &[
            "strict=1; SameSite=Strict",
            "lax=1; SameSite=Lax",
            "plain=1",
        ],
    );
    // The document making the request is a.test, framed by b.test inside a page of a.test: the
    // chain crosses a site even though initiator and top level agree.
    let request = cross_site_ancestor(
        in_page(&probe.localhost("/x"), PAGE_LOCALHOST),
        PAGE_LOCALHOST,
        PAGE_LOCALHOST,
    );
    run(&mut context, request);
    assert_eq!(probe.only("/x").cookie_names(), names(&["plain"]));
}

#[test]
fn a_same_site_chain_still_gets_strict_cookies() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(
        &context,
        &probe.localhost("/"),
        &[
            "strict=1; SameSite=Strict",
            "lax=1; SameSite=Lax",
            "plain=1",
        ],
    );
    run(
        &mut context,
        in_page(&probe.localhost("/y"), PAGE_LOCALHOST),
    );
    assert_eq!(
        probe.only("/y").cookie_names(),
        names(&["lax", "plain", "strict"])
    );
}

#[test]
fn a_typed_address_is_unaffected() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(
        &context,
        &probe.localhost("/"),
        &["strict=1; SameSite=Strict", "plain=1"],
    );
    // A typed address has no ancestors; the flag is false and Strict comes along.
    run(&mut context, typed(&probe.localhost("/typed")));
    assert_eq!(
        probe.only("/typed").cookie_names(),
        names(&["plain", "strict"])
    );
}

#[test]
fn a_stored_cookie_is_not_sent_to_a_third_party_request_but_is_to_a_first_party_one() {
    let probe = Probe::new();
    let mut context = blocking();
    seed(&context, &probe.loopback("/"), &["tracker=1"]);
    seed(&context, &probe.localhost("/"), &["session=1"]);

    run(
        &mut context,
        in_page(&probe.loopback("/third"), PAGE_LOCALHOST),
    );
    assert_eq!(probe.only("/third").cookie, None);

    run(
        &mut context,
        in_page(&probe.localhost("/first"), PAGE_LOCALHOST),
    );
    assert_eq!(probe.only("/first").cookie.as_deref(), Some("session=1"));

    // The same cookie goes to 127.0.0.1 when the page is on 127.0.0.1.
    run(
        &mut context,
        in_page(&probe.loopback("/own"), PAGE_LOOPBACK),
    );
    assert_eq!(probe.only("/own").cookie.as_deref(), Some("tracker=1"));
}

#[test]
fn a_cookie_the_caller_put_in_the_header_map_is_not_sent_to_a_third_party_request() {
    let probe = Probe::new();
    let mut context = blocking();
    let mut headers = http::HeaderMap::new();
    headers.insert(header::COOKIE, HeaderValue::from_static("smuggled=1"));

    run(
        &mut context,
        in_page(&probe.loopback("/third"), PAGE_LOCALHOST).headers(headers.clone()),
    );
    assert_eq!(probe.only("/third").cookie, None);

    // A request that is allowed cookies keeps the header it was given when the jar has nothing to add.
    run(
        &mut context,
        in_page(&probe.localhost("/first"), PAGE_LOCALHOST).headers(headers),
    );
    assert_eq!(probe.only("/first").cookie.as_deref(), Some("smuggled=1"));
}

#[test]
fn a_request_with_no_known_top_level_site_gets_no_cookies_and_sets_none() {
    let probe = Probe::new();
    let mut context = blocking();
    seed(&context, &probe.localhost("/"), &["session=1"]);

    // A client with no partition key: what a worker whose creator is not known would look like. Unknown is
    // third party.
    let origin = origin_of(PAGE_LOCALHOST);
    let unknown = with_credentials(
        RequestBuilder::new(
            Some(web_view(77)),
            claim(&probe.localhost(&sets("/unknown", &["set-by-unknown=1"]))),
            Referrer::NoReferrer,
        )
        .origin(origin.clone())
        .client(client(origin, false, None)),
    );
    assert_eq!(
        context
            .state
            .net_policy
            .sites_of_request(&unknown.clone().build())
            .party,
        Party::Unknown
    );
    run(&mut context, unknown);
    assert_eq!(probe.only("/unknown").cookie, None);
    assert_eq!(jar(&context, &probe.localhost("/")), names(&["session"]));
}

#[test]
fn a_site_on_the_allow_list_gets_its_third_party_cookies_and_others_do_not() {
    let probe = Probe::new();
    let mut context = blocking();
    seed(&context, &probe.loopback("/"), &["tracker=1"]);
    context
        .state
        .net_policy
        .allow_third_party_cookies_on("localhost".to_owned(), true);

    // On localhost, 127.0.0.1's cookies flow in both directions.
    let third = probe.loopback(&sets("/allowed", &["widget=1"]));
    run(&mut context, in_page(&third, PAGE_LOCALHOST));
    assert_eq!(probe.only("/allowed").cookie.as_deref(), Some("tracker=1"));
    assert_eq!(
        jar(&context, &probe.loopback("/")),
        names(&["tracker", "widget"])
    );

    // On another site (here 127.0.0.1, with a request to localhost), still blocked.
    seed(&context, &probe.localhost("/"), &["session=1"]);
    run(
        &mut context,
        in_page(&probe.localhost("/refused"), PAGE_LOOPBACK),
    );
    assert_eq!(probe.only("/refused").cookie, None);

    // Taken off the list, blocked again.
    context
        .state
        .net_policy
        .allow_third_party_cookies_on("localhost".to_owned(), false);
    run(
        &mut context,
        in_page(&probe.loopback("/again"), PAGE_LOCALHOST),
    );
    assert_eq!(probe.only("/again").cookie, None);
}

#[test]
fn a_redirect_is_judged_at_every_hop() {
    let probe = Probe::new();
    let mut context = blocking();
    seed(&context, &probe.localhost("/"), &["session=1"]);
    seed(&context, &probe.loopback("/"), &["tracker=1"]);

    // A first-party request is redirected to another site. The redirect response sets a cookie of the first
    // party (stored), the second hop is third party (nothing sent, and what it sets is ignored).
    let second = probe.loopback(&sets("/second", &["from-the-third-party=1"]));
    let first = probe.localhost(&redirect("/first", &second, &["on-the-redirect=1"]));
    run(&mut context, in_page(&first, PAGE_LOCALHOST));

    assert_eq!(probe.only("/first").cookie.as_deref(), Some("session=1"));
    assert_eq!(probe.only("/second").cookie, None);
    assert_eq!(
        jar(&context, &probe.localhost("/")),
        names(&["on-the-redirect", "session"])
    );
    assert_eq!(jar(&context, &probe.loopback("/")), names(&["tracker"]));

    // The other way round: a third-party request redirected to the page's own site gets its cookie back for
    // the second hop.
    let back = probe.localhost("/back");
    let start = probe.loopback(&redirect("/start", &back, &[]));
    run(&mut context, in_page(&start, PAGE_LOCALHOST));
    assert_eq!(probe.only("/start").cookie, None);
    assert_eq!(
        probe.only("/back").cookie_names(),
        names(&["on-the-redirect", "session"])
    );
}

#[test]
fn a_top_level_navigation_is_first_party_whatever_site_it_goes_to() {
    let probe = Probe::new();
    let mut context = blocking();
    seed(&context, &probe.loopback("/"), &["tracker=1"]);

    // Typing 127.0.0.1 in a web view that was on localhost: the navigation is first party by construction.
    run(&mut context, typed(&probe.loopback("/page")));
    assert_eq!(probe.only("/page").cookie.as_deref(), Some("tracker=1"));

    // A link from a page on localhost to 127.0.0.1 is a top-level navigation too: its cookies flow.
    run(
        &mut context,
        from_page(&probe.loopback("/link"), PAGE_LOCALHOST),
    );
    assert_eq!(probe.only("/link").cookie.as_deref(), Some("tracker=1"));
}

// ---------------------------------------------------------------------------------------------------
// Frames navigated by script or by a link have the destination `Document` and are not top level (fact 8a of the
// lane brief); a navigation that does not commit changes nothing (net-1 review, finding 1).
// ---------------------------------------------------------------------------------------------------

#[test]
fn a_frame_navigated_by_script_is_judged_by_its_parents_key_and_not_as_top_level() {
    let probe = Probe::new();
    let mut context = blocking();
    seed(&context, &probe.localhost("/"), &["session=1"]);
    seed(&context, &probe.loopback("/"), &["tracker=1"]);

    // An iframe of a page on localhost navigates to 127.0.0.1. It has the destination `Document` like the
    // page, but its client is nested, with the parent's key: third party. No cookie goes, and the one it sets
    // is ignored.
    let tracker = probe.loopback(&sets("/frame-third", &["frame-cookie=1"]));
    run(&mut context, in_frame(&tracker, PAGE_LOCALHOST));
    assert_eq!(probe.only("/frame-third").cookie, None);
    assert_eq!(jar(&context, &probe.loopback("/")), names(&["tracker"]));

    // An iframe that navigates to the page's own site is first party.
    run(
        &mut context,
        in_frame(&probe.localhost("/frame-first"), PAGE_LOCALHOST),
    );
    assert_eq!(
        probe.only("/frame-first").cookie.as_deref(),
        Some("session=1")
    );

    // A frame whose parent the script thread could not see has no key: no cookie, not even for its own site.
    let keyless = with_credentials(nested_navigation_without_key(
        &probe.localhost("/frame-keyless"),
        PAGE_LOCALHOST,
        TEST_WEBVIEW_ID,
    ));
    run(&mut context, keyless);
    assert_eq!(probe.only("/frame-keyless").cookie, None);

    // The same navigation by the web view itself (a link in the top-level page) goes to 127.0.0.1 with its
    // cookies, because it is top level.
    run(
        &mut context,
        from_page(&probe.loopback("/top-level"), PAGE_LOCALHOST),
    );
    assert_eq!(
        probe.only("/top-level").cookie.as_deref(),
        Some("tracker=1")
    );
}

/// A worker request of the page `PAGE_LOCALHOST`, as `prepare_workerscope_init` and the worker's own client give
/// it: the key of the creator.
fn from_worker(url: &str) -> RequestBuilder {
    with_credentials(worker_request(url, PAGE_LOCALHOST, TEST_WEBVIEW_ID))
}

/// A worker request with no key at all (what every worker had before the key was passed down).
fn from_keyless_worker(url: &str) -> RequestBuilder {
    let origin = origin_of(PAGE_LOCALHOST);
    with_credentials(
        RequestBuilder::new(Some(TEST_WEBVIEW_ID), claim(url), Referrer::NoReferrer)
            .origin(origin.clone())
            .client(client(origin, false, None)),
    )
}

/// What a page on localhost, whose navigation to 127.0.0.1 (a tracker) does not commit, can still make its workers
/// and frames send: the tracker's cookie must never go, and nothing the tracker sets may be stored. At the head that
/// the review found, the navigation's start wrote "this web view is on 127.0.0.1" and every later request of the
/// page's workers and frames was first party to the tracker.
fn assert_the_tracker_stays_third_party(context: &mut FetchContext, probe: &Probe) {
    // A worker of the page (with the key of the page) fetches from the tracker with credentials.
    run(
        context,
        from_worker(&probe.loopback(&sets("/worker-key", &["from-worker=1"]))),
    );
    assert_eq!(probe.only("/worker-key").cookie, None);
    // A worker with no key does not get the tracker's cookie either, and not the page's own.
    run(
        context,
        from_keyless_worker(&probe.loopback(&sets("/worker-keyless", &["from-keyless=1"]))),
    );
    assert_eq!(probe.only("/worker-keyless").cookie, None);
    // A frame of the page that navigates to the tracker.
    run(
        context,
        in_frame(
            &probe.loopback(&sets("/frame-tracker", &["from-frame=1"])),
            PAGE_LOCALHOST,
        ),
    );
    assert_eq!(probe.only("/frame-tracker").cookie, None);
    // Nothing the tracker set on these requests was stored.
    assert_eq!(jar(context, &probe.loopback("/")), names(&["tracker"]));
    // The page's own workers and frames still count the real site as theirs.
    run(context, from_worker(&probe.localhost("/worker-own")));
    assert_eq!(
        probe.only("/worker-own").cookie.as_deref(),
        Some("session=1")
    );
    run(
        context,
        in_frame(&probe.localhost("/frame-own"), PAGE_LOCALHOST),
    );
    assert_eq!(
        probe.only("/frame-own").cookie.as_deref(),
        Some("session=1")
    );
}

fn context_of_a_page_on_localhost(probe: &Probe) -> FetchContext {
    let context = blocking();
    seed(&context, &probe.localhost("/"), &["session=1"]);
    seed(&context, &probe.loopback("/"), &["tracker=1"]);
    context
}

#[test]
fn a_navigation_answered_204_does_not_make_the_tracker_first_party_for_workers_and_frames() {
    let probe = Probe::new();
    let mut context = context_of_a_page_on_localhost(&probe);
    // The page sets `location` to the tracker and the tracker answers 204: the page stays.
    let response = run(
        &mut context,
        typed_or_script(&probe.loopback("/no-content?status=204")),
    );
    assert_eq!(response.status.code(), StatusCode::NO_CONTENT);
    assert_the_tracker_stays_third_party(&mut context, &probe);
}

#[test]
fn a_navigation_that_becomes_a_download_does_not_make_the_tracker_first_party() {
    let probe = Probe::new();
    let mut context = context_of_a_page_on_localhost(&probe);
    run(
        &mut context,
        typed_or_script(&probe.loopback("/file?attachment=1")),
    );
    assert_the_tracker_stays_third_party(&mut context, &probe);
}

#[test]
fn a_navigation_that_redirects_and_then_fails_does_not_make_the_tracker_first_party() {
    let probe = Probe::new();
    let mut context = context_of_a_page_on_localhost(&probe);
    // localhost -> 127.0.0.1 -> an answer without content.
    let landing = probe.loopback("/landing?status=204");
    run(
        &mut context,
        typed_or_script(&probe.localhost(&redirect("/hop", &landing, &[]))),
    );
    assert_the_tracker_stays_third_party(&mut context, &probe);
}

#[test]
fn a_navigation_that_is_stalled_or_cancelled_leaves_the_policy_as_it_was() {
    // A navigation that never gets an answer, or whose future is dropped, is not seen by the policy at all:
    // the network layer asks it for the sites of a request and tells it nothing. So nothing can be left
    // behind, and the same checks as above hold with the navigation merely built and judged.
    let probe = Probe::new();
    let mut context = context_of_a_page_on_localhost(&probe);
    let started = typed_or_script(&probe.loopback("/stalled")).build();
    let sites = context.state.net_policy.sites_of_request(&started);
    assert!(sites.top_level_navigation);
    drop(started);
    assert_the_tracker_stays_third_party(&mut context, &probe);
}

/// The navigation that the page starts to the tracker: a link or `location.href` of a page on localhost.
fn typed_or_script(url: &str) -> RequestBuilder {
    from_page(url, PAGE_LOCALHOST)
}

// ---------------------------------------------------------------------------------------------------
// SameSite (EC6): sending.
// ---------------------------------------------------------------------------------------------------

/// One cookie of each kind: Strict, Lax, None and no attribute.
const KINDS: [&str; 4] = [
    "s=1; SameSite=Strict",
    "l=1; SameSite=Lax",
    "n=1; SameSite=None",
    "u=1",
];

#[test]
fn every_cookie_goes_with_a_same_site_request() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);
    run(
        &mut context,
        in_page(&probe.localhost("/x"), PAGE_LOCALHOST),
    );
    assert_eq!(
        probe.only("/x").cookie_names(),
        names(&["s", "l", "n", "u"])
    );
}

#[test]
fn only_none_and_unattributed_cookies_go_with_a_cross_site_subresource() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);
    // A page on 127.0.0.1 loads something from localhost.
    run(&mut context, in_page(&probe.localhost("/x"), PAGE_LOOPBACK));
    assert_eq!(probe.only("/x").cookie_names(), names(&["n", "u"]));
}

#[test]
fn a_typed_address_sends_its_strict_cookies() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);
    // A top-level navigation with no initiator: same-site by D8.
    run(&mut context, typed(&probe.localhost("/x")));
    assert_eq!(
        probe.only("/x").cookie_names(),
        names(&["s", "l", "n", "u"])
    );
}

/// A page of `attacker.example` (or a `data:` document, whose origin is opaque too) frames itself in `<iframe sandbox="allow-scripts allow-top-navigation allow-forms">` and
/// runs `top.location = "https://bank.example/..."`, or posts a form with `target=_top`: the navigation has an opaque
/// origin, like a typed address, but a script started it. Strict cookies of the bank must not go with it (net-1 review,
/// finding 2: before, they did).
#[test]
fn a_script_navigation_from_an_opaque_origin_is_not_a_typed_address() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);

    // A GET: Lax goes (a top-level navigation with a safe method), Strict does not.
    run(
        &mut context,
        with_credentials(script_navigation_from_opaque_origin(
            &probe.localhost("/script-get"),
            TEST_WEBVIEW_ID,
        )),
    );
    assert_eq!(
        probe.only("/script-get").cookie_names(),
        names(&["l", "n", "u"])
    );

    // A POST (`target=_top` form): neither Lax nor Strict.
    run(
        &mut context,
        with_credentials(script_navigation_from_opaque_origin(
            &probe.localhost("/script-post"),
            TEST_WEBVIEW_ID,
        ))
        .method(Method::POST),
    );
    let seen = probe.only("/script-post");
    assert_eq!(seen.method, Method::POST);
    assert_eq!(seen.cookie_names(), names(&["n", "u"]));

    // The browser's own navigations still send everything: a typed address (a bookmark, a reload).
    run(&mut context, typed(&probe.localhost("/typed")));
    assert_eq!(
        probe.only("/typed").cookie_names(),
        names(&["s", "l", "n", "u"])
    );
}

#[test]
fn a_cross_site_top_level_get_sends_lax_cookies_and_not_strict_ones() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);
    // A link on a page of 127.0.0.1 to localhost.
    run(
        &mut context,
        from_page(&probe.localhost("/x"), PAGE_LOOPBACK),
    );
    assert_eq!(probe.only("/x").cookie_names(), names(&["l", "n", "u"]));
}

#[test]
fn a_cross_site_top_level_post_sends_neither_lax_nor_strict_cookies() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);
    // A form on a page of 127.0.0.1 posts to localhost.
    let form = from_page(&probe.localhost("/x"), PAGE_LOOPBACK).method(Method::POST);
    run(&mut context, form);
    let seen = probe.only("/x");
    assert_eq!(seen.method, Method::POST);
    assert_eq!(seen.cookie_names(), names(&["n", "u"]));
}

#[test]
fn a_frame_navigated_by_a_cross_site_page_does_not_get_lax_cookies_although_it_is_a_get_document() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);
    // A frame of a page on 127.0.0.1 navigates to localhost: destination `Document`, method GET, but not top level.
    run(
        &mut context,
        in_frame(&probe.localhost("/x"), PAGE_LOOPBACK),
    );
    assert_eq!(probe.only("/x").cookie_names(), names(&["n", "u"]));
}

#[test]
fn a_redirect_across_sites_withholds_strict_cookies_from_the_hop_that_crossed() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);
    seed(
        &context,
        &probe.loopback("/"),
        &["s2=1; SameSite=Strict", "l2=1; SameSite=Lax", "u2=1"],
    );

    // Typed: localhost, which redirects to 127.0.0.1.
    let second = probe.loopback("/second");
    run(
        &mut context,
        typed(&probe.localhost(&redirect("/first", &second, &[]))),
    );
    assert_eq!(
        probe.only("/first").cookie_names(),
        names(&["s", "l", "n", "u"])
    );
    // The chain crossed sites, so the second hop is cross-site: Lax goes (top-level GET), Strict does not.
    assert_eq!(probe.only("/second").cookie_names(), names(&["l2", "u2"]));
}

#[test]
fn a_redirect_inside_one_site_keeps_strict_cookies() {
    let probe = Probe::new();
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &KINDS);
    let second = probe.localhost("/second");
    run(
        &mut context,
        in_page(
            &probe.localhost(&redirect("/first", &second, &[])),
            PAGE_LOCALHOST,
        ),
    );
    assert_eq!(
        probe.only("/second").cookie_names(),
        names(&["s", "l", "n", "u"])
    );
}

#[test]
fn lax_by_default_is_applied_only_when_it_is_switched_on() {
    let probe = Probe::new();
    // Off (Mercury's setting, D8): a cookie without the attribute goes cross-site.
    let mut context = same_site();
    seed(&context, &probe.localhost("/"), &["u=1"]);
    run(
        &mut context,
        in_page(&probe.localhost("/off"), PAGE_LOOPBACK),
    );
    assert_eq!(probe.only("/off").cookie_names(), names(&["u"]));

    // On: it is Lax, so it stays at home on a subresource and goes on a top-level GET.
    let mut context = context_with(|policy| {
        policy.set_same_site_enforcement(true);
        policy.set_same_site_lax_default(true);
    });
    seed(&context, &probe.localhost("/"), &["u=1"]);
    run(
        &mut context,
        in_page(&probe.localhost("/on-sub"), PAGE_LOOPBACK),
    );
    assert_eq!(probe.only("/on-sub").cookie, None);
    run(
        &mut context,
        from_page(&probe.localhost("/on-nav"), PAGE_LOOPBACK),
    );
    assert_eq!(probe.only("/on-nav").cookie_names(), names(&["u"]));
    run(
        &mut context,
        in_page(&probe.localhost("/on-same"), PAGE_LOCALHOST),
    );
    assert_eq!(probe.only("/on-same").cookie_names(), names(&["u"]));
}

#[test]
fn nothing_is_withheld_for_samesite_when_it_is_not_enforced() {
    let probe = Probe::new();
    let mut context = new_fetch_context(None, None);
    seed(&context, &probe.localhost("/"), &KINDS);
    run(&mut context, in_page(&probe.localhost("/x"), PAGE_LOOPBACK));
    assert_eq!(
        probe.only("/x").cookie_names(),
        names(&["s", "l", "n", "u"])
    );
}

// ---------------------------------------------------------------------------------------------------
// SameSite (EC6): storing.
// ---------------------------------------------------------------------------------------------------

#[test]
fn a_same_site_response_stores_every_cookie_but_a_none_cookie_without_secure() {
    let probe = Probe::new();
    let mut context = same_site();
    let url = probe.localhost(&sets("/x", &KINDS));
    run(&mut context, in_page(&url, PAGE_LOCALHOST));
    // `n` is `SameSite=None` without `Secure`: refused (D6).
    assert_eq!(
        jar(&context, &probe.localhost("/")),
        names(&["s", "l", "u"])
    );
}

#[test]
fn the_same_response_stores_every_cookie_when_samesite_is_not_enforced() {
    let probe = Probe::new();
    let mut context = new_fetch_context(None, None);
    let url = probe.localhost(&sets("/x", &KINDS));
    run(&mut context, in_page(&url, PAGE_LOCALHOST));
    assert_eq!(
        jar(&context, &probe.localhost("/")),
        names(&["s", "l", "n", "u"])
    );
}

#[test]
fn a_cross_site_subresource_cannot_set_a_strict_or_lax_cookie() {
    let probe = Probe::new();
    let mut context = same_site();
    let url = probe.localhost(&sets("/x", &KINDS));
    // A page on 127.0.0.1 loads something from localhost, which answers with the four.
    run(&mut context, in_page(&url, PAGE_LOOPBACK));
    assert_eq!(jar(&context, &probe.localhost("/")), names(&["u"]));
}

#[test]
fn a_cross_site_top_level_navigation_may_set_a_strict_or_lax_cookie() {
    let probe = Probe::new();
    let mut context = same_site();
    let url = probe.localhost(&sets("/x", &KINDS));
    // A link on a page of 127.0.0.1 to localhost.
    run(&mut context, from_page(&url, PAGE_LOOPBACK));
    assert_eq!(
        jar(&context, &probe.localhost("/")),
        names(&["s", "l", "u"])
    );
}

#[test]
fn a_frame_navigated_by_script_cannot_set_a_strict_or_lax_cookie_across_sites() {
    let probe = Probe::new();
    let mut context = same_site();
    let url = probe.localhost(&sets("/x", &KINDS));
    run(&mut context, in_frame(&url, PAGE_LOOPBACK));
    assert_eq!(jar(&context, &probe.localhost("/")), names(&["u"]));
}

#[test]
fn lax_by_default_refuses_an_unattributed_cookie_from_a_cross_site_subresource() {
    let probe = Probe::new();
    let mut context = context_with(|policy| {
        policy.set_same_site_enforcement(true);
        policy.set_same_site_lax_default(true);
    });
    let url = probe.localhost(&sets("/x", &["u=1"]));
    run(&mut context, in_page(&url, PAGE_LOOPBACK));
    assert_eq!(jar(&context, &probe.localhost("/")), names(&[]));
    // From its own site it is stored.
    let url = probe.localhost(&sets("/y", &["u=1"]));
    run(&mut context, in_page(&url, PAGE_LOCALHOST));
    assert_eq!(jar(&context, &probe.localhost("/")), names(&["u"]));
}

#[test]
fn a_none_cookie_needs_secure_and_gets_it_over_https() {
    let probe = Probe::tls();
    let mut context = new_fetch_context(None, None);
    context.state =
        Arc::new(crate::certificate_exceptions::state_that_ignores_certificate_errors());
    context.state.net_policy.set_same_site_enforcement(true);

    let page = "https://localhost:1/";
    let url = probe.localhost(&sets(
        "/x",
        &[
            "secure-none=1; SameSite=None; Secure",
            "plain-none=1; SameSite=None",
        ],
    ));
    run(&mut context, in_page(&url, page));
    assert_eq!(
        jar(&context, &probe.localhost("/")),
        names(&["secure-none"])
    );

    // And the Secure cookie is sent back over https.
    run(&mut context, in_page(&probe.localhost("/y"), page));
    assert_eq!(probe.only("/y").cookie.as_deref(), Some("secure-none=1"));
}

// ---------------------------------------------------------------------------------------------------
// Global Privacy Control (EC25).
// ---------------------------------------------------------------------------------------------------

#[test]
fn a_request_carries_sec_gpc_when_the_policy_says_so_and_not_otherwise() {
    let probe = Probe::new();
    let mut on = context_with(|policy| policy.set_global_privacy_control(true));
    run(&mut on, in_page(&probe.localhost("/on"), PAGE_LOCALHOST));
    assert_eq!(probe.only("/on").sec_gpc.as_deref(), Some("1"));

    let mut off = new_fetch_context(None, None);
    run(&mut off, in_page(&probe.localhost("/off"), PAGE_LOCALHOST));
    assert_eq!(probe.only("/off").sec_gpc, None);

    // Switched off after it was on: the same context stops sending it.
    on.state.net_policy.set_global_privacy_control(false);
    run(
        &mut on,
        in_page(&probe.localhost("/stopped"), PAGE_LOCALHOST),
    );
    assert_eq!(probe.only("/stopped").sec_gpc, None);
}

#[test]
fn every_hop_of_a_redirect_carries_sec_gpc() {
    let probe = Probe::new();
    let mut context = context_with(|policy| policy.set_global_privacy_control(true));
    let second = probe.loopback("/second");
    run(
        &mut context,
        in_page(
            &probe.localhost(&redirect("/first", &second, &[])),
            PAGE_LOCALHOST,
        ),
    );
    assert_eq!(probe.only("/first").sec_gpc.as_deref(), Some("1"));
    assert_eq!(probe.only("/second").sec_gpc.as_deref(), Some("1"));
}

#[test]
fn a_cors_preflight_and_the_request_it_precedes_carry_sec_gpc() {
    let probe = Probe::new();
    let mut context = context_with(|policy| policy.set_global_privacy_control(true));

    // A page on localhost writes to 127.0.0.1 with PUT: a cross-origin request that needs a preflight.
    let origin = origin_of(PAGE_LOCALHOST);
    let put = RequestBuilder::new(
        Some(TEST_WEBVIEW_ID),
        claim(&probe.loopback("/put")),
        Referrer::NoReferrer,
    )
    .method(Method::PUT)
    .mode(RequestMode::CorsMode)
    .use_cors_preflight(true)
    .unsafe_request(true)
    .origin(origin.clone())
    .client(client(origin, false, Some(site_of(PAGE_LOCALHOST))))
    .pipeline_id(Some(TEST_PIPELINE_ID))
    .policy_container(Default::default());
    run(&mut context, put);

    let seen = probe.requests("/put");
    let preflight = seen
        .iter()
        .find(|seen| seen.method == Method::OPTIONS)
        .unwrap_or_else(|| panic!("a preflight was sent, saw {seen:?}"));
    assert_eq!(preflight.sec_gpc.as_deref(), Some("1"));
    let put = seen
        .iter()
        .find(|seen| seen.method == Method::PUT)
        .unwrap_or_else(|| panic!("the PUT was sent, saw {seen:?}"));
    assert_eq!(put.sec_gpc.as_deref(), Some("1"));
}

// ---------------------------------------------------------------------------------------------------
// The messages of the resource thread: `document.cookie` and `cookieStore`.
//
// These go through a real resource thread, which takes the process-wide policy (`NetPolicy::process()`), so
// each test holds the lock of the process policy, configures it, and puts it back when it ends.
// ---------------------------------------------------------------------------------------------------

/// The process-wide policy, configured for one test and put back to Servo's behaviour afterwards.
struct ProcessPolicy {
    _only_test_on_the_process_policy: parking_lot::MutexGuard<'static, ()>,
    allowed: Vec<&'static str>,
}

impl ProcessPolicy {
    fn configure(setup: impl FnOnce(&NetPolicy)) -> ProcessPolicy {
        let lock = PROCESS_POLICY_LOCK.lock();
        let policy = NetPolicy::process();
        put_back(&policy, &[]);
        setup(&policy);
        ProcessPolicy {
            _only_test_on_the_process_policy: lock,
            allowed: Vec::new(),
        }
    }

    fn allow_third_party_cookies_on(&mut self, site: &'static str) {
        NetPolicy::process().allow_third_party_cookies_on(site.to_owned(), true);
        self.allowed.push(site);
    }
}

impl Drop for ProcessPolicy {
    fn drop(&mut self) {
        put_back(&NetPolicy::process(), &self.allowed);
    }
}

fn put_back(policy: &NetPolicy, allowed: &[&str]) {
    policy.set_block_third_party_cookies(false);
    policy.set_chips_enabled(false);
    policy.set_same_site_enforcement(false);
    policy.set_same_site_lax_default(false);
    policy.set_global_privacy_control(false);
    policy.set_referrer_cap(false);
    for site in allowed {
        policy.allow_third_party_cookies_on((*site).to_owned(), false);
    }
}

/// A resource thread, with the channels it reports to kept alive.
struct Harness {
    thread: CoreResourceThread,
    _channels: Box<dyn std::any::Any>,
    next_store: u32,
}

impl Harness {
    fn new() -> Harness {
        let (tx, rx) = generic_channel::channel().unwrap();
        let (mtx, mrx) = generic_channel::channel().unwrap();
        let (thread, private_thread) = new_core_resource_thread(
            None,
            ProfilerChan(Some(tx)),
            MemProfilerChan(mtx),
            create_generic_embedder_proxy(),
            None,
            CACertificates::Default,
            false, /* ignore_certificate_errors */
            Arc::new(ProtocolRegistry::default()),
        );
        Harness {
            thread,
            _channels: Box::new((rx, mrx, private_thread)),
            next_store: 1,
        }
    }

    fn send(&self, message: CoreResourceMsg) {
        self.thread.send(message).unwrap();
    }

    /// Puts a cookie in the jar with the message that the policy does not filter (the one WebDriver uses).
    fn seed(&self, url: &str, cookie: &str) {
        let (sender, receiver) = generic_channel::channel().unwrap();
        let cookie = cookie::Cookie::parse(cookie.to_owned()).unwrap();
        self.send(CoreResourceMsg::SetCookieForUrl(
            parse(url),
            Serde(cookie),
            CookieSource::HTTP,
            Some(sender),
        ));
        receiver.recv().unwrap();
    }

    /// The names in the jar for a URL, read with the message that the policy does not filter.
    fn jar(&self, url: &str) -> Vec<String> {
        let (sender, receiver) = generic_channel::channel().unwrap();
        self.send(CoreResourceMsg::GetCookiesForUrl(
            parse(url),
            sender,
            CookieSource::NonHTTP,
        ));
        let mut names: Vec<String> = receiver
            .recv()
            .unwrap()
            .into_iter()
            .map(|cookie| cookie.into_inner().name().to_owned())
            .collect();
        names.sort();
        names
    }

    /// `document.cookie` of a document at `url`, in a page whose top level is `key`.
    fn document_cookie(
        &self,
        url: &str,
        key: Option<&str>,
        web_view: Option<WebViewId>,
    ) -> Vec<String> {
        let (sender, receiver) = generic_channel::channel().unwrap();
        self.send(CoreResourceMsg::GetCookieStringForDocument(
            parse(url),
            key.map(site_of),
            web_view,
            sender,
            CookieSource::NonHTTP,
        ));
        cookie_names(receiver.recv().unwrap().as_deref())
    }

    /// Writes `document.cookie = ...` for each cookie.
    fn set_document_cookies(
        &self,
        url: &str,
        key: Option<&str>,
        web_view: Option<WebViewId>,
        cookies: &[&str],
    ) {
        let cookies = cookies
            .iter()
            .map(|cookie| Serde(cookie::Cookie::parse((*cookie).to_owned()).unwrap()))
            .collect();
        self.send(CoreResourceMsg::SetCookiesForDocument(
            parse(url),
            key.map(site_of),
            web_view,
            cookies,
            CookieSource::NonHTTP,
        ));
    }

    /// A `cookieStore` of this thread: the id and the end that the answers arrive on.
    fn cookie_store(&mut self) -> (CookieStoreId, GenericReceiver<CookieAsyncResponse>) {
        let (callback, receiver) = GenericCallback::new_blocking().unwrap();
        let id = CookieStoreId {
            namespace_id: PipelineNamespaceId(4242),
            index: Index::new(self.next_store).unwrap(),
        };
        self.next_store += 1;
        self.send(CoreResourceMsg::NewCookieListener(
            id,
            callback,
            parse("http://localhost/"),
        ));
        (id, receiver)
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let (sender, receiver) = generic_channel::oneshot().unwrap();
        if self.thread.send(CoreResourceMsg::Exit(sender)).is_ok() {
            let _ = receiver.recv();
        }
    }
}

const LOOPBACK_DOCUMENT: &str = "http://127.0.0.1:9000/frame";

#[test]
fn document_cookie_of_a_third_party_frame_reads_nothing_and_writes_nothing() {
    let mut policy = ProcessPolicy::configure(|policy| policy.set_block_third_party_cookies(true));
    let harness = Harness::new();
    harness.seed(LOOPBACK_DOCUMENT, "tracker=1");

    // A document on 127.0.0.1 in a page whose top level is 127.0.0.1: first party.
    assert_eq!(
        harness.document_cookie(
            LOOPBACK_DOCUMENT,
            Some(PAGE_LOOPBACK),
            Some(TEST_WEBVIEW_ID)
        ),
        names(&["tracker"])
    );
    harness.set_document_cookies(
        LOOPBACK_DOCUMENT,
        Some(PAGE_LOOPBACK),
        Some(TEST_WEBVIEW_ID),
        &["own=1"],
    );
    assert_eq!(harness.jar(LOOPBACK_DOCUMENT), names(&["own", "tracker"]));

    // The same document in a page on localhost: third party. It sees nothing, and what it writes is dropped.
    assert_eq!(
        harness.document_cookie(
            LOOPBACK_DOCUMENT,
            Some(PAGE_LOCALHOST),
            Some(TEST_WEBVIEW_ID)
        ),
        names(&[])
    );
    harness.set_document_cookies(
        LOOPBACK_DOCUMENT,
        Some(PAGE_LOCALHOST),
        Some(TEST_WEBVIEW_ID),
        &["dropped=1"],
    );
    assert_eq!(harness.jar(LOOPBACK_DOCUMENT), names(&["own", "tracker"]));

    // A document with no key and a web view the policy has not seen: unknown, which is third party.
    assert_eq!(
        harness.document_cookie(LOOPBACK_DOCUMENT, None, Some(web_view(5))),
        names(&[])
    );
    assert_eq!(
        harness.document_cookie(LOOPBACK_DOCUMENT, None, None),
        names(&[])
    );

    // On the allow list the third-party frame reads and writes again.
    policy.allow_third_party_cookies_on("localhost");
    assert_eq!(
        harness.document_cookie(
            LOOPBACK_DOCUMENT,
            Some(PAGE_LOCALHOST),
            Some(TEST_WEBVIEW_ID)
        ),
        names(&["own", "tracker"])
    );
    harness.set_document_cookies(
        LOOPBACK_DOCUMENT,
        Some(PAGE_LOCALHOST),
        Some(TEST_WEBVIEW_ID),
        &["allowed=1"],
    );
    assert_eq!(
        harness.jar(LOOPBACK_DOCUMENT),
        names(&["allowed", "own", "tracker"])
    );
}

#[test]
fn document_cookie_follows_samesite_for_a_cross_site_frame() {
    let _policy = ProcessPolicy::configure(|policy| policy.set_same_site_enforcement(true));
    let harness = Harness::new();
    harness.seed(LOOPBACK_DOCUMENT, "s=1; SameSite=Strict");
    harness.seed(LOOPBACK_DOCUMENT, "l=1; SameSite=Lax");
    harness.seed(LOOPBACK_DOCUMENT, "u=1");

    // Same site as the top level: everything is visible.
    assert_eq!(
        harness.document_cookie(
            LOOPBACK_DOCUMENT,
            Some(PAGE_LOOPBACK),
            Some(TEST_WEBVIEW_ID)
        ),
        names(&["s", "l", "u"])
    );
    // A frame of another site's page: only the cookie with no restriction.
    assert_eq!(
        harness.document_cookie(
            LOOPBACK_DOCUMENT,
            Some(PAGE_LOCALHOST),
            Some(TEST_WEBVIEW_ID)
        ),
        names(&["u"])
    );

    // Writing: the cross-site frame cannot set a Lax or Strict cookie, and `SameSite=None` needs `Secure` for
    // everyone. The unrestricted one goes in.
    harness.set_document_cookies(
        LOOPBACK_DOCUMENT,
        Some(PAGE_LOCALHOST),
        Some(TEST_WEBVIEW_ID),
        &["cross-lax=1; SameSite=Lax", "cross-plain=1"],
    );
    harness.set_document_cookies(
        LOOPBACK_DOCUMENT,
        Some(PAGE_LOOPBACK),
        Some(TEST_WEBVIEW_ID),
        &["own-lax=1; SameSite=Lax", "own-none=1; SameSite=None"],
    );
    assert_eq!(
        harness.jar(LOOPBACK_DOCUMENT),
        names(&["s", "l", "u", "cross-plain", "own-lax"])
    );
}

#[test]
fn the_document_messages_change_nothing_when_the_policy_is_off() {
    let _policy = ProcessPolicy::configure(|_| {});
    let harness = Harness::new();
    harness.seed(LOOPBACK_DOCUMENT, "s=1; SameSite=Strict");

    // A third-party frame, a cross-site frame, an unknown frame: Servo's behaviour, everything is visible.
    for (key, web_view) in [
        (Some(PAGE_LOCALHOST), Some(TEST_WEBVIEW_ID)),
        (Some(PAGE_LOOPBACK), None),
        (None, None),
    ] {
        assert_eq!(
            harness.document_cookie(LOOPBACK_DOCUMENT, key, web_view),
            names(&["s"])
        );
    }
    harness.set_document_cookies(
        LOOPBACK_DOCUMENT,
        Some(PAGE_LOCALHOST),
        None,
        &["w=1; SameSite=Lax"],
    );
    assert_eq!(harness.jar(LOOPBACK_DOCUMENT), names(&["s", "w"]));
}

#[test]
fn the_cookie_store_messages_are_answered_as_if_no_cookie_existed_while_blocking() {
    let url = "http://127.0.0.1:9000/";
    let _policy = ProcessPolicy::configure(|policy| policy.set_block_third_party_cookies(true));
    let mut harness = Harness::new();
    harness.seed(url, "sid=1");
    let (id, answers) = harness.cookie_store();

    harness.send(CoreResourceMsg::GetCookieDataForUrlAsync(
        id,
        parse(url),
        Some("sid".to_owned()),
    ));
    assert!(matches!(
        answers.recv().unwrap().data,
        CookieData::Get(None)
    ));

    harness.send(CoreResourceMsg::GetAllCookieDataForUrlAsync(
        id,
        parse(url),
        None,
    ));
    match answers.recv().unwrap().data {
        CookieData::GetAll(cookies) => assert!(cookies.is_empty()),
        other => panic!("expected GetAll, got {other:?}"),
    }

    // A write is ignored (and reported as done, like a dropped `document.cookie`), a delete deletes nothing.
    harness.send(CoreResourceMsg::SetCookieForUrlAsync(
        id,
        parse(url),
        Serde(cookie::Cookie::parse("written=1".to_owned()).unwrap()),
        CookieSource::NonHTTP,
    ));
    assert!(matches!(
        answers.recv().unwrap().data,
        CookieData::Set(Ok(()))
    ));
    // Servo 0.9's CookieStore.delete writes an expired cookie through the same async path.
    harness.send(CoreResourceMsg::SetCookieForUrlAsync(
        id,
        parse(url),
        Serde(cookie::Cookie::parse("sid=; Max-Age=0; Path=/".to_owned()).unwrap()),
        CookieSource::NonHTTP,
    ));
    assert!(matches!(
        answers.recv().unwrap().data,
        CookieData::Set(Ok(()))
    ));
    assert_eq!(harness.jar(url), names(&["sid"]));
}

#[test]
fn the_cookie_store_messages_work_as_before_while_the_policy_is_off() {
    let url = "http://127.0.0.1:9000/";
    let _policy = ProcessPolicy::configure(|_| {});
    let mut harness = Harness::new();
    harness.seed(url, "sid=1");
    let (id, answers) = harness.cookie_store();

    harness.send(CoreResourceMsg::GetCookieDataForUrlAsync(
        id,
        parse(url),
        Some("sid".to_owned()),
    ));
    match answers.recv().unwrap().data {
        CookieData::Get(Some(cookie)) => assert_eq!(cookie.into_inner().value(), "1"),
        other => panic!("expected the cookie, got {other:?}"),
    }
    harness.send(CoreResourceMsg::SetCookieForUrlAsync(
        id,
        parse(url),
        Serde(cookie::Cookie::parse("written=1".to_owned()).unwrap()),
        CookieSource::NonHTTP,
    ));
    assert!(matches!(
        answers.recv().unwrap().data,
        CookieData::Set(Ok(()))
    ));
    harness.send(CoreResourceMsg::SetCookieForUrlAsync(
        id,
        parse(url),
        Serde(cookie::Cookie::parse("sid=; Max-Age=0; Path=/".to_owned()).unwrap()),
        CookieSource::NonHTTP,
    ));
    assert!(matches!(
        answers.recv().unwrap().data,
        CookieData::Set(Ok(()))
    ));
    assert_eq!(harness.jar(url), names(&["written"]));
}

// ---------------------------------------------------------------------------------------------------
// A policy that is not configured changes nothing.
// ---------------------------------------------------------------------------------------------------

#[test]
fn a_policy_that_is_not_configured_changes_nothing() {
    let probe = Probe::new();
    let mut context = new_fetch_context(None, None);
    seed(&context, &probe.loopback("/"), &["tracker=1"]);

    // A third-party request in a page of another site: the cookie goes, the answer's cookie is stored, and no
    // `Sec-GPC` is added.
    let url = probe.loopback(&sets("/third", &["widget=1"]));
    run(&mut context, in_page(&url, PAGE_LOCALHOST));
    let seen = probe.only("/third");
    assert_eq!(seen.cookie.as_deref(), Some("tracker=1"));
    assert_eq!(seen.sec_gpc, None);
    assert_eq!(
        jar(&context, &probe.loopback("/")),
        names(&["tracker", "widget"])
    );

    // A request with no client, no web view and no key (what the existing tests build) is the same.
    let bare = RequestBuilder::new(None, claim(&probe.loopback("/bare")), Referrer::NoReferrer)
        .origin(origin_of(PAGE_LOCALHOST));
    run(&mut context, with_credentials(bare));
    assert_eq!(
        probe.only("/bare").cookie_names(),
        names(&["tracker", "widget"])
    );
    assert_eq!(
        context.state.net_policy.stats().third_party_cookies_blocked,
        0
    );
}

// ---------------------------------------------------------------------------------------------------
// Partitioned cookies in third-party contexts (CHIPS, EC7).
// ---------------------------------------------------------------------------------------------------

#[test]
fn a_partitioned_third_party_cookie_is_stored_and_sent_back_under_the_same_top_level_site_only() {
    let probe = Probe::tls();
    let mut context = chips();
    context.state =
        Arc::new(crate::certificate_exceptions::state_that_ignores_certificate_errors());
    context.state.net_policy.set_block_third_party_cookies(true);
    context.state.net_policy.set_chips_enabled(true);

    // A page on localhost embeds 127.0.0.1, which answers with a partitioned, secure cookie.
    let page_a = "https://localhost:1/";
    let set = probe.loopback(&sets(
        "/embed",
        &["sid=1; Secure; Partitioned; SameSite=None; Path=/"],
    ));
    run(&mut context, in_page(&set, page_a));
    // Not in the unpartitioned jar.
    assert_eq!(jar(&context, &probe.loopback("/")), names(&[]));

    // The same top-level site sends it back.
    run(&mut context, in_page(&probe.loopback("/a"), page_a));
    assert_eq!(probe.only("/a").cookie.as_deref(), Some("sid=1"));

    // Another top-level site (c.test, the page's site differs) sends none.
    let page_c = "https://c.test:1/";
    run(&mut context, in_page(&probe.loopback("/c"), page_c));
    assert_eq!(probe.only("/c").cookie, None);
}

#[test]
fn a_third_party_cookie_without_partitioned_is_still_dropped_with_chips_on() {
    let probe = Probe::new();
    let mut context = chips();
    let page = PAGE_LOCALHOST;
    let set = probe.loopback(&sets("/embed", &["plain=1; Path=/"]));
    run(&mut context, in_page(&set, page));
    assert_eq!(jar(&context, &probe.loopback("/")), names(&[]));
    run(&mut context, in_page(&probe.loopback("/a"), page));
    assert_eq!(probe.only("/a").cookie, None);
}

#[test]
fn with_chips_off_a_partitioned_third_party_cookie_is_dropped_like_any_other() {
    let probe = Probe::tls();
    let mut context = new_fetch_context(None, None);
    context.state =
        Arc::new(crate::certificate_exceptions::state_that_ignores_certificate_errors());
    context.state.net_policy.set_block_third_party_cookies(true);
    let page = "https://localhost:1/";
    let set = probe.loopback(&sets(
        "/embed",
        &["sid=1; Secure; Partitioned; SameSite=None; Path=/"],
    ));
    run(&mut context, in_page(&set, page));
    run(&mut context, in_page(&probe.loopback("/a"), page));
    assert_eq!(probe.only("/a").cookie, None);
    assert_eq!(jar(&context, &probe.loopback("/")), names(&[]));
}

#[test]
fn a_partitioned_cookie_in_a_first_party_response_is_kept_under_the_pages_own_site() {
    let probe = Probe::tls();
    let mut context = chips();
    context.state =
        Arc::new(crate::certificate_exceptions::state_that_ignores_certificate_errors());
    context.state.net_policy.set_block_third_party_cookies(true);
    context.state.net_policy.set_chips_enabled(true);
    // The top level is 127.0.0.1 and the cookie comes from 127.0.0.1: first party, the page's own site.
    let page = "https://127.0.0.1:1/";
    let url = probe.loopback(&sets(
        "/own",
        &["own=1; Partitioned; Secure; SameSite=None; Path=/"],
    ));
    run(&mut context, in_page(&url, page));
    // Not in the unpartitioned jar: it lives in the partition of the page's site.
    assert_eq!(jar(&context, &probe.loopback("/")), names(&[]));
    // The page's own site reads its partition back.
    run(&mut context, in_page(&probe.loopback("/again"), page));
    assert_eq!(probe.only("/again").cookie.as_deref(), Some("own=1"));
    // An embed of the same site (127.0.0.1) inside localhost is under another top-level site: no.
    run(
        &mut context,
        in_page(&probe.loopback("/x"), "https://localhost:1/"),
    );
    assert_eq!(probe.only("/x").cookie, None);
}

#[test]
fn a_worker_without_a_key_gets_no_partitioned_cookie_and_sets_none() {
    let probe = Probe::tls();
    let mut context = chips();
    context.state =
        Arc::new(crate::certificate_exceptions::state_that_ignores_certificate_errors());
    context.state.net_policy.set_block_third_party_cookies(true);
    context.state.net_policy.set_chips_enabled(true);
    let page = "https://localhost:1/";
    // Seed a partitioned cookie through a keyed embed first.
    let set = probe.loopback(&sets(
        "/embed",
        &["sid=1; Secure; Partitioned; SameSite=None; Path=/"],
    ));
    run(&mut context, in_page(&set, page));

    // A keyless worker has no top-level site: nothing is sent, and what it sets is refused.
    run(
        &mut context,
        from_keyless_worker(&probe.loopback("/worker")),
    );
    assert_eq!(probe.only("/worker").cookie, None);
    let set = probe.loopback(&sets(
        "/keyless",
        &["ghost=1; Secure; Partitioned; SameSite=None; Path=/"],
    ));
    run(&mut context, from_keyless_worker(&set));
    run(&mut context, in_page(&probe.loopback("/after"), page));
    assert_eq!(probe.only("/after").cookie.as_deref(), Some("sid=1"));
}

#[test]
fn document_cookie_in_a_third_party_frame_reads_and_writes_only_partitioned_cookies() {
    // `document.cookie` of a document served over TLS, so that a `Secure` (partitioned) cookie can be
    // written: the storage model refuses `Secure` for an insecure origin.
    const HTTPS_LOOPBACK_DOCUMENT: &str = "https://127.0.0.1:9000/frame";
    let mut policy = ProcessPolicy::configure(|policy| {
        policy.set_block_third_party_cookies(true);
        policy.set_chips_enabled(true);
    });
    let harness = Harness::new();
    harness.seed(HTTPS_LOOPBACK_DOCUMENT, "tracker=1");

    // A document on 127.0.0.1 in a page on localhost: third party. It does not read the unpartitioned jar.
    assert_eq!(
        harness.document_cookie(
            HTTPS_LOOPBACK_DOCUMENT,
            Some(PAGE_LOCALHOST),
            Some(TEST_WEBVIEW_ID)
        ),
        names(&[])
    );
    // Its write of an unpartitioned cookie is dropped...
    harness.set_document_cookies(
        HTTPS_LOOPBACK_DOCUMENT,
        Some(PAGE_LOCALHOST),
        Some(TEST_WEBVIEW_ID),
        &["dropped=1"],
    );
    assert_eq!(harness.jar(HTTPS_LOOPBACK_DOCUMENT), names(&["tracker"]));
    // ...and a partitioned one is written to the partition of the top-level site and reads back there only.
    harness.set_document_cookies(
        HTTPS_LOOPBACK_DOCUMENT,
        Some(PAGE_LOCALHOST),
        Some(TEST_WEBVIEW_ID),
        &["part=1; Partitioned; Secure; SameSite=None"],
    );
    assert_eq!(
        harness.document_cookie(
            HTTPS_LOOPBACK_DOCUMENT,
            Some(PAGE_LOCALHOST),
            Some(TEST_WEBVIEW_ID)
        ),
        names(&["part"])
    );
    // The first-party document (top level 127.0.0.1) sees the unpartitioned tracker, not the partition of
    // localhost.
    assert_eq!(
        harness.document_cookie(
            HTTPS_LOOPBACK_DOCUMENT,
            Some(PAGE_LOOPBACK),
            Some(TEST_WEBVIEW_ID)
        ),
        names(&["tracker"])
    );
    policy.allow_third_party_cookies_on("localhost");
}

#[test]
fn cookie_access_is_nothing_when_the_top_level_site_is_unknown_and_blocking_is_on() {
    let probe = Probe::new();
    let mut context = chips();
    // A request whose client carries no partition key has no top-level site: it gets nothing, even with
    // CHIPS on, and what it sets is refused.
    let url = probe.loopback(&sets(
        "/unknown",
        &["u=1; Secure; Partitioned; SameSite=None"],
    ));
    let origin = origin_of(PAGE_LOCALHOST);
    let builder = with_credentials(
        RequestBuilder::new(Some(TEST_WEBVIEW_ID), claim(&url), Referrer::NoReferrer)
            .origin(origin.clone())
            .client(client(origin, false, None)),
    );
    run(&mut context, builder);
    assert_eq!(probe.only("/unknown").cookie, None);
    assert_eq!(jar(&context, &probe.loopback("/")), names(&[]));
}

#[test]
fn a_signin_pair_gives_the_embedded_site_its_cookies_only_under_the_paired_top_level_site() {
    let probe = Probe::new();
    let mut context = blocking();
    context.state.net_policy.allow_third_party_cookies_between(
        "127.0.0.1".to_owned(),
        "a.test".to_owned(),
        true,
    );

    // 127.0.0.1 is embedded in a.test: the pair makes it first party, so its cookie is stored and sent.
    let page_a = "http://a.test:1/";
    let set = probe.loopback(&sets("/paired", &["pair=1"]));
    run(&mut context, in_page(&set, page_a));
    run(&mut context, in_page(&probe.loopback("/read"), page_a));
    assert_eq!(probe.only("/read").cookie.as_deref(), Some("pair=1"));

    // The same embed under another top-level site gets nothing.
    run(
        &mut context,
        in_page(&probe.loopback("/other"), "http://c.test:1/"),
    );
    assert_eq!(probe.only("/other").cookie, None);

    // The pair is one-directional: a.test embedded in 127.0.0.1 is not covered, so localhost's cookie stays home.
    seed(&context, &probe.localhost("/"), &["own=1"]);
    run(
        &mut context,
        in_page(&probe.localhost("/reverse"), PAGE_LOOPBACK),
    );
    assert_eq!(probe.only("/reverse").cookie, None);
}

// ---------------------------------------------------------------------------------------------------
// The guard: a cookie is attached and stored only behind the policy check.
// ---------------------------------------------------------------------------------------------------

#[test]
fn http_loader_attaches_and_stores_cookies_only_behind_the_policy_check() {
    let source = include_str!("../http_loader.rs");
    let lines: Vec<&str> = source.lines().collect();
    for function in ["set_request_cookies", "set_cookies_from_headers"] {
        let call = format!("{function}(");
        let mut calls = 0;
        for (index, line) in lines.iter().enumerate() {
            let line = line.trim_start();
            if line.starts_with("//") || !line.contains(&call) {
                continue;
            }
            // The definition is not a call.
            if line.starts_with("fn ")
                || line.starts_with("pub fn ")
                || line.starts_with("pub(crate) fn ")
            {
                continue;
            }
            calls += 1;
            let before = &lines[index.saturating_sub(6)..index];
            assert!(
                before.iter().any(|earlier| {
                    let earlier = earlier.trim_start();
                    !earlier.starts_with("//")
                        && (earlier.contains("cookie_access(") || earlier.contains("scope.access"))
                }),
                "{function} is called at http_loader.rs:{} outside the network policy's `cookie_access` check",
                index + 1
            );
        }
        assert_eq!(
            calls, 1,
            "{function} has exactly one call in http_loader.rs (the guarded one); a second call needs its own review"
        );
    }
}
