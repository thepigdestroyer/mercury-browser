// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The bundled rules, end to end: what the shipped data removes and unwraps, and that the data
//! files are well formed.

use mercury_url_clean::{Cleaner, Options, Purpose, Sources, clean_link};
use url::Url;

fn url(text: &str) -> Url {
    Url::parse(text).expect("the test URL is valid")
}

fn navigate(text: &str) -> String {
    Cleaner::bundled()
        .clean(&url(text), Purpose::Navigate, Options::ALL)
        .url
        .to_string()
}

#[test]
fn tracking_parameters_are_removed_on_any_site() {
    for (input, expected) in [
        (
            "https://news.example/a?utm_source=x&id=7",
            "https://news.example/a?id=7",
        ),
        (
            "https://news.example/a?fbclid=abc",
            "https://news.example/a",
        ),
        (
            "https://shop.example/p?gclid=abc&q=shoes",
            "https://shop.example/p?q=shoes",
        ),
        (
            "https://shop.example/p?msclkid=abc&q=shoes",
            "https://shop.example/p?q=shoes",
        ),
        (
            "https://mail.example/v?mc_eid=abc&page=2",
            "https://mail.example/v?page=2",
        ),
    ] {
        assert_eq!(navigate(input), expected, "{input}");
    }
}

#[test]
fn a_numeric_s_is_removed_only_on_twitter_and_x() {
    assert_eq!(
        navigate("https://news.example/list?s=2024&page=2"),
        "https://news.example/list?s=2024&page=2",
        "s is an ordinary search parameter elsewhere"
    );
    assert_eq!(
        navigate("https://twitter.com/a/status/1?s=20"),
        "https://twitter.com/a/status/1"
    );
    assert_eq!(navigate("https://x.com/a?s=20"), "https://x.com/a");
}

#[test]
fn ordinary_parameters_are_kept() {
    for text in [
        "https://news.example/a?id=7",
        "https://search.example/?q=",
        "https://news.example/list?page=2",
    ] {
        assert_eq!(navigate(text), text, "{text}");
    }
}

#[test]
fn brave_site_rules_apply_on_their_own_sites() {
    assert_eq!(
        navigate("https://www.amazon.com/dp/B0?tag=affiliate-20&keywords=kettle&th=1"),
        "https://www.amazon.com/dp/B0"
    );
    assert_eq!(
        navigate("https://www.facebook.com/page?__tn__=K-R&id=7"),
        "https://www.facebook.com/page?id=7"
    );
}

#[test]
fn copy_only_parameters_are_removed_only_when_copying() {
    let text = url("https://news.example/a?shareid=abc&id=7");
    let navigated = Cleaner::bundled().clean(&text, Purpose::Navigate, Options::ALL);
    assert_eq!(navigated.url, text);
    let copied = Cleaner::bundled().clean(&text, Purpose::Copy, Options::ALL);
    assert_eq!(copied.url.as_str(), "https://news.example/a?id=7");
}

#[test]
fn the_google_linker_is_only_removed_when_copying() {
    let sign_in = url("https://accounts.google.com/signin?_gl=1*abc&id=7");
    let navigated = Cleaner::bundled().clean(&sign_in, Purpose::Navigate, Options::ALL);
    assert_eq!(
        navigated.url, sign_in,
        "a sign-in keeps the cross-domain linker"
    );
    let copied = Cleaner::bundled().clean(&sign_in, Purpose::Copy, Options::ALL);
    assert_eq!(
        copied.url.as_str(),
        "https://accounts.google.com/signin?id=7"
    );
}

#[test]
fn switches_off_leave_that_kind_alone() {
    let text = url("https://news.example/a?utm_source=x&id=7");
    let no_strip = Cleaner::bundled().clean(
        &text,
        Purpose::Navigate,
        Options {
            strip_params: false,
            ..Options::ALL
        },
    );
    assert_eq!(no_strip.url, text);
    assert!(
        !Cleaner::bundled()
            .clean(&text, Purpose::Navigate, Options::NONE)
            .changed()
    );
}

#[test]
fn a_bounce_wrapper_unwraps_to_its_destination() {
    assert_eq!(
        navigate("https://www.anrdoezrs.net/click-123?url=https%3A%2F%2Fnews.example%2Fa%3Fid%3D7"),
        "https://news.example/a?id=7"
    );
}

#[test]
fn a_youtube_short_link_unwraps_to_the_video() {
    assert_eq!(
        navigate("https://y2u.be/dQw4w9WgXcQ"),
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
    );
}

