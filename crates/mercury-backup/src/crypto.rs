// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The encrypted envelope: Argon2id from the backup password, then AES-256-GCM in chunks.
//!
//! The password never touches the file. A random salt and nonce prefix are written in the
//! header; the key is derived with Argon2id (64 MiB, 3 passes, 1 lane by default). The
//! payload is split into 1 MiB chunks, each sealed with AES-256-GCM under
//! `nonce_prefix || chunk index`, with the header, the index and the final-chunk flag as
//! associated data. So a chunk cannot be moved, dropped or replayed, a truncated file is
//! detected, and a wrong password fails on the first chunk instead of returning garbage.
//!
//! Both primitives are RustCrypto crates already in the graph through Servo's WebCrypto:
//! `argon2` (MIT OR Apache-2.0) and `aes-gcm` (Apache-2.0 OR MIT), both allowed by
//! `deny.toml`.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead as _, Key, KeyInit as _, Nonce as AeadNonce, Payload};
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::{Zeroize as _, Zeroizing};

use crate::error::BackupError;
use crate::limits::{
    CHUNK_BYTES, ENCRYPTED_HEADER_BYTES, FLAG_ENCRYPTED, FORMAT_VERSION, KDF_ARGON2ID, KEY_BYTES,
    MAGIC, MAX_KDF_M_COST, MAX_KDF_P_COST, MAX_KDF_T_COST, NONCE_PREFIX_BYTES, PLAIN_HEADER_BYTES,
    SALT_BYTES, TAG_BYTES,
};
use crate::stream::{ByteRead, ByteWrite};

/// How much work deriving the key from the backup password takes.
///
/// The default (64 MiB of memory, 3 passes, 1 lane) is what Argon2id recommends for a
/// password. [`KdfParams::cheap`] exists for tests, which run the derivation many times;
/// a backup made with it is as weak as its password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    /// Memory in 1 KiB blocks.
    pub m_cost: u32,
    /// Passes over that memory.
    pub t_cost: u32,
    /// Lanes (threads).
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            m_cost: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

impl KdfParams {
    /// The cheapest parameters Argon2 accepts, for tests only.
    pub fn cheap() -> Self {
        Self {
            m_cost: 1024,
            t_cost: 1,
            p_cost: 1,
        }
    }

    fn validate(self) -> Result<Self, BackupError> {
        if self.m_cost > MAX_KDF_M_COST
            || self.t_cost > MAX_KDF_T_COST
            || self.p_cost > MAX_KDF_P_COST
            || self.t_cost == 0
            || self.p_cost == 0
        {
            return Err(BackupError::InvalidKdf);
        }
        Params::new(self.m_cost, self.t_cost, self.p_cost, Some(KEY_BYTES))
            .map_err(|_| BackupError::InvalidKdf)?;
        Ok(self)
    }
}

fn derive_key(
    password: &str,
    salt: &[u8],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; KEY_BYTES]>, BackupError> {
    let kdf = kdf.validate()?;
    let params = Params::new(kdf.m_cost, kdf.t_cost, kdf.p_cost, Some(KEY_BYTES))
        .map_err(|_| BackupError::InvalidKdf)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY_BYTES]);
    argon2
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|_| BackupError::InvalidKdf)?;
    Ok(key)
}

fn random(bytes: &mut [u8]) -> Result<(), BackupError> {
    getrandom::fill(bytes).map_err(|_| BackupError::RandomUnavailable)
}

/// The plaintext header every backup starts with.
fn base_header(flags: u8, kdf: u8) -> Vec<u8> {
    let mut header = Vec::with_capacity(ENCRYPTED_HEADER_BYTES);
    header.extend_from_slice(MAGIC);
    header.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    header.push(flags);
    header.push(kdf);
    header
}

/// The associated data of one chunk: everything that must not change.
fn chunk_aad(header: &[u8], index: u32, final_chunk: bool) -> Vec<u8> {
    let mut aad = Vec::with_capacity(header.len() + 5);
    aad.extend_from_slice(header);
    aad.extend_from_slice(&index.to_le_bytes());
    aad.push(u8::from(final_chunk));
    aad
}

fn chunk_nonce(prefix: &[u8; NONCE_PREFIX_BYTES], index: u32) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[..NONCE_PREFIX_BYTES].copy_from_slice(prefix);
    nonce[NONCE_PREFIX_BYTES..].copy_from_slice(&index.to_le_bytes());
    nonce
}

