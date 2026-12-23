// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use std::cmp::Reverse;

use crate::model::{
    MAX_CREDENTIAL_ID_BYTES, MAX_NAME_BYTES, MAX_RP_ID_BYTES, MAX_USER_HANDLE_BYTES,
    MIN_CREDENTIAL_ID_BYTES,
};
use crate::verifier::{UserVerifier, VerificationPurpose, require_verified_user};
use crate::{
    AddOutcome, PasskeyBackend, PasskeyError, PasskeyKey, PasskeyRecord, PasskeySummary,
    SaveOutcome,
};

/// The longest private key accepted, in bytes of COSE_Key encoding.
pub const MAX_PRIVATE_KEY_BYTES: usize = 4096;

/// The longest label of a relying party id, in bytes (the DNS limit).
const MAX_RP_ID_LABEL_BYTES: usize = 63;

/// What [`PasskeyStore::import`] did with a set of records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportOutcome {
    /// How many records were added.
    pub saved: usize,
    /// The key of every record that was not written because a stored passkey has the same
    /// relying party id and credential id. The stored passkey is unchanged.
    pub conflicts: Vec<PasskeyKey>,
}

/// Policy on top of a backend: validation, per-site listing and deletion, newest first.
///
/// This is what the settings page (list, delete) and the CXF import use; the built-in
/// authenticator reads and writes through it too, so the same rules apply everywhere.
pub struct PasskeyStore<B: PasskeyBackend> {
    backend: B,
}

impl<B: PasskeyBackend> PasskeyStore<B> {
    /// A store that keeps its passkeys in `backend`.
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    /// The backend itself. Intended for tests and tools; application code goes through the store
    /// so its rules apply.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Gives the backend back. Intended for tests and tools.
    pub fn into_backend(self) -> B {
        self.backend
    }

    /// Saves a passkey after checking it (see [`validate_record`]).
    pub fn save(&self, record: &PasskeyRecord) -> Result<SaveOutcome, PasskeyError> {
        validate_record(record)?;
        self.backend.put(record)
    }

    /// Adds each record that is not already stored. A record whose relying party id and credential
    /// id match a stored passkey is a conflict: it is not written, and the stored passkey is left
    /// as it was. Each record is checked with [`validate_record`] first.
    pub fn import(&self, records: &[PasskeyRecord]) -> Result<ImportOutcome, PasskeyError> {
        let mut outcome = ImportOutcome::default();
        for record in records {
            validate_record(record)?;
            match self.backend.add(record)? {
                AddOutcome::Added => outcome.saved += 1,
                AddOutcome::Exists => outcome.conflicts.push(record.summary.key.clone()),
            }
        }
        Ok(outcome)
    }

    /// Every stored passkey, sorted by relying party, then newest first. No private keys.
    pub fn all(&self) -> Result<Vec<PasskeySummary>, PasskeyError> {
        let mut all = self.backend.list()?;
        sort_summaries(&mut all);
        Ok(all)
    }

    /// The passkeys of one relying party (exact match, no subdomains), newest first. No private
    /// keys.
    pub fn for_rp(&self, rp_id: &str) -> Result<Vec<PasskeySummary>, PasskeyError> {
        self.matching(rp_id, &[])
    }

    /// The passkeys of `rp_id` that a request may use: if `allow` is not empty, only those whose
    /// credential id it lists; newest first. No private keys.
    pub fn find(
        &self,
        rp_id: &str,
        allow: &[Vec<u8>],
    ) -> Result<Vec<PasskeySummary>, PasskeyError> {
        self.matching(rp_id, allow)
    }

    /// One passkey with its private key, or `None`. The user must be verified by `verifier` first
    /// (a private key leaving the store is an export): if not, [`PasskeyError::NotAllowed`] is
    /// returned and nothing is read. Any key is accepted, so every passkey
    /// [`PasskeyStore::all`] lists can be read, including one `save` would refuse (written by
    /// another tool or an older version).
    pub fn record(
        &self,
        key: &PasskeyKey,
        verifier: &dyn UserVerifier,
    ) -> Result<Option<PasskeyRecord>, PasskeyError> {
        require_verified_user(verifier, VerificationPurpose::ExportPasskeys { count: 1 })?;
        self.backend.get(key)
    }

