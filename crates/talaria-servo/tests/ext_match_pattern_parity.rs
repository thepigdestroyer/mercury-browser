// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! One URL corpus through the two match-pattern implementations (spec D8): the engine's
//! (`servo::MatchPatternSet`, in `servo-embedder-traits`) and the shell's
//! (`mercury_extensions::match_pattern`). The engine cannot depend on `mercury-extensions`, so
//! this test is where the two grammars are pinned together.

use mercury_extensions::match_pattern::MatchPatternSet as ShellSet;
use servo::MatchPatternSet as EngineSet;
use url::Url;

fn url(text: &str) -> Url {
    Url::parse(text).expect("the test URL parses")
}

/// Both matchers on one pattern and one URL.
fn both(pattern: &str, text: &str) -> (bool, bool) {
    let (engine, engine_errors) = EngineSet::parse(&[pattern]);
    assert!(engine_errors.is_empty(), "{pattern}: {engine_errors:?}");
    let shell = ShellSet::parse_all([pattern]).expect("the shell matcher parses the pattern");
    (engine.matches(&url(text)), shell.matches(&url(text)))
}

/// The cases the two implementations must agree on.
#[test]
fn the_two_matchers_agree_on_the_shared_grammar() {
    let cases: &[(&str, &str, bool)] = &[
        // Exact scheme, host and path wildcard.
        ("https://example.com/*", "https://example.com/", true),
        ("https://example.com/*", "https://example.com/a/b?c=d", true),
        ("https://example.com/*", "https://example.com:443/x", true),
        ("https://example.com/*", "http://example.com/", false),
        ("https://example.com/*", "https://sub.example.com/", false),
        ("https://example.com/*", "https://example.org/", false),
        // Subdomain patterns are on a label boundary.
        ("https://*.example.com/*", "https://example.com/", true),
        ("https://*.example.com/*", "https://a.example.com/", true),
        ("https://*.example.com/*", "https://a.b.example.com/", true),
        ("https://*.example.com/*", "https://badexample.com/", false),
        // The wildcard scheme covers http and https in both.
        ("*://example.com/*", "http://example.com/", true),
        ("*://example.com/*", "https://example.com/", true),
        // An explicit port.
        (
            "http://example.com:8080/*",
            "http://example.com:8080/x",
            true,
        ),
        ("http://example.com:8080/*", "http://example.com/x", false),
        // Paths: `/` is exact, `*` spans path and query, the fragment is ignored.
        ("https://example.com/", "https://example.com/", true),
        ("https://example.com/", "https://example.com/x", false),
        ("https://example.com/a/*", "https://example.com/a/b?c", true),
        (
            "https://example.com/a/*",
            "https://example.com/a/b#frag",
            true,
        ),
        ("https://example.com/a/*", "https://example.com/b/a", false),
        // Host case is folded, the path is not.
        ("https://EXAMPLE.com/A", "https://example.COM/A", true),
        ("https://example.com/A", "https://example.com/a", false),
        // file: has no host, and all_urls covers it.
        ("file:///tmp/*", "file:///tmp/a.html", true),
        ("<all_urls>", "file:///tmp/a.html", true),
        ("<all_urls>", "https://example.com/", true),
        ("<all_urls>", "ftp://example.com/x", true),
    ];
    let mut failures = Vec::new();
    for &(pattern, text, expected) in cases {
        let (engine, shell) = both(pattern, text);
        if engine != expected || shell != expected {
            failures.push(format!(
                "{pattern} on {text}: engine {engine}, shell {shell}, expected {expected}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Two documented differences, pinned so that a change to either implementation is noticed:
///
/// * the engine's `*` scheme covers ws and wss (MDN's list, and the lane spec); the shell's
///   narrow reading is http and https only;
/// * a pattern without a port matches the scheme's default port only in the engine (Chrome),
///   while the shell treats a missing port as any port (Firefox).
#[test]
fn the_documented_differences_stay_what_they_are() {
    let (engine, shell) = both("*://example.com/*", "ws://example.com/");
    assert!(engine);
    assert!(!shell);

    let (engine, shell) = both("https://example.com/*", "https://example.com:8443/");
    assert!(!engine);
    assert!(shell);
}