/// Writes the encrypted payload, chunk by chunk.
pub(crate) struct Encryptor<W: ByteWrite> {
    out: W,
    cipher: Aes256Gcm,
    header: Vec<u8>,
    nonce_prefix: [u8; NONCE_PREFIX_BYTES],
    index: u32,
    buffer: Zeroizing<Vec<u8>>,
    finished: bool,
}

impl<W: ByteWrite> Encryptor<W> {
    /// Writes the header and prepares to seal the payload.
    pub(crate) fn new(mut out: W, password: &str, kdf: KdfParams) -> Result<Self, BackupError> {
        let kdf = kdf.validate()?;
        let mut salt = [0u8; SALT_BYTES];
        let mut nonce_prefix = [0u8; NONCE_PREFIX_BYTES];
        random(&mut salt)?;
        random(&mut nonce_prefix)?;
        let key = derive_key(password, &salt, kdf)?;
        let cipher = Aes256Gcm::new(
            &Key::<Aes256Gcm>::try_from(&key[..]).map_err(|_| BackupError::InvalidKdf)?,
        );

        let mut header = base_header(FLAG_ENCRYPTED, KDF_ARGON2ID);
        header.extend_from_slice(&kdf.m_cost.to_le_bytes());
        header.extend_from_slice(&kdf.t_cost.to_le_bytes());
        header.extend_from_slice(&kdf.p_cost.to_le_bytes());
        header.extend_from_slice(&salt);
        header.extend_from_slice(&nonce_prefix);
        debug_assert_eq!(header.len(), ENCRYPTED_HEADER_BYTES);
        out.write_all(&header)?;

        Ok(Self {
            out,
            cipher,
            header,
            nonce_prefix,
            index: 0,
            buffer: Zeroizing::new(Vec::with_capacity(CHUNK_BYTES)),
            finished: false,
        })
    }

    /// Buffers `data`, sealing every chunk that fills.
    pub(crate) fn write_all(&mut self, mut data: &[u8]) -> Result<(), BackupError> {
        if self.finished {
            return Err(BackupError::Damaged("bytes were written after the end"));
        }
        while !data.is_empty() {
            let room = CHUNK_BYTES - self.buffer.len();
            let take = room.min(data.len());
            self.buffer.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.buffer.len() == CHUNK_BYTES {
                self.seal_chunk(false)?;
            }
        }
        Ok(())
    }

    /// Seals the last data chunk, writes the final empty chunk and flushes.
    pub(crate) fn finish(mut self) -> Result<W, BackupError> {
        if !self.buffer.is_empty() {
            self.seal_chunk(false)?;
        }
        self.seal_chunk(true)?;
        self.out.flush()?;
        self.finished = true;
        Ok(self.out)
    }

    fn seal_chunk(&mut self, final_chunk: bool) -> Result<(), BackupError> {
        let nonce = chunk_nonce(&self.nonce_prefix, self.index);
        let aad = chunk_aad(&self.header, self.index, final_chunk);
        self.index = self
            .index
            .checked_add(1)
            .ok_or(BackupError::Damaged("the backup has too many chunks"))?;
        let ciphertext = self
            .cipher
            .encrypt(
                &AeadNonce::<Aes256Gcm>::try_from(&nonce[..])
                    .map_err(|_| BackupError::Damaged("a chunk nonce is malformed"))?,
                Payload {
                    msg: &self.buffer,
                    aad: &aad,
                },
            )
            .map_err(|_| BackupError::Damaged("a chunk could not be encrypted"))?;
        let length = (self.buffer.len() as u32).to_le_bytes();
        self.out.write_all(&length)?;
        self.out.write_all(&ciphertext)?;
        self.buffer.zeroize();
        Ok(())
    }
}

impl<W: ByteWrite> ByteWrite for Encryptor<W> {
    fn write_all(&mut self, buffer: &[u8]) -> Result<(), BackupError> {
        Encryptor::write_all(self, buffer)
    }

    fn flush(&mut self) -> Result<(), BackupError> {
        // The final chunk is written by `finish`; flushing here only pushes what is sealed.
        self.out.flush()
    }
}

/// Reads and verifies the encrypted payload, chunk by chunk.
pub(crate) struct Decryptor<R: ByteRead> {
    input: R,
    cipher: Aes256Gcm,
    header: Vec<u8>,
    nonce_prefix: [u8; NONCE_PREFIX_BYTES],
    index: u32,
    buffer: Zeroizing<Vec<u8>>,
    position: usize,
    finished: bool,
}