    /// One passkey with its private key, without asking the user: only for the built-in
    /// authenticator, which has already had the user's approval for this operation (it reads
    /// the key to sign, after passkey-rs asked). Not public.
    pub(crate) fn record_after_user_approval(
        &self,
        key: &PasskeyKey,
    ) -> Result<Option<PasskeyRecord>, PasskeyError> {
        self.backend.get(key)
    }

    /// Sets the signature counter of a stored passkey; `false` if there is none.
    pub fn set_counter(&self, key: &PasskeyKey, counter: u32) -> Result<bool, PasskeyError> {
        self.backend.set_counter(key, counter)
    }

    /// Removes one passkey; `false` if it was not stored. Any key is accepted. The user must be
    /// verified by `verifier` first: if not, [`PasskeyError::NotAllowed`] is returned and nothing
    /// is removed.
    pub fn remove(
        &self,
        key: &PasskeyKey,
        verifier: &dyn UserVerifier,
    ) -> Result<bool, PasskeyError> {
        require_verified_user(
            verifier,
            VerificationPurpose::DeletePasskeys { count: Some(1) },
        )?;
        self.backend.delete(key)
    }

    /// Removes every passkey of one relying party and returns how many were removed. A passkey that
    /// cannot be removed does not stop the others; the result is then
    /// [`PasskeyError::RemoveIncomplete`]. The user must be verified by `verifier` first, as for
    /// [`PasskeyStore::remove`]; nothing is asked when there is nothing to remove.
    pub fn remove_for_rp(
        &self,
        rp_id: &str,
        verifier: &dyn UserVerifier,
    ) -> Result<u64, PasskeyError> {
        // `stored_keys`, not `matching`: a passkey whose metadata is damaged is still removed.
        let keys: Vec<PasskeyKey> = self
            .backend
            .stored_keys()?
            .into_iter()
            .filter(|key| key.rp_id == rp_id)
            .collect();
        if keys.is_empty() {
            return Ok(0);
        }
        require_verified_user(
            verifier,
            VerificationPurpose::DeletePasskeys {
                count: Some(keys.len()),
            },
        )?;
        self.remove_keys(keys)
    }

    /// Removes every passkey this application stored and returns how many were removed; same rules
    /// as [`PasskeyStore::remove_for_rp`].
    pub fn remove_all(&self, verifier: &dyn UserVerifier) -> Result<u64, PasskeyError> {
        let keys = self.backend.stored_keys()?;
        require_verified_user(
            verifier,
            VerificationPurpose::DeletePasskeys {
                count: Some(keys.len()),
            },
        )?;
        self.remove_keys(keys)
    }