#[test]
fn an_amp_cache_address_unwraps_to_the_publisher_page() {
    assert_eq!(
        navigate("https://news-example-com.cdn.ampproject.org/c/s/news.example/a?amp_js_v=0.1"),
        "https://news.example/a?amp_js_v=0.1"
    );
}

#[test]
fn a_two_wrapper_chain_unwraps_and_a_six_wrapper_chain_stops_at_five() {
    let mut address = "https://news.example/a".to_owned();
    for _ in 0..2 {
        let encoded: String = url::form_urlencoded::byte_serialize(address.as_bytes()).collect();
        address = format!("https://www.anrdoezrs.net/click-1?url={encoded}");
    }
    assert_eq!(navigate(&address), "https://news.example/a");

    let mut address = "https://news.example/a".to_owned();
    for _ in 0..6 {
        let encoded: String = url::form_urlencoded::byte_serialize(address.as_bytes()).collect();
        address = format!("https://www.anrdoezrs.net/click-1?url={encoded}");
    }
    let stopped = Cleaner::bundled().clean(&url(&address), Purpose::Navigate, Options::ALL);
    assert_eq!(stopped.steps.len(), mercury_url_clean::MAX_HOPS);
    assert!(
        stopped
            .url
            .as_str()
            .starts_with("https://www.anrdoezrs.net/click-1?url=")
    );
}

#[test]
fn a_cycle_stops_without_looping() {
    let cleaned = Cleaner::bundled().clean(
        &url("https://www.anrdoezrs.net/click-1?url=https%3A%2F%2Fwww.anrdoezrs.net%2Fclick-1%3Furl%3Dhttps%253A%252F%252Fwww.anrdoezrs.net%252Fclick-1"),
        Purpose::Navigate,
        Options::ALL,
    );
    assert!(cleaned.steps.len() <= mercury_url_clean::MAX_HOPS);
}

#[test]
fn cleaning_is_idempotent_over_a_corpus() {
    let corpus = [
        "https://news.example/a?utm_source=x&id=7",
        "https://shop.example/p?gclid=abc&q=shoes&fbclid=1",
        "https://www.amazon.com/dp/B0?tag=affiliate-20&keywords=kettle&ref_=sr_1_1",
        "https://www.facebook.com/page?__tn__=K-R&id=7&__cft__%5B0%5D=abc",
        "https://youtu.be/dQw4w9WgXcQ?si=abc123",
        "https://y2u.be/dQw4w9WgXcQ?utm_source=x",
        "https://news-example-com.cdn.ampproject.org/c/s/news.example/a?utm_medium=x",
        "https://www.anrdoezrs.net/click-1?url=https%3A%2F%2Fnews.example%2Fa%3Futm_source%3Dx",
        "https://news.example/a#frag?utm_source=x",
        "https://news.example/a?a&&b&utm_source=x",
        "https://news.example/a?utm_source=",
        "https://news.example/?",
        "https://news.example/a?UTM_Source=x&UTM_Medium=y",
        "https://news.example/a?id=7&utm_source=x&page=2",
        "https://192.168.1.1/a?utm_source=x",
        "https://localhost:8080/a?utm_source=x",
        "https://user:pass@news.example/a?utm_source=x",
        "http://news.example/a?utm_content=x",
        "https://news.example/?mc_eid=1&mc_cid=2",
        "https://news.example/?mc_cid=2",
        "https://news.example/?s=20",
        "https://twitter.com/x?s=20",
        "https://twitter.com/x?s=abc",
        "https://news.example/?_hsenc=1&_hsmi=2",
        "https://news.example/?igshid=1&spm=2",
        "https://news.example/?trk=feed&trkid=3",
        "https://news.example/?ocid=1",
        "https://news.example/?_ga=2&_gl=3",
        "https://news.example/?yclid=1",
        "https://news.example/?ttclid=1",
        "https://news.example/?twclid=1",
        "https://news.example/?wbraid=1",
        "https://news.example/?gbraid=1",
        "https://news.example/?dclid=1",
        "https://news.example/?gclsrc=1",
        "https://news.example/?li_fat_id=1",
        "https://news.example/?vero_id=1",
        "https://news.example/?oly_anon_id=1",
        "https://news.example/?oly_enc_id=1",
        "https://news.example/?wickedid=1",
        "https://news.example/?s_cid=1",
        "https://news.example/?ref=1",
        "https://news.example/?q=utm_source%3Dx",
        "https://news.example/a?x=%26utm_source%3Dx",
        "https://news.example/a?x=1&utm_source=%E2%9C%93",
        "https://news.example/a?utm_source=x#f",
        "https://news.example/a?utm_source=x&utm_medium=y&utm_campaign=z",
        "https://news.example/a?utm_source=x&&&id=1",
        "https://news.example/a?=x&utm_source=y",
        "https://news.example/a?__cft__%5B0%5D=1&x=2",
        "https://news.example/a?x=%ZZ&utm_source=1",
        "https://news.example/a?utm_term=t",
        "https://news.example/a?utm_content=c",
        "https://news.example/a?utm_id=i",
        "https://news.example/a?utm_referrer=r",
        "https://news.example/a?utm_name=n",
        "https://news.example/a?utm_brand=b",
        "https://news.example/a?utm_social=s",
        "https://news.example/a?utm_pubreferrer=p",
        "https://news.example/a?utm_cid=c",
        "https://news.example/a?utm_place=p",
        "https://news.example/a?utm_placement=p",
        "https://news.example/a?utm_",
        "https://news.example/a?utm",
        "https://news.example/a?utm=",
        "https://news.example/a?q=1&r=2&s=3",
        "https://news.example/a?keep=1&utm_source=x&keep2=2",
        "https://news.example/a?x=1&%75tm_source=x",
        "https://news.example/a?utm%5Fsource=x",
        "https://news.example/a?utm_source=x&utm_source=y",
        "https://news.example/a?utm_source=x&amp;id=1",
        "https://news.example/a?id=7&utm_source=x&utm_medium=y&utm_campaign=z&utm_term=t&utm_content=c",
    ];
    for text in corpus {
        let once = Cleaner::bundled().clean(&url(text), Purpose::Navigate, Options::ALL);
        let twice = Cleaner::bundled().clean(&once.url, Purpose::Navigate, Options::ALL);
        assert_eq!(twice.url, once.url, "{text}");
        assert!(!twice.changed(), "{text} changed again: {:?}", twice.steps);
    }
}

