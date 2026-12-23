// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The site a record applies to.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The longest host kept, in bytes (DNS allows 253).
pub const MAX_HOST_LEN: usize = 253;

/// Why a site was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SiteError {
    /// Nothing was given.
    #[error("the site is empty")]
    Empty,
    /// The host is longer than [`MAX_HOST_LEN`].
    #[error("the site is too long")]
    TooLong,
    /// The text is not a host name.
    #[error("the site is not a host name: {0}")]
    Invalid(String),
}

/// One site: a host, and whether its subdomains are included.
///
/// The host is stored normalised (lower case, no trailing dot). A site matches a host exactly,
/// or, when it includes subdomains, on a label boundary: `example.com` matches
/// `www.example.com` and never `notexample.com`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Site {
    host: String,
    include_subdomains: bool,
}

impl Site {
    /// The site `host`, its subdomains excluded.
    pub fn new(host: &str) -> Result<Self, SiteError> {
        Self::parse(host, false)
    }

    /// The site `host`, its subdomains included.
    pub fn with_subdomains(host: &str) -> Result<Self, SiteError> {
        Self::parse(host, true)
    }

    fn parse(host: &str, include_subdomains: bool) -> Result<Self, SiteError> {
        let trimmed = host.trim();
        if trimmed.is_empty() {
            return Err(SiteError::Empty);
        }
        if trimmed.len() > MAX_HOST_LEN {
            return Err(SiteError::TooLong);
        }
        let without_dot = trimmed.strip_suffix('.').unwrap_or(trimmed);
        let parsed =
            url::Host::parse(without_dot).map_err(|_| SiteError::Invalid(host.to_owned()))?;
        let normalised = match parsed {
            url::Host::Domain(domain) => {
                check_domain(&domain).map_err(|_| SiteError::Invalid(host.to_owned()))?;
                domain
            }
            other => other.to_string(),
        };
        Ok(Self {
            host: normalised,
            include_subdomains,
        })
    }

    /// The normalised host.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Whether subdomains of the host are included.
    pub fn include_subdomains(&self) -> bool {
        self.include_subdomains
    }

    /// Whether this site covers `host` (any case, a trailing dot allowed).
    pub fn matches(&self, host: &str) -> bool {
        let host = normalise(host);
        if host == self.host {
            return true;
        }
        if !self.include_subdomains || self.is_address() {
            return false;
        }
        host.strip_suffix(&self.host)
            .is_some_and(|prefix| prefix.ends_with('.') && prefix.len() > 1)
    }

    /// How many labels the host has: the narrower site wins in an assembly order.
    pub(crate) fn specificity(&self) -> usize {
        self.host.matches('.').count() + 1
    }

    fn is_address(&self) -> bool {
        self.host.starts_with('[') || self.host.parse::<std::net::Ipv4Addr>().is_ok()
    }

    /// Checks that a deserialised site is the normal form of itself.
    pub(crate) fn validate(&self) -> Result<(), SiteError> {
        if Self::parse(&self.host, self.include_subdomains)? == *self {
            Ok(())
        } else {
            Err(SiteError::Invalid(self.host.clone()))
        }
    }
}

fn normalise(host: &str) -> String {
    host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase()
}

/// Domain labels as DNS allows them: 1-63 bytes, letters, digits, `-` or `_`, and no label
/// starting or ending with `-`.
fn check_domain(domain: &str) -> Result<(), ()> {
    if domain.is_empty() || domain.len() > MAX_HOST_LEN {
        return Err(());
    }
    for label in domain.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
            })
        {
            return Err(());
        }
    }
    Ok(())
}

impl fmt::Display for Site {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.include_subdomains {
            write!(formatter, "*.{}", self.host)
        } else {
            write!(formatter, "{}", self.host)
        }
    }
}