    fn remove_keys(&self, keys: Vec<PasskeyKey>) -> Result<u64, PasskeyError> {
        let mut removed = 0;
        let mut first_error = None;
        for key in keys {
            match self.backend.delete(&key) {
                Ok(true) => removed += 1,
                Ok(false) => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        match first_error {
            None => Ok(removed),
            Some(error) => Err(PasskeyError::RemoveIncomplete {
                removed,
                first_error: Box::new(error),
            }),
        }
    }

    fn matching(
        &self,
        rp_id: &str,
        allow: &[Vec<u8>],
    ) -> Result<Vec<PasskeySummary>, PasskeyError> {
        let mut found: Vec<PasskeySummary> = self
            .backend
            .list()?
            .into_iter()
            .filter(|summary| summary.key.rp_id == rp_id)
            .filter(|summary| allow.is_empty() || allow.contains(&summary.key.credential_id))
            .collect();
        sort_summaries(&mut found);
        Ok(found)
    }
}

fn sort_summaries(summaries: &mut [PasskeySummary]) {
    summaries.sort_by(|a, b| {
        (&a.key.rp_id, Reverse(a.created_at_ms), &a.key.credential_id).cmp(&(
            &b.key.rp_id,
            Reverse(b.created_at_ms),
            &b.key.credential_id,
        ))
    });
}

/// The rules `save` applies. Refused with [`PasskeyError::InvalidInput`]:
/// - a relying party id refused by [`validate_rp_id`]: empty, longer than [`MAX_RP_ID_BYTES`], not
///   lower-case ASCII letters, digits, `-`, `_` and `.`, a label that is empty, longer than 63
///   bytes or starts or ends with `-` (`a..b`, a leading or trailing dot), or an IP address;
/// - a credential id shorter than [`MIN_CREDENTIAL_ID_BYTES`] or longer than
///   [`MAX_CREDENTIAL_ID_BYTES`];
/// - a user handle that is empty or longer than [`MAX_USER_HANDLE_BYTES`];
/// - a user name or display name longer than [`MAX_NAME_BYTES`] or with a control, bidi or format
///   character;
/// - an empty private key, or one longer than [`MAX_PRIVATE_KEY_BYTES`].
pub fn validate_record(record: &PasskeyRecord) -> Result<(), PasskeyError> {
    let summary = &record.summary;
    validate_rp_id(&summary.key.rp_id)?;
    let id_length = summary.key.credential_id.len();
    if !(MIN_CREDENTIAL_ID_BYTES..=MAX_CREDENTIAL_ID_BYTES).contains(&id_length) {
        return Err(PasskeyError::InvalidInput(
            "the credential id has an unacceptable length",
        ));
    }
    if let Some(handle) = &summary.user_handle
        && (handle.is_empty() || handle.len() > MAX_USER_HANDLE_BYTES)
    {
        return Err(PasskeyError::InvalidInput(
            "the user handle has an unacceptable length",
        ));
    }
    for name in [&summary.username, &summary.display_name] {
        validate_name(name)?;
    }
    let key_length = record.private_key.expose().len();
    if key_length == 0 || key_length > MAX_PRIVATE_KEY_BYTES {
        return Err(PasskeyError::InvalidInput(
            "the private key has an unacceptable length",
        ));
    }
    Ok(())
}

/// The rules for a user name or display name: at most [`MAX_NAME_BYTES`] and no character that can
/// hide or reorder what is shown.
pub(crate) fn validate_name(name: &str) -> Result<(), PasskeyError> {
    if name.len() > MAX_NAME_BYTES {
        return Err(PasskeyError::InvalidInput("a user name is too long"));
    }
    if has_unsafe_display_character(name) {
        return Err(PasskeyError::InvalidInput(
            "a user name contains a character that cannot be shown",
        ));
    }
    Ok(())
}

/// The rules for a relying party's display name: at most [`MAX_NAME_BYTES`] and no character that
/// can hide or reorder what is shown. It is display text only - the identity is the origin.
pub(crate) fn validate_rp_name(name: Option<&str>) -> Result<(), PasskeyError> {
    let Some(name) = name else {
        return Ok(());
    };
    if name.len() > MAX_NAME_BYTES {
        return Err(PasskeyError::InvalidInput(
            "the relying party name is too long",
        ));
    }
    if has_unsafe_display_character(name) {
        return Err(PasskeyError::InvalidInput(
            "the relying party name contains a character that cannot be shown",
        ));
    }
    Ok(())
}

/// Whether `text` holds a character that can hide or reorder what is shown: a control, a line or
/// paragraph separator, or a format character (bidi overrides and isolates, zero-width joiners and
/// the like).
fn has_unsafe_display_character(text: &str) -> bool {
    text.chars().any(|character| {
        character.is_control() || is_format_character(character) || is_separator(character)
    })
}

/// Unicode general category Cf (format), by range, so no Unicode table is needed.
fn is_format_character(character: char) -> bool {
    matches!(
        character as u32,
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// U+2028 LINE SEPARATOR and U+2029 PARAGRAPH SEPARATOR (Zl and Zp).
fn is_separator(character: char) -> bool {
    matches!(character, '\u{2028}' | '\u{2029}')
}

/// The rule for relying party ids, also used by the engine-facing code.
///
/// A host name of lower-case ASCII letters, digits, `-`, `_` and `.`: each label 1 to 63 bytes
/// with no `-` at either edge, the whole id at most [`MAX_RP_ID_BYTES`]. An IP address is refused,
/// including the numeric forms a browser would read as one (`0x7f.0.0.1`, `0`, `0x`).
///
/// A single-label id is refused except `localhost`. Without the Public Suffix List this crate
/// cannot tell a real registry suffix (`com`, `co.uk`) from a private one, so it accepts no bare
/// top-level name: `https://bank.com` with `rp_id` `com` is refused. `co.uk` is still accepted -
/// only the engine's CRED-1 public suffix check can refuse it (see the CRED-1 checklist in
/// `docs/developer-guide/passkeys.md`).
pub fn validate_rp_id(rp_id: &str) -> Result<(), PasskeyError> {
    let well_formed = !rp_id.is_empty()
        && rp_id.len() <= MAX_RP_ID_BYTES
        && rp_id.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || byte == b'-'
                || byte == b'_'
                || byte == b'.'
        })
        && rp_id.split('.').all(is_valid_label)
        && (rp_id.contains('.') || rp_id == "localhost")
        && !ends_in_a_number(rp_id);
    if well_formed {
        Ok(())
    } else {
        Err(PasskeyError::InvalidInput(
            "the relying party id is not a lower-case host name",
        ))
    }
}

/// The rule that ties a page's origin to the relying party id it asks for.
///
/// `origin` is a serialised origin (`https://login.example.com:8443`). The host must be `rp_id`
/// itself or a subdomain of it (a match at a label boundary: `bank.example.com` may use
/// `example.com`, but `notexample.com` may not), and the scheme must be `https` - `http` is allowed
/// only for `localhost` and its subdomains, which WebAuthn treats as secure.
///
/// A public suffix is not rejected here: `https://bank.com` with `rp_id` `co.uk` passes. The engine
/// (CRED-1) must check `rp_id` against the public suffix list before calling an authenticator; see
/// the CRED-1 checklist in `docs/developer-guide/passkeys.md`. A single-label `rp_id` other than
/// `localhost` is refused by [`validate_rp_id`] as a stopgap.
///
/// Only the canonical serialised form is accepted: the authority must be a plain lower-case host
/// name (letters, digits, `-`, `_`, `.`, no empty label), optionally with a numeric port. A
/// backslash is refused rather than read as `/`: a browser parses `https://evil.com\.example.com`
/// as the host `evil.com`, so accepting the suffix `.example.com` would bind the wrong site.
pub fn validate_origin(origin: &str, rp_id: &str) -> Result<(), PasskeyError> {
    validate_rp_id(rp_id)?;
    let refused = || PasskeyError::InvalidInput("the origin does not belong to the relying party");
    let (scheme, rest) = origin.split_once("://").ok_or_else(refused)?;
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    // No user information, no empty host, no IPv6 literal (which is never a relying party id).
    if authority.is_empty() || authority.contains('@') || authority.starts_with('[') {
        return Err(refused());
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port))
            if !host.contains(':')
                && !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit()) =>
        {
            host
        }
        _ => authority.as_str(),
    };
    // The host must already be in the canonical form a browser serialises: no whitespace,
    // backslash, percent-encoding or other character that a URL parser would reinterpret, and no
    // empty label (a leading, trailing or doubled dot).
    let canonical = !host.is_empty()
        && host.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || byte == b'-'
                || byte == b'_'
                || byte == b'.'
        })
        && host.split('.').all(|label| !label.is_empty());
    if !canonical {
        return Err(refused());
    }
    let local = host == "localhost" || host.ends_with(".localhost");
    let secure =
        scheme.eq_ignore_ascii_case("https") || (scheme.eq_ignore_ascii_case("http") && local);
    if !secure {
        return Err(refused());
    }
    if host == rp_id || host.ends_with(&format!(".{rp_id}")) {
        Ok(())
    } else {
        Err(refused())
    }
}

fn is_valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_RP_ID_LABEL_BYTES
        && !label.starts_with('-')
        && !label.ends_with('-')
}

fn ends_in_a_number(rp_id: &str) -> bool {
    let last = rp_id.rsplit('.').next().unwrap_or_default();
    let decimal = !last.is_empty() && last.bytes().all(|byte| byte.is_ascii_digit());
    // `0x` alone is the number zero to a URL parser (an empty hexadecimal part), so it is refused
    // like `0`.
    let hexadecimal = last
        .strip_prefix("0x")
        .is_some_and(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
    decimal || hexadecimal
}
