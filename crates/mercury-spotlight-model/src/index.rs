// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The names the system index uses: one index name and two domain identifiers per profile.
//!
//! # What Apple documents about index names
//!
//! `CSSearchableIndex`'s `-initWithName:` header comment says the name "is used as a handle for
//! the client state used with the batch API, allowing a single client to have multiple client
//! states"; it does not promise that a named index isolates items from another named index.
//! `CSSearchableItem.uniqueIdentifier` is documented as "unique to your application group", and
//! the delete methods are documented on the index without mentioning the name. So Mercury does
//! not rely on the index name to keep two profiles apart.
//!
//! # Why the profile is in the identifiers
//!
//! A [`ProfileKey`] is a fixed-width key (16 lowercase hex digits). An item's CoreSpotlight
//! `uniqueIdentifier` starts with it (see [`Item`](crate::Item)), so two profiles that index the
//! same URL never collide and a delete by identifier never reaches the other profile's item. The
//! domain identifiers carry it too, so `history.<key>` can never be a `.`-separated prefix of
//! another profile's domain.
//!
//! # Recursive deletion
//!
//! `deleteSearchableItemsWithDomainIdentifiers:` deletes every item whose domain identifier is a
//! `.`-separated prefix of what it is given. Apple's `CSSearchableIndex.h` (macOS SDK) says: "The
//! delete is recursive so if domain identifiers are of the form <account-id>.<mailbox-id>, for
//! example, calling delete with <account-id> will delete all the searchable items with that
//! account and any mailbox." `CSSearchableItem.h` documents the same of `domainIdentifier`. A
//! bare `"history"` would delete every profile's history, so [`profile_domains`] is the only
//! thing the app deletes with.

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