impl<R: ByteRead> Decryptor<R> {
    fn new(
        input: R,
        header: Vec<u8>,
        password: &str,
        kdf: KdfParams,
        salt: &[u8; SALT_BYTES],
        nonce_prefix: [u8; NONCE_PREFIX_BYTES],
    ) -> Result<Self, BackupError> {
        debug_assert_eq!(header.len(), ENCRYPTED_HEADER_BYTES);
        let key = derive_key(password, salt, kdf)?;
        let cipher = Aes256Gcm::new(
            &Key::<Aes256Gcm>::try_from(&key[..]).map_err(|_| BackupError::InvalidKdf)?,
        );
        Ok(Self {
            input,
            cipher,
            header,
            nonce_prefix,
            index: 0,
            buffer: Zeroizing::new(Vec::new()),
            position: 0,
            finished: false,
        })
    }

    fn next_chunk(&mut self) -> Result<(), BackupError> {
        let mut length = [0u8; 4];
        self.input.read_exact(&mut length)?;
        let plain_len = u32::from_le_bytes(length);
        if plain_len as usize > CHUNK_BYTES {
            return Err(BackupError::Damaged(
                "a chunk is larger than this version writes",
            ));
        }
        // A zero-length chunk is the end marker: the writer never seals empty data chunks.
        let final_chunk = plain_len == 0;
        let mut ciphertext = vec![0u8; plain_len as usize + TAG_BYTES];
        self.input.read_exact(&mut ciphertext)?;
        let nonce = chunk_nonce(&self.nonce_prefix, self.index);
        let aad = chunk_aad(&self.header, self.index, final_chunk);
        self.index = self
            .index
            .checked_add(1)
            .ok_or(BackupError::Damaged("the backup has too many chunks"))?;
        let plaintext = self
            .cipher
            .decrypt(
                &AeadNonce::<Aes256Gcm>::try_from(&nonce[..])
                    .map_err(|_| BackupError::Damaged("a chunk nonce is malformed"))?,
                Payload {
                    msg: &ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| BackupError::Authentication)?;
        self.buffer = Zeroizing::new(plaintext);
        self.position = 0;
        if final_chunk {
            let mut extra = [0u8; 1];
            if self.input.read(&mut extra)? != 0 {
                return Err(BackupError::Damaged("data after the end of the backup"));
            }
            self.finished = true;
        }
        Ok(())
    }
}

impl<R: ByteRead> ByteRead for Decryptor<R> {
    fn read(&mut self, out: &mut [u8]) -> Result<usize, BackupError> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.position == self.buffer.len() {
            if self.finished {
                return Ok(0);
            }
            self.next_chunk()?;
            if self.buffer.is_empty() {
                // The final chunk authenticates to nothing.
                return Ok(0);
            }
        }
        let count = (self.buffer.len() - self.position).min(out.len());
        out[..count].copy_from_slice(&self.buffer[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }
}

fn read_array<R: ByteRead, const N: usize>(input: &mut R) -> Result<[u8; N], BackupError> {
    let mut bytes = [0u8; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The payload of a backup: the bytes as they are, or decrypted.
pub(crate) enum PayloadReader<R: ByteRead> {
    Plain(R),
    Encrypted(Box<Decryptor<R>>),
}

impl<R: ByteRead> ByteRead for PayloadReader<R> {
    fn read(&mut self, out: &mut [u8]) -> Result<usize, BackupError> {
        match self {
            Self::Plain(input) => input.read(out),
            Self::Encrypted(decryptor) => decryptor.read(out),
        }
    }
}

/// Reads the header of a backup and returns its payload.
///
/// An encrypted backup needs `password`; a plain one ignores it.
pub(crate) fn open<R: ByteRead>(
    mut input: R,
    password: Option<&str>,
) -> Result<PayloadReader<R>, BackupError> {
    let mut base = [0u8; PLAIN_HEADER_BYTES];
    input.read_exact(&mut base)?;
    if &base[..8] != MAGIC {
        return Err(BackupError::NotABackup);
    }
    let version = u16::from_le_bytes([base[8], base[9]]);
    if version != FORMAT_VERSION {
        return Err(BackupError::UnsupportedVersion(version));
    }
    let flags = base[10];
    if flags & !FLAG_ENCRYPTED != 0 {
        return Err(BackupError::NotABackup);
    }
    if flags & FLAG_ENCRYPTED == 0 {
        return Ok(PayloadReader::Plain(input));
    }
    if base[11] != KDF_ARGON2ID {
        return Err(BackupError::UnknownContent);
    }
    let password = password.ok_or(BackupError::PasswordRequired)?;
    // The header is the associated data of every chunk, so it is rebuilt exactly as written.
    let mut header = base.to_vec();
    let mut field = [0u8; 4];
    input.read_exact(&mut field)?;
    header.extend_from_slice(&field);
    let m_cost = u32::from_le_bytes(field);
    input.read_exact(&mut field)?;
    header.extend_from_slice(&field);
    let t_cost = u32::from_le_bytes(field);
    input.read_exact(&mut field)?;
    header.extend_from_slice(&field);
    let p_cost = u32::from_le_bytes(field);
    let salt: [u8; SALT_BYTES] = read_array(&mut input)?;
    header.extend_from_slice(&salt);
    let nonce_prefix: [u8; NONCE_PREFIX_BYTES] = read_array(&mut input)?;
    header.extend_from_slice(&nonce_prefix);
    debug_assert_eq!(header.len(), ENCRYPTED_HEADER_BYTES);
    let kdf = KdfParams {
        m_cost,
        t_cost,
        p_cost,
    };
    Ok(PayloadReader::Encrypted(Box::new(Decryptor::new(
        input,
        header,
        password,
        kdf,
        &salt,
        nonce_prefix,
    )?)))
}

/// The payload writer of a backup: plain bytes, or sealed chunks.
pub(crate) enum PayloadWriter<W: ByteWrite> {
    Plain(W),
    Encrypted(Box<Encryptor<W>>),
}

impl<W: ByteWrite> ByteWrite for PayloadWriter<W> {
    fn write_all(&mut self, buffer: &[u8]) -> Result<(), BackupError> {
        match self {
            Self::Plain(out) => out.write_all(buffer),
            Self::Encrypted(encryptor) => encryptor.write_all(buffer),
        }
    }

    fn flush(&mut self) -> Result<(), BackupError> {
        match self {
            Self::Plain(out) => out.flush(),
            Self::Encrypted(encryptor) => encryptor.flush(),
        }
    }
}

impl<W: ByteWrite> PayloadWriter<W> {
    /// Ends the payload (the final chunk when encrypted) and returns the destination.
    pub(crate) fn finish(self) -> Result<W, BackupError> {
        match self {
            Self::Plain(out) => Ok(out),
            Self::Encrypted(encryptor) => encryptor.finish(),
        }
    }
}

/// Writes the header of a backup and returns its payload writer.
///
/// A password (`Some`, not empty) encrypts; `None` writes the payload in the clear.
pub(crate) fn seal<W: ByteWrite>(
    mut out: W,
    password: Option<&str>,
    kdf: KdfParams,
) -> Result<PayloadWriter<W>, BackupError> {
    match password {
        None => {
            out.write_all(&base_header(0, 0))?;
            Ok(PayloadWriter::Plain(out))
        }
        Some("") => Err(BackupError::EmptyPassword),
        Some(password) => Ok(PayloadWriter::Encrypted(Box::new(Encryptor::new(
            out, password, kdf,
        )?))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "correct horse battery staple";

    fn sealed(data: &[u8], password: Option<&str>) -> Vec<u8> {
        let mut out = Vec::new();
        let mut writer =
            seal(&mut out, password, KdfParams::cheap()).expect("the header should be written");
        writer.write_all(data).expect("the data should be sealed");
        writer.finish().expect("the final chunk should be written");
        out
    }

    fn opened(bytes: &[u8], password: Option<&str>) -> Result<Vec<u8>, BackupError> {
        let mut reader = open(bytes, password)?;
        let mut out = Vec::new();
        let mut buffer = [0u8; 7919];
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buffer[..read]);
        }
    }

    #[test]
    fn plain_payloads_round_trip() {
        assert_eq!(opened(&sealed(b"hello", None), None).unwrap(), b"hello");
        assert_eq!(opened(&sealed(b"", None), None).unwrap(), b"");
    }

    #[test]
    fn encrypted_payloads_round_trip() {
        assert_eq!(
            opened(&sealed(b"hello", Some(PASSWORD)), Some(PASSWORD)).unwrap(),
            b"hello"
        );
        assert_eq!(
            opened(&sealed(b"", Some(PASSWORD)), Some(PASSWORD)).unwrap(),
            b""
        );
    }

    #[test]
    fn a_multi_chunk_payload_round_trips() {
        let data: Vec<u8> = (0..(CHUNK_BYTES * 2 + 12345))
            .map(|index| (index % 251) as u8)
            .collect();

        let read = opened(&sealed(&data, Some(PASSWORD)), Some(PASSWORD)).unwrap();

        assert_eq!(read, data);
    }

    #[test]
    fn an_exact_chunk_multiple_round_trips() {
        let data = vec![7u8; CHUNK_BYTES * 2];

        let read = opened(&sealed(&data, Some(PASSWORD)), Some(PASSWORD)).unwrap();

        assert_eq!(read, data);
    }

    #[test]
    fn a_wrong_password_fails_before_any_plaintext() {
        let bytes = sealed(b"hello", Some(PASSWORD));

        assert!(matches!(
            opened(&bytes, Some("wrong")),
            Err(BackupError::Authentication)
        ));
    }

    #[test]
    fn an_encrypted_backup_needs_a_password() {
        assert!(matches!(
            opened(&sealed(b"hello", Some(PASSWORD)), None),
            Err(BackupError::PasswordRequired)
        ));
    }

    #[test]
    fn an_empty_password_is_refused() {
        let mut out = Vec::new();

        assert!(matches!(
            seal(&mut out, Some(""), KdfParams::cheap()),
            Err(BackupError::EmptyPassword)
        ));
    }

    #[test]
    fn a_changed_ciphertext_byte_fails() {
        let mut bytes = sealed(&vec![9u8; CHUNK_BYTES + 10], Some(PASSWORD));
        let last = bytes.len() - 1;
        bytes[last] ^= 1;

        assert!(matches!(
            opened(&bytes, Some(PASSWORD)),
            Err(BackupError::Authentication)
        ));
    }

    #[test]
    fn a_changed_salt_fails() {
        let mut bytes = sealed(b"hello", Some(PASSWORD));
        // The salt sits after magic, version, flags, kdf and the three parameters.
        bytes[24] ^= 1;

        assert!(matches!(
            opened(&bytes, Some(PASSWORD)),
            Err(BackupError::Authentication)
        ));
    }

    #[test]
    fn a_truncated_stream_is_damaged() {
        let bytes = sealed(&vec![1u8; CHUNK_BYTES + 10], Some(PASSWORD));

        for cut in [bytes.len() - 1, 40] {
            assert!(
                matches!(
                    opened(&bytes[..cut], Some(PASSWORD)),
                    Err(BackupError::Damaged(_))
                ),
                "a cut at {cut}"
            );
        }
    }

    /// Where each chunk record starts, after the header.
    fn chunk_starts(bytes: &[u8]) -> Vec<usize> {
        let mut starts = Vec::new();
        let mut at = ENCRYPTED_HEADER_BYTES;
        while at < bytes.len() {
            starts.push(at);
            let length = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            at += 4 + length + TAG_BYTES;
        }
        starts
    }

    #[test]
    fn swapped_chunks_fail() {
        let bytes = sealed(&vec![3u8; CHUNK_BYTES + 100], Some(PASSWORD));
        let starts = chunk_starts(&bytes);
        assert_eq!(starts.len(), 3, "two data chunks and the end marker");
        let records: Vec<&[u8]> = starts
            .iter()
            .enumerate()
            .map(|(index, start)| {
                let end = starts.get(index + 1).copied().unwrap_or(bytes.len());
                &bytes[*start..end]
            })
            .collect();
        let mut swapped = bytes[..ENCRYPTED_HEADER_BYTES].to_vec();
        swapped.extend_from_slice(records[1]);
        swapped.extend_from_slice(records[0]);
        swapped.extend_from_slice(records[2]);

        assert!(matches!(
            opened(&swapped, Some(PASSWORD)),
            Err(BackupError::Authentication)
        ));
    }

    #[test]
    fn a_missing_end_marker_is_damaged() {
        let bytes = sealed(b"hello", Some(PASSWORD));
        let starts = chunk_starts(&bytes);
        let final_start = *starts.last().unwrap();

        assert!(matches!(
            opened(&bytes[..final_start], Some(PASSWORD)),
            Err(BackupError::Damaged(_))
        ));
    }

    #[test]
    fn two_seals_of_one_payload_differ() {
        assert_ne!(
            sealed(b"hello", Some(PASSWORD)),
            sealed(b"hello", Some(PASSWORD))
        );
    }

    #[test]
    fn a_header_from_a_newer_version_is_refused() {
        let mut bytes = sealed(b"hello", None).to_vec();
        bytes[8] = 2;

        assert!(matches!(
            opened(&bytes, None),
            Err(BackupError::UnsupportedVersion(2))
        ));
    }

    #[test]
    fn a_file_that_is_not_a_backup_is_refused() {
        assert!(matches!(
            opened(b"not a backup at all", None),
            Err(BackupError::NotABackup)
        ));
    }
}
