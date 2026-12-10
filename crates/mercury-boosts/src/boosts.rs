// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Boosts collection: records, matching, assembly and the JSON form.

use std::cmp::Reverse;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::record::{
    BoostRecord, FontSetting, MAX_ASSEMBLED_CSS_BYTES, MAX_CSS_BYTES, MAX_DOCUMENT_BYTES,
    MAX_RECORDS, MAX_SELECTORS, RecordError, RunAt, Scope, UserScript, UserStyle, check_css,
    check_selector,
};
use crate::site::{Site, SiteError};

/// The version of the stored document this browser writes and reads.
pub const FORMAT_VERSION: u32 = 1;

/// Why a Boosts change or a stored document was refused.
#[derive(Debug, thiserror::Error)]
pub enum BoostsError {
    /// The document is over [`MAX_DOCUMENT_BYTES`].
    #[error("the boosts document is too large")]
    TooLarge,
    /// The document is not JSON, or not this shape.
    #[error("the boosts document could not be read: {0}")]
    Json(#[from] serde_json::Error),
    /// A document written by another version.
    #[error("the boosts document is a version this browser does not read: {0}")]
    UnsupportedVersion(u32),
    /// Two records for the same site.
    #[error("the site {0} has more than one record")]
    DuplicateSite(Site),
    /// A bad site.
    #[error(transparent)]
    Site(#[from] SiteError),
    /// A bad record, selector, font or script.
    #[error(transparent)]
    Record(#[from] RecordError),
}

/// Everything the user changed with Boosts, plus the user style sheets and user scripts.
///
/// The stored document is versioned JSON (`{"version":1,...}`); use [`Boosts::from_json`] and
/// [`Boosts::to_json`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boosts {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    records: Vec<BoostRecord>,
    #[serde(default)]
    user_styles: Vec<UserStyle>,
    #[serde(default)]
    user_scripts: Vec<UserScript>,
}

impl Default for Boosts {
    fn default() -> Self {
        Self {
            version: FORMAT_VERSION,
            records: Vec::new(),
            user_styles: Vec::new(),
            user_scripts: Vec::new(),
        }
    }
}

impl Boosts {
    /// No records.
    pub fn new() -> Self {
        Self::default()
    }

    /// The per-site records, in the order they were added.
    pub fn records(&self) -> impl Iterator<Item = &BoostRecord> {
        self.records.iter()
    }

    /// The user style sheets, in the order they were added.
    pub fn user_styles(&self) -> impl Iterator<Item = &UserStyle> {
        self.user_styles.iter()
    }

    /// The user scripts, in the order they were added.
    pub fn user_scripts(&self) -> impl Iterator<Item = &UserScript> {
        self.user_scripts.iter()
    }

    /// The record for `site`, if the user changed anything there.
    pub fn record(&self, site: &Site) -> Option<&BoostRecord> {
        self.records.iter().find(|record| record.site == *site)
    }

    fn record_mut(&mut self, site: &Site) -> Result<&mut BoostRecord, BoostsError> {
        if let Some(index) = self.records.iter().position(|record| record.site == *site) {
            return Ok(&mut self.records[index]);
        }
        if self.records.len() >= MAX_RECORDS {
            return Err(RecordError::TooManyRecords.into());
        }
        let index = self.records.len();
        self.records.push(BoostRecord::new(site.clone()));
        Ok(&mut self.records[index])
    }

    /// Sets the user's CSS for `site` (creating the record).
    ///
    /// The CSS kept across all records and user styles stays within [`MAX_CSS_BYTES`].
    pub fn set_css(&mut self, site: &Site, css: &str) -> Result<(), BoostsError> {
        check_css(css)?;
        let previous = self
            .records
            .iter()
            .find(|record| record.site == *site)
            .map_or(0, |record| record.css.len());
        if self
            .total_css_bytes()
            .saturating_sub(previous)
            .saturating_add(css.len())
            > MAX_CSS_BYTES
        {
            return Err(RecordError::CssTooLarge.into());
        }
        self.record_mut(site)?.css = css.to_owned();
        Ok(())
    }

    /// Adds a zapped selector for `site`; `false` when it was already there.
    pub fn add_zap(&mut self, site: &Site, selector: &str) -> Result<bool, BoostsError> {
        check_selector(selector)?;
        let record = self.record_mut(site)?;
        if record.zapped.iter().any(|zapped| zapped == selector) {
            return Ok(false);
        }
        if record.zapped.len() >= MAX_SELECTORS {
            return Err(RecordError::TooManySelectors.into());
        }
        record.zapped.push(selector.to_owned());
        Ok(true)
    }

    /// Removes a zapped selector; `false` when it was not there.
    pub fn remove_zap(&mut self, site: &Site, selector: &str) -> bool {
        let Some(record) = self.records.iter_mut().find(|record| record.site == *site) else {
            return false;
        };
        let before = record.zapped.len();
        record.zapped.retain(|zapped| zapped != selector);
        record.zapped.len() != before
    }

    /// Sets (or clears, with `None`) the font for `site`.
    pub fn set_font(&mut self, site: &Site, font: Option<FontSetting>) -> Result<(), BoostsError> {
        if let Some(font) = &font {
            font.validate()?;
        }
        self.record_mut(site)?.font = font;
        Ok(())
    }

    /// Removes the record for `site` entirely; `false` when there was none.
    pub fn remove_record(&mut self, site: &Site) -> bool {
        let before = self.records.len();
        self.records.retain(|record| record.site != *site);
        self.records.len() != before
    }

    /// Adds a user style sheet.
    ///
    /// The CSS kept across all records and user styles stays within [`MAX_CSS_BYTES`].
    pub fn add_user_style(&mut self, style: UserStyle) -> Result<(), BoostsError> {
        style.validate()?;
        if let Scope::Site(site) = &style.scope {
            site.validate()?;
        }
        if self.total_css_bytes().saturating_add(style.css.len()) > MAX_CSS_BYTES {
            return Err(RecordError::CssTooLarge.into());
        }
        if self.user_styles.len() >= MAX_RECORDS {
            return Err(RecordError::TooManyRecords.into());
        }
        self.user_styles.push(style);
        Ok(())
    }

    /// Removes the user style sheet at `index`; `false` when there is none.
    pub fn remove_user_style(&mut self, index: usize) -> bool {
        if index < self.user_styles.len() {
            self.user_styles.remove(index);
            true
        } else {
            false
        }
    }

    /// Adds a user script.
    pub fn add_user_script(&mut self, script: UserScript) -> Result<(), BoostsError> {
        script.validate()?;
        if let Scope::Site(site) = &script.scope {
            site.validate()?;
        }
        if self.user_scripts.len() >= MAX_RECORDS {
            return Err(RecordError::TooManyRecords.into());
        }
        self.user_scripts.push(script);
        Ok(())
    }

    /// Removes the user script at `index`; `false` when there is none.
    pub fn remove_user_script(&mut self, index: usize) -> bool {
        if index < self.user_scripts.len() {
            self.user_scripts.remove(index);
            true
        } else {
            false
        }
    }

    /// The CSS a page on `host` gets, from the broadest rule to the narrowest: everywhere user
    /// styles, then site user styles, then Boost records, then fonts. Rules keep their insertion
    /// order within one specificity, so a later rule wins the cascade.
    ///
    /// At most [`MAX_ASSEMBLED_CSS_BYTES`] is returned; rules past it are left out whole.
    pub fn css_for(&self, host: &str) -> String {
        let mut css = String::new();

        let mut styles: Vec<&UserStyle> = self
            .user_styles
            .iter()
            .filter(|style| style.scope.matches(host))
            .collect();
        styles.sort_by_key(|style| style.scope.specificity());
        for style in styles {
            push_css(&mut css, &style.css);
        }

        let mut records: Vec<&BoostRecord> = self
            .records
            .iter()
            .filter(|record| record.site.matches(host))
            .collect();
        records.sort_by_key(|record| record.site.specificity());
        for record in &records {
            push_css(&mut css, &record.css);
        }

        for record in records {
            if let Some(font) = &record.font {
                push_css(&mut css, &font.css());
            }
        }

        css
    }

    /// The zapped selectors for `host`, from the narrowest record to the broadest, each once.
    pub fn zapped_for(&self, host: &str) -> Vec<String> {
        let mut records: Vec<&BoostRecord> = self
            .records
            .iter()
            .filter(|record| record.site.matches(host))
            .collect();
        records.sort_by_key(|record| Reverse(record.site.specificity()));

        let mut seen = HashSet::new();
        let mut selectors = Vec::new();
        for record in records {
            for selector in &record.zapped {
                if seen.insert(selector) {
                    selectors.push(selector.clone());
                }
            }
        }
        selectors
    }

    /// The user scripts for `host` that run at `when`, in the order they were added.
    pub fn scripts_for<'a>(
        &'a self,
        host: &'a str,
        when: RunAt,
    ) -> impl Iterator<Item = &'a UserScript> {
        self.user_scripts
            .iter()
            .filter(move |script| script.run_at == when && script.scope.matches(host))
    }

