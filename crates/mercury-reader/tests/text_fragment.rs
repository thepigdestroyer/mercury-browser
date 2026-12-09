// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Text-fragment parsing and matching.

use mercury_reader::text_fragment::{
    TextFragment, match_fragment, parse_fragment_directives, percent_decode,
};

fn start(text: &str) -> TextFragment {
    TextFragment {
        start: text.to_owned(),
        ..TextFragment::default()
    }
}

#[test]
fn one_directive() {
    let fragments = parse_fragment_directives("#:~:text=Hello%20world");
    assert_eq!(fragments, [start("Hello world")]);
}

#[test]
fn several_directives() {
    let fragments = parse_fragment_directives("#:~:text=one&text=two&other=three");
    assert_eq!(fragments, [start("one"), start("two")]);
}

#[test]
fn without_the_leading_hash() {
    assert_eq!(parse_fragment_directives(":~:text=x"), [start("x")]);
}

#[test]
fn a_fragment_without_a_text_directive_has_none() {
    assert!(parse_fragment_directives("#section").is_empty());
    assert!(parse_fragment_directives("#:~:other=x").is_empty());
    assert!(parse_fragment_directives("#:~:text=").is_empty());
}

#[test]
fn prefix_and_suffix() {
    let fragments = parse_fragment_directives("#:~:text=before-,middle,-after");
    assert_eq!(
        fragments,
        [TextFragment {
            prefix: Some("before".to_owned()),
            start: "middle".to_owned(),
            end: None,
            suffix: Some("after".to_owned()),
        }]
    );
}

#[test]
fn a_start_and_an_end() {
    let fragments = parse_fragment_directives("#:~:text=first,last");
    assert_eq!(
        fragments,
        [TextFragment {
            prefix: None,
            start: "first".to_owned(),
            end: Some("last".to_owned()),
            suffix: None,
        }]
    );
}

#[test]
fn everything_at_once() {
    let fragments = parse_fragment_directives("#:~:text=pre-,start,end,-suf");
    assert_eq!(
        fragments,
        [TextFragment {
            prefix: Some("pre".to_owned()),
            start: "start".to_owned(),
            end: Some("end".to_owned()),
            suffix: Some("suf".to_owned()),
        }]
    );
}

#[test]
fn an_encoded_comma_is_text_not_a_separator() {
    let fragments = parse_fragment_directives("#:~:text=a%2Cb");
    assert_eq!(fragments, [start("a,b")]);
}

#[test]
fn utf8_is_decoded() {
    let fragments = parse_fragment_directives("#:~:text=caf%C3%A9%20%E6%97%A5");
    assert_eq!(fragments, [start("café 日")]);
}

#[test]
fn a_broken_escape_is_kept_literally() {
    assert_eq!(percent_decode("100%"), "100%");
    assert_eq!(percent_decode("%zz"), "%zz");
}

#[test]
fn matching_is_case_insensitive() {
    let text = "The Quick brown fox";
    assert_eq!(match_fragment(text, &start("quick")), Some(4..9));
    assert_eq!(match_fragment(text, &start("BROWN")), Some(10..15));
}

#[test]
fn a_match_at_a_word_boundary_is_preferred() {
    let text = "scatter cat";
    // "cat" occurs inside "scatter" first, but the standalone one is preferred.
    assert_eq!(match_fragment(text, &start("cat")), Some(8..11));
}

#[test]
fn the_first_match_is_used_when_none_is_at_a_boundary() {
    let text = "concatenate";
    assert_eq!(match_fragment(text, &start("cat")), Some(3..6));
}

#[test]
fn prefix_and_suffix_must_be_adjacent() {
    let text = "the cat sat";
    let fragment = TextFragment {
        prefix: Some("the ".to_owned()),
        start: "cat".to_owned(),
        suffix: Some(" sat".to_owned()),
        ..TextFragment::default()
    };
    assert_eq!(match_fragment(text, &fragment), Some(4..7));
    let fragment = TextFragment {
        prefix: Some("a ".to_owned()),
        ..fragment
    };
    assert_eq!(match_fragment(text, &fragment), None);
}

#[test]
fn the_end_extends_the_range() {
    let text = "alpha beta gamma";
    let fragment = TextFragment {
        start: "beta".to_owned(),
        end: Some("gamma".to_owned()),
        ..TextFragment::default()
    };
    assert_eq!(match_fragment(text, &fragment), Some(6..16));
}

#[test]
fn no_match() {
    assert_eq!(match_fragment("nothing here", &start("absent")), None);
    let fragment = TextFragment {
        start: "nothing".to_owned(),
        end: Some("absent".to_owned()),
        ..TextFragment::default()
    };
    assert_eq!(match_fragment("nothing here", &fragment), None);
}

#[test]
fn an_empty_start_matches_nothing() {
    assert_eq!(match_fragment("text", &start("")), None);
}

#[test]
fn a_multibyte_text_keeps_byte_ranges_on_char_boundaries() {
    let text = "héllo wörld";
    let range = match_fragment(text, &start("wörld")).expect("a match");
    assert_eq!(&text[range], "wörld");
}
