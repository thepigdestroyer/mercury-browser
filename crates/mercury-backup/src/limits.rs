// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The fixed sizes and bounds of the format.

/// The first bytes of every backup, encrypted or not.
pub(crate) const MAGIC: &[u8; 8] = b"MERCBACK";
/// The format this crate writes and the only one it reads.
pub(crate) const FORMAT_VERSION: u16 = 1;
/// `flags` bit 0: the payload is encrypted.
pub(crate) const FLAG_ENCRYPTED: u8 = 1;
/// The only key-derivation function this version knows: Argon2id.
pub(crate) const KDF_ARGON2ID: u8 = 1;
/// The bytes before the payload of an unencrypted backup.
pub(crate) const PLAIN_HEADER_BYTES: usize = 12;
/// The bytes before the payload of an encrypted backup.
pub(crate) const ENCRYPTED_HEADER_BYTES: usize = 48;

/// The Argon2 salt.
pub(crate) const SALT_BYTES: usize = 16;
/// The random part of every chunk nonce; the rest is the chunk index.
pub(crate) const NONCE_PREFIX_BYTES: usize = 8;
/// The derived AES-256 key.
pub(crate) const KEY_BYTES: usize = 32;
/// The AES-GCM authentication tag.
pub(crate) const TAG_BYTES: usize = 16;
/// The SHA-256 digest kept for every archive entry.
pub(crate) const DIGEST_BYTES: usize = 32;

/// The plaintext of one encrypted chunk. One MiB keeps a large history database
/// streaming instead of loading it whole.
pub(crate) const CHUNK_BYTES: usize = 1024 * 1024;
/// The most entries one backup may hold: the settings and session files, the
/// database and the logins.
pub(crate) const MAX_ENTRIES: usize = 16;
/// The longest entry name, in bytes of UTF-8.
pub(crate) const MAX_NAME_BYTES: usize = 255;
/// The largest entry this version restores (8 GiB; a history database is far smaller).
pub(crate) const MAX_ENTRY_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// The largest login CSV entry this version accepts.
pub(crate) const MAX_PASSWORDS_BYTES: u64 = 64 * 1024 * 1024;

/// The most memory Argon2 is allowed to use when read from a file: a backup is
/// untrusted input, and its parameters must not exhaust memory.
pub(crate) const MAX_KDF_M_COST: u32 = 1024 * 1024;
/// The most passes Argon2 is allowed when read from a file.
pub(crate) const MAX_KDF_T_COST: u32 = 64;
/// The most lanes Argon2 is allowed when read from a file.
pub(crate) const MAX_KDF_P_COST: u32 = 16;
