// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The page console lines Mercury forwards to the browser. A page can log any string it
//! likes, so each message is shortened here, before it crosses the engine-to-UI channel:
//! the console window bounds what it keeps by bytes as well (M1).

/// The most bytes of one console message that is forwarded to the browser.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024;

/// What marks a message that was cut.
const TRUNCATED: &str = "… (truncated)";

/// Shortens `message` to at most [`MAX_MESSAGE_BYTES`] bytes, on a character boundary, and
/// marks that it was cut. A message that fits is returned unchanged.
pub fn truncate_message(message: String) -> String {
    if message.len() <= MAX_MESSAGE_BYTES {
        return message;
    }
    let mut end = MAX_MESSAGE_BYTES - TRUNCATED.len();
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    let mut shortened = message;
    shortened.truncate(end);
    shortened.push_str(TRUNCATED);
    shortened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_message_is_kept_whole() {
        assert_eq!(truncate_message("hello".to_owned()), "hello");
    }

    #[test]
    fn a_huge_message_is_cut_to_the_bound_and_marked() {
        let huge = "x".repeat(MAX_MESSAGE_BYTES * 2);
        let kept = truncate_message(huge);

        assert_eq!(kept.len(), MAX_MESSAGE_BYTES);
        assert!(kept.ends_with(TRUNCATED));
    }

    #[test]
    fn the_cut_never_splits_a_character() {
        // Fill up to one byte before the limit, then a four-byte character that would straddle it.
        let mut message = "x".repeat(MAX_MESSAGE_BYTES - TRUNCATED.len() - 1);
        message.push('😀');
        message.push_str(&"y".repeat(100));

        let kept = truncate_message(message);

        assert!(kept.len() <= MAX_MESSAGE_BYTES);
        assert!(kept.ends_with(TRUNCATED));
        // The character that straddled the limit was dropped whole, not split.
        let prefix = kept.strip_suffix(TRUNCATED).expect("the marker");
        assert!(prefix.chars().all(|character| character == 'x'));
    }
}