/// A plausible wrapper address for `include`, carrying `value` in `param`.
fn wrapper_address(include: &str, param: &str, value: &str) -> String {
    let base = include
        .replacen("*://*.", "https://www.", 1)
        .replacen("*://", "https://", 1)
        .trim_end_matches("?*")
        .trim_end_matches('?')
        .replace('*', "x");
    let separator = '?';
    let encoded: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
    format!("{base}{separator}{param}={encoded}")
}

#[test]
fn every_redirect_entry_unwraps_a_url_built_from_its_first_include() {
    use base64::Engine;
    let entries: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../data/debounce.json")).expect("debounce.json parses");
    let planted = "https://news.example/a?id=7";
    let mut checked = 0;
    for entry in &entries {
        let action = entry["action"].as_str().expect("an action");
        if !matches!(action, "redirect" | "base64,redirect") {
            continue;
        }
        let include = entry["include"][0].as_str().expect("an include pattern");
        let param = entry["param"].as_str().expect("a param");
        let value = if action == "base64,redirect" {
            base64::engine::general_purpose::STANDARD.encode(planted)
        } else {
            planted.to_owned()
        };
        if include.ends_with('?') {
            continue;
        }
        let address = wrapper_address(include, param, &value);
        let cleaned = Cleaner::bundled().clean(&url(&address), Purpose::Navigate, Options::ALL);
        assert_eq!(cleaned.url.as_str(), planted, "{include} via {address}");
        checked += 1;
    }
    assert_eq!(
        checked, 36,
        "every redirect and base64 entry except the bare-query Lever pattern"
    );
}

#[test]
fn data_files_parse_and_compile() {
    let sources = Sources {
        debounce: include_str!("../data/debounce.json"),
        scoped: include_str!("../data/clean-urls.json"),
        general: include_str!("../data/general-params.json"),
        copy: include_str!("../data/copy-clean.json"),
    };
    Cleaner::from_sources(&sources).expect("every bundled file parses and compiles");
}

#[test]
fn a_url_longer_than_the_limit_is_unchanged() {
    let long = format!(
        "https://news.example/a?utm_source=x&pad={}",
        "a".repeat(mercury_url_clean::MAX_URL_BYTES)
    );
    assert_eq!(navigate(&long), long);
}

#[test]
fn clean_link_copies_without_tracking() {
    assert_eq!(
        clean_link(
            "https://news.example/a?shareid=abc",
            Purpose::Copy,
            Options::ALL
        ),
        Some("https://news.example/a".to_owned())
    );
    assert_eq!(
        clean_link(
            "https://news.example/a?shareid=abc",
            Purpose::Navigate,
            Options::ALL
        ),
        None
    );
}
