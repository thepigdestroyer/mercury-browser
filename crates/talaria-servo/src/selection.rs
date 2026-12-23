// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Look Up's selection read: the page script and the strict parse of its answer. See
//! `selection.js` for what the page can do to it; the text is never logged.

use servo::{JSValue, JavaScriptEvaluationError};

const SCRIPT: &str = include_str!("selection.js");
/// `MAX_TEXT` in the script, in UTF-16 units.
const MAX_TEXT_UNITS: usize = 250;

/// The script, a constant: nothing from the page or the shell is put into it.
pub(crate) fn script() -> String {
    SCRIPT.to_owned()
}

/// `ok;<text>` or `none`; anything else, a failed read, or a non-string answer is `None`.
/// The text is cut at [`MAX_TEXT_UNITS`] UTF-16 units (and a lone surrogate at the cut is
/// dropped).
pub(crate) fn selection_read(result: Result<JSValue, JavaScriptEvaluationError>) -> Option<String> {
    let answer = match result {
        Ok(JSValue::String(answer)) => answer,
        Ok(_) => return None,
        Err(error) => {
            log::debug!(
                "the selection script did not run: {}",
                evaluation_error_kind(&error)
            );
            return None;
        }
    };
    parse(&answer)
}

fn parse(answer: &str) -> Option<String> {
    let text = answer.strip_prefix("ok;")?;
    if text.is_empty() {
        return None;
    }
    let mut units = text
        .encode_utf16()
        .take(MAX_TEXT_UNITS)
        .collect::<Vec<u16>>();
    // Do not leave half of a surrogate pair at the cut.
    if units
        .last()
        .is_some_and(|unit| (0xd800..0xdc00).contains(unit))
    {
        units.pop();
    }
    String::from_utf16(&units).ok()
}

fn evaluation_error_kind(error: &JavaScriptEvaluationError) -> &'static str {
    match error {
        JavaScriptEvaluationError::DocumentNotFound => "no document",
        JavaScriptEvaluationError::CompilationFailure => "compilation failed",
        JavaScriptEvaluationError::EvaluationFailure(_) => "evaluation failed",
        JavaScriptEvaluationError::InternalError => "internal error",
        JavaScriptEvaluationError::WebViewNotReady => "web view not ready",
        JavaScriptEvaluationError::SerializationError(_) => "result not serialisable",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_parsed_strictly() {
        assert_eq!(parse("ok;word"), Some("word".to_owned()));
        assert_eq!(parse("ok;"), None);
        assert_eq!(parse("none"), None);
        assert_eq!(parse("bad;x"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("ok"), None);
    }

    #[test]
    fn the_text_is_cut_at_250_utf16_units() {
        let long = format!("ok;{}", "x".repeat(300));
        assert_eq!(parse(&long), Some("x".repeat(250)));
        let emoji = format!("ok;{}", "😀".repeat(200));
        let cut = parse(&emoji).expect("a cut text");
        assert!(cut.chars().count() <= 250);
        assert!(!cut.contains('\u{fffd}'));
    }

    #[test]
    fn a_non_string_answer_is_none() {
        assert_eq!(selection_read(Ok(JSValue::Number(1.0))), None);
    }

    #[test]
    fn the_script_is_a_constant() {
        assert_eq!(script(), script());
        assert!(!script().contains("{request}"));
    }
}
