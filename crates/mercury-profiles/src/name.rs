// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Profile names and ids.
//!
//! A name is what the user sees and types; an id is what the code and the file system use. A
//! name may be changed (and may collide with nothing, case-insensitively); an id never changes.

use serde::{Deserialize, Serialize};

/// The longest profile name, in characters after trimming.
pub const MAX_NAME_CHARS: usize = 64;

/// The id of the default profile, the one at `<app dir>/Default`.
pub const DEFAULT_PROFILE_ID: &str = "default";

/// The number of hex characters of a generated id (128 random bits).
pub const ID_HEX_CHARS: usize = 32;

/// A profile's display name: trimmed, 1 to [`MAX_NAME_CHARS`] characters, no control characters
/// and no path separators. Names are data, never paths.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProfileName(String);

/// Why a string is not a profile name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    /// Nothing but whitespace.
    #[error("a profile needs a name")]
    Empty,
    /// More than [`MAX_NAME_CHARS`] characters.
    #[error("a profile name is at most {MAX_NAME_CHARS} characters")]
    TooLong,
    /// A newline, tab or other control character.
    #[error("a profile name cannot contain control characters")]
    ControlCharacter,
    /// A `/` or `\`.
    #[error("a profile name cannot contain a path separator")]
    PathSeparator,
}

impl ProfileName {
    /// Validates and trims `raw`.
    pub fn new(raw: &str) -> Result<Self, NameError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(NameError::Empty);
        }
        if trimmed.chars().count() > MAX_NAME_CHARS {
            return Err(NameError::TooLong);
        }
        if trimmed.chars().any(char::is_control) {
            return Err(NameError::ControlCharacter);
        }
        if trimmed.contains(['/', '\\']) {
            return Err(NameError::PathSeparator);
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// The name as stored.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether two names are the same for the registry's uniqueness rule: equal ignoring case.
    pub fn collides_with(&self, other: &Self) -> bool {
        self.0.to_lowercase() == other.0.to_lowercase()
    }
}

impl std::fmt::Display for ProfileName {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Default for ProfileName {
    /// The default profile's name.
    fn default() -> Self {
        Self("Default".to_owned())
    }
}

impl TryFrom<String> for ProfileName {
    type Error = NameError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl From<ProfileName> for String {
    fn from(name: ProfileName) -> Self {
        name.0
    }
}

/// A profile's stable identity: either [`DEFAULT_PROFILE_ID`] or [`ID_HEX_CHARS`] lower-case hex
/// characters (128 random bits).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProfileId(String);

/// Why a string is not a profile id.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    /// An empty string.
    #[error("an id cannot be empty")]
    Empty,
    /// Something other than the default id or 32 hex characters.
    #[error("an id is `{DEFAULT_PROFILE_ID}` or {ID_HEX_CHARS} lower-case hex characters")]
    Malformed,
    /// The system's random source failed.
    #[error("no random source is available for a new profile id")]
    RandomUnavailable,
}

impl ProfileId {
    /// The id of the default profile.
    pub fn default_profile() -> Self {
        Self(DEFAULT_PROFILE_ID.to_owned())
    }

    /// Whether this is the default profile's id.
    pub fn is_default(&self) -> bool {
        self.0 == DEFAULT_PROFILE_ID
    }

    /// A new random id, 128 bits as lower-case hex.
    pub fn generate() -> Result<Self, IdError> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| IdError::RandomUnavailable)?;
        let mut hex = String::with_capacity(ID_HEX_CHARS);
        for byte in bytes {
            use std::fmt::Write;

            // Writing into a String cannot fail.
            let _ = write!(hex, "{byte:02x}");
        }
        Ok(Self(hex))
    }

    /// The id as stored.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Parses an id: the default id, or exactly 32 lower-case hex characters.
    pub fn parse(text: &str) -> Result<Self, IdError> {
        if text.is_empty() {
            return Err(IdError::Empty);
        }
        if text == DEFAULT_PROFILE_ID {
            return Ok(Self::default_profile());
        }
        if text.len() == ID_HEX_CHARS
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Ok(Self(text.to_owned()));
        }
        Err(IdError::Malformed)
    }
}

impl std::fmt::Display for ProfileId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for ProfileId {
    type Error = IdError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<ProfileId> for String {
    fn from(id: ProfileId) -> Self {
        id.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_trimmed() {
        assert_eq!(
            ProfileName::new("  Work  ").expect("a name").as_str(),
            "Work"
        );
    }

    #[test]
    fn a_blank_name_is_refused() {
        assert_eq!(ProfileName::new("   "), Err(NameError::Empty));
    }

    #[test]
    fn a_name_longer_than_the_limit_is_refused() {
        let long = "a".repeat(MAX_NAME_CHARS + 1);
        assert_eq!(ProfileName::new(&long), Err(NameError::TooLong));
        assert!(ProfileName::new(&"a".repeat(MAX_NAME_CHARS)).is_ok());
    }

    #[test]
    fn control_characters_and_separators_are_refused() {
        assert_eq!(
            ProfileName::new("two\nlines"),
            Err(NameError::ControlCharacter)
        );
        assert_eq!(ProfileName::new("a/b"), Err(NameError::PathSeparator));
        assert_eq!(ProfileName::new("a\\b"), Err(NameError::PathSeparator));
    }

    #[test]
    fn names_collide_ignoring_case() {
        let work = ProfileName::new("Work").expect("a name");
        let other = ProfileName::new("wORK").expect("a name");
        let third = ProfileName::new("Home").expect("a name");
        assert!(work.collides_with(&other));
        assert!(!work.collides_with(&third));
    }

    #[test]
    fn the_default_id_round_trips() {
        let id = ProfileId::parse("default").expect("the default id");
        assert!(id.is_default());
        assert_eq!(String::from(id), "default");
    }

    #[test]
    fn a_generated_id_is_32_lowercase_hex_characters() {
        let id = ProfileId::generate().expect("a random id");
        assert_eq!(id.as_str().len(), ID_HEX_CHARS);
        assert!(
            id.as_str()
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        assert!(!id.is_default());
    }

    #[test]
    fn malformed_ids_are_refused() {
        for text in [
            "",
            "DEFAULT",
            "0123456789abcdef0123456789ABCDE",   // 31
            "0123456789ABCDEF0123456789abcdef",  // upper case
            "0123456789abcdef0123456789abcdeg",  // not hex
            "0123456789abcdef0123456789abcdef0", // 33
        ] {
            assert!(
                ProfileId::parse(text).is_err(),
                "{text:?} should be refused"
            );
        }
    }
}
