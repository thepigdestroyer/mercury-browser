// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The records: Boosts, user styles and user scripts, with their limits and validation.

use serde::{Deserialize, Serialize};

use crate::site::Site;

/// The largest CSS kept in one Boost record or one user style, in bytes.
pub const MAX_CSS_BYTES: usize = 1024 * 1024;
/// The largest user script kept, in bytes.
pub const MAX_SCRIPT_BYTES: usize = 1024 * 1024;
/// The most zapped selectors one Boosts record holds.
pub const MAX_SELECTORS: usize = 1000;
/// The longest selector kept, in bytes.
pub const MAX_SELECTOR_LEN: usize = 1024;
/// The most records of one kind kept.
pub const MAX_RECORDS: usize = 500;
/// The longest font family kept, in bytes.
pub const MAX_FONT_FAMILY_LEN: usize = 256;
/// The smallest site font size, in percent.
pub const MIN_FONT_SIZE_PERCENT: u8 = 50;
/// The largest site font size, in percent.
pub const MAX_FONT_SIZE_PERCENT: u8 = 200;
/// The most CSS one page is given, in bytes: beyond this the rest is left out (documented on
/// [`crate::Boosts::css_for`]).
pub const MAX_ASSEMBLED_CSS_BYTES: usize = 4 * 1024 * 1024;
/// The largest stored Boosts document read, in bytes.
pub const MAX_DOCUMENT_BYTES: usize = 32 * 1024 * 1024;

/// Why a record, selector, font or script was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    /// An empty selector.
    #[error("the selector is empty")]
    EmptySelector,
    /// A selector over [`MAX_SELECTOR_LEN`].
    #[error("the selector is too long")]
    SelectorTooLong,
    /// A selector that cannot be put in a stylesheet safely.
    #[error("the selector is not usable in a stylesheet: {0}")]
    InvalidSelector(String),
    /// More than [`MAX_SELECTORS`] zapped selectors.
    #[error("a record holds too many zapped selectors")]
    TooManySelectors,
    /// CSS over [`MAX_CSS_BYTES`].
    #[error("the CSS is too large")]
    CssTooLarge,
    /// CSS with a NUL in it.
    #[error("the CSS holds a NUL character")]
    CssHasNul,
    /// A script over [`MAX_SCRIPT_BYTES`].
    #[error("the script is too large")]
    ScriptTooLarge,
    /// A script with a NUL in it.
    #[error("the script holds a NUL character")]
    ScriptHasNul,
    /// An empty or unusable font family.
    #[error("the font family is empty or not usable in a stylesheet")]
    InvalidFontFamily,
    /// A font size outside [`MIN_FONT_SIZE_PERCENT`]..=[`MAX_FONT_SIZE_PERCENT`].
    #[error("the font size {0}% is outside the allowed range")]
    FontSizeOutOfRange(u8),
    /// An empty or overlong script name.
    #[error("the script name is empty or too long")]
    InvalidScriptName,
    /// More than [`MAX_RECORDS`] records of one kind.
    #[error("there are too many records")]
    TooManyRecords,
}

/// Checks a selector before it can reach a generated stylesheet.
///
/// Refused: empty or blank text, control characters, `{`, `}` or `@` (which would end the
/// selector's rule or start another), a comment (`/*`, `*/`, which would swallow the rules after
/// it) and a trailing backslash (which would escape the newline joining the rules). Anything
/// longer than [`MAX_SELECTOR_LEN`] is refused too.
pub fn check_selector(selector: &str) -> Result<(), RecordError> {
    if selector.trim().is_empty() {
        return Err(RecordError::EmptySelector);
    }
    if selector.len() > MAX_SELECTOR_LEN {
        return Err(RecordError::SelectorTooLong);
    }
    if selector
        .chars()
        .any(|character| character.is_control() || matches!(character, '{' | '}' | '@'))
        || selector.contains("/*")
        || selector.contains("*/")
        || selector.ends_with('\\')
    {
        return Err(RecordError::InvalidSelector(selector.to_owned()));
    }
    Ok(())
}

pub(crate) fn check_css(css: &str) -> Result<(), RecordError> {
    if css.len() > MAX_CSS_BYTES {
        return Err(RecordError::CssTooLarge);
    }
    if css.contains('\u{0}') {
        return Err(RecordError::CssHasNul);
    }
    Ok(())
}

pub(crate) fn check_script(source: &str) -> Result<(), RecordError> {
    if source.len() > MAX_SCRIPT_BYTES {
        return Err(RecordError::ScriptTooLarge);
    }
    if source.contains('\u{0}') {
        return Err(RecordError::ScriptHasNul);
    }
    Ok(())
}

