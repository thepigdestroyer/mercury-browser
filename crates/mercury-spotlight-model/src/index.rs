// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The names the system index uses: one index name and two domain identifiers per profile.
//!
//! A [`ProfileKey`] is a fixed-width key (16 lowercase hex digits), so `history.<key>` can never
//! be a `.`-separated prefix of another profile's domain, and [`profile_domains`] is the only
//! thing the app deletes with.
//!
//! `deleteSearchableItemsWithDomainIdentifiers:` deletes every item whose domain identifier is a
//! `.`-separated prefix of what it is given. So a bare `"history"` would delete every profile's
//! history, and the domains must carry the profile's key.

use std::fmt;

use crate::page::Domain;

/// A profile's key: 16 lowercase hexadecimal digits, the [`stable_id`](crate::stable_id) of its
/// directory.
///
/// Only [`ProfileKey::of`] makes one, so a domain identifier always has a fixed-width key and two
/// profiles can never be a `.`-prefix of each other. It is a namespace, not a secret.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProfileKey(String);

impl ProfileKey {
    /// The key for the profile stored in `profile_directory`.
    pub fn of(profile_directory: &str) -> Self {
        Self(crate::stable_id(profile_directory))
    }

    /// The key as 16 lowercase hexadecimal digits.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProfileKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A short, stable key for a profile directory: [`stable_id`](crate::stable_id) of its path, 16
/// hexadecimal digits.
pub fn profile_key(profile_directory: &str) -> ProfileKey {
    ProfileKey::of(profile_directory)
}

/// The CoreSpotlight domain identifier of `domain` in `profile`: `bookmarks.<key>` or
/// `history.<key>`.
pub fn domain_identifier(domain: Domain, profile: &ProfileKey) -> String {
    format!("{}.{}", domain.identifier(), profile.as_str())
}

/// Both of a profile's domain identifiers, bookmarks then history: what turning Spotlight off
/// deletes.
pub fn profile_domains(profile: &ProfileKey) -> [String; 2] {
    [
        domain_identifier(Domain::Bookmarks, profile),
        domain_identifier(Domain::History, profile),
    ]
}

/// The name of a profile's `CSSearchableIndex`: the bundle identifier and the profile key.
pub fn index_name(bundle_identifier: &str, profile: &ProfileKey) -> String {
    format!("{bundle_identifier}.{}", profile.as_str())
}
