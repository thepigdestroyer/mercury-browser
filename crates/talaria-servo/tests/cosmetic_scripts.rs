// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The cosmetic page scripts (`resources/cosmetic/*.js`), run in boa_engine, a JavaScript engine
//! written in Rust, so no Node.js is needed. Each case (`cosmetic/cases.js`) runs in a fresh
//! `Context`, a realm of its own, against the fake DOM of `cosmetic/fake_dom.js`; the scripts are
//! called exactly as `talaria-servo/src/cosmetic.rs` calls them in the browser.

use boa_engine::{Context, Source};

const BOOTSTRAP: &str = include_str!("../resources/cosmetic/bootstrap.js");
const PROCEDURAL: &str = include_str!("../resources/cosmetic/procedural.js");
const PICKER: &str = include_str!("../resources/cosmetic/picker.js");
const FAKE_DOM: &str = include_str!("cosmetic/fake_dom.js");
const CASES: &str = include_str!("cosmetic/cases.js");

fn context() -> Context {
    let mut context = Context::default();
    // The scripts as source text (the fake DOM composes calls from them) and the procedural
    // filter as a function (the bootstrap receives it). boa's Function.prototype.toString does
    // not return the source, so the text is handed over separately.
    let prelude = format!(
        "globalThis.__bootstrapSource = {};\n\
         globalThis.__proceduralSource = {};\n\
         globalThis.__procedural = ({});\n\
         globalThis.__pickerSource = {};",
        serde_json::to_string(BOOTSTRAP).expect("a script is a string"),
        serde_json::to_string(PROCEDURAL).expect("a script is a string"),
        PROCEDURAL,
        serde_json::to_string(PICKER).expect("a script is a string"),
    );
    for (name, source) in [
        ("the scripts", prelude),
        ("the fake DOM", FAKE_DOM.to_owned()),
        ("the cases", CASES.to_owned()),
    ] {
        if let Err(error) = context.eval(Source::from_bytes(&source)) {
            panic!("{name} did not load: {error}");
        }
    }
    context
}

fn run_case(name: &str) {
    let mut context = context();
    let call = format!(
        "runCase({})",
        serde_json::to_string(name).expect("a case name is a string")
    );
    if let Err(error) = context.eval(Source::from_bytes(&call)) {
        panic!("{name}: {error}");
    }
}

macro_rules! cases {
    ($($test:ident => $name:literal,)*) => {
        $(
            #[test]
            fn $test() {
                run_case($name);
            }
        )*

        /// Every case in `cases.js` has a test here, and every test a case.
        #[test]
        fn every_case_runs() {
            let mut context = context();
            let names = context
                .eval(Source::from_bytes("caseNames()"))
                .expect("the case names")
                .to_string(&mut context)
                .expect("a string")
                .to_std_string_escaped();
            let defined = names.lines().collect::<Vec<_>>();
            assert_eq!(defined, vec![$($name),*]);
        }
    };
}

cases! {
    a_css_selector_finds_the_elements => "a css selector finds the elements",
    a_filter_given_as_the_engine_s_json_text_is_parsed => "a filter given as the engine's JSON text is parsed",
    a_second_css_selector_keeps_the_first_match_s_descendants => "a second css-selector keeps the first match's descendants",
    has_text_keeps_the_elements_that_contain_the_text_any_case => "has-text keeps the elements that contain the text, any case",
    min_text_length_keeps_the_long_elements => "min-text-length keeps the long elements",
    matches_css_reads_the_computed_style => "matches-css reads the computed style",
    matches_attr_reads_attributes => "matches-attr reads attributes",
    matches_attr_reads_suffixed_and_contained_values => "matches-attr reads suffixed and contained values",
    matches_path_tests_the_document_path => "matches-path tests the document path",
    upward_replaces_an_element_with_its_matching_ancestor => "upward replaces an element with its matching ancestor",
    xpath_finds_the_snapshot_s_element_nodes => "xpath finds the snapshot's element nodes",
    xpath_keeps_each_node_once => "xpath keeps each node once",
    an_unsupported_operator_answers_empty_never_throws => "an unsupported operator answers empty, never throws",
    a_malformed_filter_answers_empty_never_throws => "a malformed filter answers empty, never throws",
    a_broken_selector_on_the_page_answers_empty_never_throws => "a broken selector on the page answers empty, never throws",
    the_element_limit_is_kept => "the element limit is kept",
    hide_rules_become_one_style_element => "hide rules become one style element",
    a_selector_that_would_end_its_rule_is_skipped_the_rest_apply => "a selector that would end its rule is skipped, the rest apply",
    a_selector_with_a_comment_or_a_trailing_escape_is_skipped => "a selector with a comment or a trailing escape is skipped",
    zapped_selectors_and_boosts_css_are_added => "zapped selectors and Boosts CSS are added",
    style_actions_from_the_lists_are_added => "style actions from the lists are added",
    procedural_filters_hide_their_matches => "procedural filters hide their matches",
    a_procedural_style_action_is_applied => "a procedural style action is applied",
    a_procedural_remove_action_removes_the_element => "a procedural remove action removes the element",
    scriptlets_run_once => "scriptlets run once",
    the_answer_lists_classes_and_ids_sorted => "the answer lists classes and ids, sorted",
    the_class_and_id_answer_is_bounded => "the class and id answer is bounded",
    page_text_is_quoted_not_pasted_into_the_answer => "page text is quoted, not pasted, into the answer",
    a_hostile_document_does_not_break_the_answer => "a hostile document does not break the answer",
    new_elements_are_re_checked_by_the_mutation_observer => "new elements are re-checked by the mutation observer",
    poll_is_idle_before_start => "poll is idle before start",
    start_installs_the_picker_and_poll_says_picking => "start installs the picker and poll says picking",
    a_click_picks_the_id_selector => "a click picks the id selector",
    an_id_that_is_not_ascii_is_escaped_losslessly => "an id that is not ascii is escaped losslessly",
    a_class_chain_when_there_is_no_id => "a class chain when there is no id",
    a_child_path_when_nothing_else_is_unique => "a child path when nothing else is unique",
    escape_cancels_the_picker => "escape cancels the picker",
    stop_removes_the_overlay_and_the_state => "stop removes the overlay and the state",
}