fn check_name(name: &str) -> Result<(), RecordError> {
    if name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err(RecordError::InvalidScriptName);
    }
    Ok(())
}

/// A site font: a family, a size in percent, or both.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontSetting {
    /// The font family, put in quotes in the stylesheet.
    pub family: Option<String>,
    /// The root font size, in percent of the browser's default.
    pub size_percent: Option<u8>,
}

impl FontSetting {
    /// A checked font setting.
    pub fn new(family: Option<String>, size_percent: Option<u8>) -> Result<Self, RecordError> {
        let setting = Self {
            family,
            size_percent,
        };
        setting.validate()?;
        Ok(setting)
    }

    /// Checks every field.
    pub fn validate(&self) -> Result<(), RecordError> {
        if let Some(family) = &self.family {
            let trimmed = family.trim();
            if trimmed.is_empty()
                || family.len() > MAX_FONT_FAMILY_LEN
                || family.chars().any(|character| {
                    character.is_control()
                        || matches!(character, '{' | '}' | ';' | '@' | '"' | '\\')
                })
            {
                return Err(RecordError::InvalidFontFamily);
            }
        }
        if let Some(size) = self.size_percent
            && !(MIN_FONT_SIZE_PERCENT..=MAX_FONT_SIZE_PERCENT).contains(&size)
        {
            return Err(RecordError::FontSizeOutOfRange(size));
        }
        Ok(())
    }

    /// The stylesheet rules this font becomes.
    pub fn css(&self) -> String {
        let mut css = String::new();
        if let Some(family) = &self.family {
            css.push_str(&format!(
                "body {{ font-family: \"{}\" !important; }}\n",
                family.trim()
            ));
        }
        if let Some(size) = self.size_percent {
            css.push_str(&format!("html {{ font-size: {size}% !important; }}\n"));
        }
        css
    }
}

/// One Boost record: everything the user changed on one site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoostRecord {
    /// The site the record applies to.
    pub site: Site,
    /// The user's CSS for the site.
    pub css: String,
    /// Selectors zapped with the element picker.
    pub zapped: Vec<String>,
    /// The site font, if the user set one.
    pub font: Option<FontSetting>,
}

impl BoostRecord {
    /// An empty record for `site`.
    pub fn new(site: Site) -> Self {
        Self {
            site,
            css: String::new(),
            zapped: Vec::new(),
            font: None,
        }
    }

    /// Checks every field but the site, which [`crate::Boosts`] checks.
    pub fn validate(&self) -> Result<(), RecordError> {
        check_css(&self.css)?;
        if self.zapped.len() > MAX_SELECTORS {
            return Err(RecordError::TooManySelectors);
        }
        for selector in &self.zapped {
            check_selector(selector)?;
        }
        if let Some(font) = &self.font {
            font.validate()?;
        }
        Ok(())
    }
}

/// Where a user style or script applies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scope {
    /// Every site.
    Everywhere,
    /// One site.
    Site(Site),
}

impl Scope {
    /// Whether the scope covers `host`.
    pub fn matches(&self, host: &str) -> bool {
        match self {
            Self::Everywhere => true,
            Self::Site(site) => site.matches(host),
        }
    }

    /// 0 for everywhere; the site's label count otherwise.
    pub(crate) fn specificity(&self) -> usize {
        match self {
            Self::Everywhere => 0,
            Self::Site(site) => site.specificity(),
        }
    }
}

/// A user style sheet (MD44).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserStyle {
    /// Where it applies.
    pub scope: Scope,
    /// The CSS.
    pub css: String,
}

impl UserStyle {
    /// A style for every site.
    pub fn everywhere(css: &str) -> Self {
        Self {
            scope: Scope::Everywhere,
            css: css.to_owned(),
        }
    }

    /// A style for one site.
    pub fn for_site(site: Site, css: &str) -> Self {
        Self {
            scope: Scope::Site(site),
            css: css.to_owned(),
        }
    }

    /// Checks the CSS.
    pub fn validate(&self) -> Result<(), RecordError> {
        check_css(&self.css)
    }
}

/// When a user script runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunAt {
    /// Before the page's own scripts.
    DocumentStart,
    /// After the document is parsed.
    DocumentEnd,
    /// When the browser is idle.
    Idle,
}

/// A user script (MD44).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserScript {
    /// Where it applies.
    pub scope: Scope,
    /// A name for the interface.
    pub name: String,
    /// The JavaScript source.
    pub source: String,
    /// When it runs.
    pub run_at: RunAt,
}

impl UserScript {
    /// Checks the name and the source.
    pub fn validate(&self) -> Result<(), RecordError> {
        check_name(&self.name)?;
        check_script(&self.source)
    }
}
