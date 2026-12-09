// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The names the system index uses: one index name and two domain identifiers per profile.
//!
//! `CSSearchableIndex` items belong to the application, not to the index name (the name only
//! selects the client state), and `deleteSearchableItemsWithDomainIdentifiers:` deletes every
//! item whose domain identifier is a `.`-separated prefix of what it is given. So a bare
//! `"history"` would delete every profile's history, and the domains must carry the profile's
//! key. [`profile_domains`] is the only thing the app deletes with.

use crate::page::Domain;

/// A short, stable key for a profile directory: [`stable_id`](crate::stable_id) of its path, 16
/// hexadecimal digits.
pub fn profile_key(profile_directory: &str) -> String {
    crate::stable_id(profile_directory)
}

/// The CoreSpotlight domain identifier of `domain` in the profile `profile_key`:
/// `bookmarks.<key>` or `history.<key>`.
///
/// `profile_key` is cleaned to ASCII letters, digits and `-` (at most 64 characters, `default`
/// when nothing is left), so a path can never add a `.` and make the deletion prefix wider than
/// the profile.
pub fn domain_identifier(domain: Domain, profile_key: &str) -> String {
    format!("{}.{}", domain.identifier(), clean_key(profile_key))
}

/// Both of a profile's domain identifiers, bookmarks then history: what turning Spotlight off
/// deletes.
pub fn profile_domains(profile_key: &str) -> [String; 2] {
    [
        domain_identifier(Domain::Bookmarks, profile_key),
        domain_identifier(Domain::History, profile_key),
    ]
}

/// The name of a profile's `CSSearchableIndex`: the bundle identifier and the profile key.
pub fn index_name(bundle_identifier: &str, profile_key: &str) -> String {
    format!("{bundle_identifier}.{}", clean_key(profile_key))
}

/// `key` limited to what is safe in a domain identifier.
fn clean_key(key: &str) -> String {
    let cleaned: String = key
        .trim()
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "default".to_owned()
    } else {
        cleaned
    }
}