    /// Reads a stored document and checks all of it.
    pub fn from_json(text: &str) -> Result<Self, BoostsError> {
        if text.len() > MAX_DOCUMENT_BYTES {
            return Err(BoostsError::TooLarge);
        }
        let boosts: Self = serde_json::from_str(text)?;
        boosts.validate()?;
        Ok(boosts)
    }

    /// The stored form of this collection.
    ///
    /// Refused with [`BoostsError::TooLarge`] when it would not fit [`MAX_DOCUMENT_BYTES`], the
    /// same limit [`Boosts::from_json`] reads with: a saved document is always one that loads.
    pub fn to_json(&self) -> Result<String, BoostsError> {
        let text = serde_json::to_string(self)?;
        if text.len() > MAX_DOCUMENT_BYTES {
            return Err(BoostsError::TooLarge);
        }
        Ok(text)
    }

    /// The CSS kept in the records and the user styles, in bytes.
    fn total_css_bytes(&self) -> usize {
        let records: usize = self.records.iter().map(|record| record.css.len()).sum();
        let styles: usize = self.user_styles.iter().map(|style| style.css.len()).sum();
        records.saturating_add(styles)
    }

    fn validate(&self) -> Result<(), BoostsError> {
        if self.version != FORMAT_VERSION {
            return Err(BoostsError::UnsupportedVersion(self.version));
        }
        for count in [
            self.records.len(),
            self.user_styles.len(),
            self.user_scripts.len(),
        ] {
            if count > MAX_RECORDS {
                return Err(RecordError::TooManyRecords.into());
            }
        }
        if self.total_css_bytes() > MAX_CSS_BYTES {
            return Err(RecordError::CssTooLarge.into());
        }

        let mut seen = HashSet::new();
        for record in &self.records {
            record.site.validate()?;
            record.validate()?;
            if !seen.insert(record.site.clone()) {
                return Err(BoostsError::DuplicateSite(record.site.clone()));
            }
        }
        for style in &self.user_styles {
            style.validate()?;
            if let Scope::Site(site) = &style.scope {
                site.validate()?;
            }
        }
        for script in &self.user_scripts {
            script.validate()?;
            if let Scope::Site(site) = &script.scope {
                site.validate()?;
            }
        }
        Ok(())
    }
}

fn push_css(out: &mut String, css: &str) {
    if css.is_empty() {
        return;
    }
    let needed = css.len() + usize::from(!css.ends_with('\n'));
    if out.len() + needed > MAX_ASSEMBLED_CSS_BYTES {
        return;
    }
    out.push_str(css);
    if !css.ends_with('\n') {
        out.push('\n');
    }
}
