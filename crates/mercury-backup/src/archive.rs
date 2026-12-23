// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The entries of a backup: a small framed format, written and read as a stream.
//!
//! ```text
//! entry      = kind:u8 | name_len:u16 | name | data_len:u64 | data | sha256(kind, name, data)
//! terminator = kind = 0
//! ```
//!
//! Integers are little-endian and `name` is UTF-8. The digest binds the kind, the name and
//! the data, so a changed name is detected even in an unencrypted backup. The reader
//! enforces the crate's limits before it allocates for a field.

use sha2::{Digest as _, Sha256};

use crate::error::BackupError;
use crate::limits::{DIGEST_BYTES, MAX_ENTRIES, MAX_ENTRY_BYTES, MAX_NAME_BYTES};
use crate::stream::{ByteRead, ByteWrite};

/// What an entry holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// One of the profile's JSON files, copied as it is.
    ProfileFile,
    /// A consistent snapshot of the profile database.
    Sqlite,
    /// The saved logins, as the password manager's CSV.
    Passwords,
}

impl EntryKind {
    fn code(self) -> u8 {
        match self {
            Self::ProfileFile => 1,
            Self::Sqlite => 2,
            Self::Passwords => 3,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::ProfileFile),
            2 => Some(Self::Sqlite),
            3 => Some(Self::Passwords),
            _ => None,
        }
    }
}

/// The visible part of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryHeader {
    /// What the entry holds.
    pub kind: EntryKind,
    /// Its file name in the profile (one path component).
    pub name: String,
    /// The number of data bytes that follow.
    pub len: u64,
}

/// Writes entries to a byte stream.
pub(crate) struct ArchiveWriter<W: ByteWrite> {
    out: W,
    entries: usize,
    finished: bool,
}

impl<W: ByteWrite> ArchiveWriter<W> {
    /// A writer that will put its entries in `out`.
    pub(crate) fn new(out: W) -> Self {
        Self {
            out,
            entries: 0,
            finished: false,
        }
    }

    /// Writes one entry, reading exactly `len` bytes from `data`.
    pub(crate) fn entry(
        &mut self,
        kind: EntryKind,
        name: &str,
        len: u64,
        data: &mut dyn ByteRead,
    ) -> Result<(), BackupError> {
        if self.finished {
            return Err(BackupError::Damaged("an entry was written after the end"));
        }
        if self.entries >= MAX_ENTRIES {
            return Err(BackupError::TooManyEntries);
        }
        if name.is_empty() || name.len() > MAX_NAME_BYTES {
            return Err(BackupError::UnsafeEntryName(name.to_owned()));
        }
        if len > MAX_ENTRY_BYTES {
            return Err(BackupError::EntryTooLarge);
        }
        let name_len =
            u16::try_from(name.len()).map_err(|_| BackupError::UnsafeEntryName(name.to_owned()))?;
        self.out.write_all(&[kind.code()])?;
        self.out.write_all(&name_len.to_le_bytes())?;
        self.out.write_all(name.as_bytes())?;
        self.out.write_all(&len.to_le_bytes())?;

        let mut digest = entry_digest(kind, name, len);
        let mut remaining = len;
        let mut buffer = [0u8; 64 * 1024];
        while remaining > 0 {
            let wanted = remaining.min(buffer.len() as u64) as usize;
            data.read_exact(&mut buffer[..wanted])?;
            digest.update(&buffer[..wanted]);
            self.out.write_all(&buffer[..wanted])?;
            remaining -= wanted as u64;
        }
        self.out.write_all(&digest.finalize())?;
        self.entries += 1;
        Ok(())
    }

    /// Writes one entry from memory.
    pub(crate) fn entry_bytes(
        &mut self,
        kind: EntryKind,
        name: &str,
        data: &[u8],
    ) -> Result<(), BackupError> {
        let mut source = data;
        self.entry(kind, name, data.len() as u64, &mut source)
    }

    /// Writes the end marker and flushes.
    pub(crate) fn finish(mut self) -> Result<W, BackupError> {
        self.out.write_all(&[0])?;
        self.out.flush()?;
        self.finished = true;
        Ok(self.out)
    }
}

/// One entry being read.
struct PendingEntry {
    remaining: u64,
    digest: Sha256,
    expected: [u8; DIGEST_BYTES],
}

/// Reads entries from a byte stream.
pub(crate) struct ArchiveReader<R: ByteRead> {
    input: R,
    entries: usize,
    pending: Option<PendingEntry>,
    done: bool,
}

impl<R: ByteRead> ArchiveReader<R> {
    /// A reader over `input`.
    pub(crate) fn new(input: R) -> Self {
        Self {
            input,
            entries: 0,
            pending: None,
            done: false,
        }
    }

    /// Reads the next entry's header, or `None` after the end marker.
    ///
    /// The data of the previous entry must have been copied first.
    pub(crate) fn next_header(&mut self) -> Result<Option<EntryHeader>, BackupError> {
        if self.pending.is_some() {
            return Err(BackupError::Damaged(
                "an entry was not read before the next",
            ));
        }
        if self.done {
            return Ok(None);
        }
        let mut code = [0u8; 1];
        let read = self.input.read(&mut code)?;
        if read == 0 {
            return Err(BackupError::Damaged(
                "the backup ends before its end marker",
            ));
        }
        if code[0] == 0 {
            let mut extra = [0u8; 1];
            if self.input.read(&mut extra)? != 0 {
                return Err(BackupError::Damaged("data after the end marker"));
            }
            self.done = true;
            return Ok(None);
        }
        if self.entries >= MAX_ENTRIES {
            return Err(BackupError::TooManyEntries);
        }
        let kind = EntryKind::from_code(code[0]).ok_or(BackupError::UnknownContent)?;

        let mut name_len = [0u8; 2];
        self.input.read_exact(&mut name_len)?;
        let name_len = usize::from(u16::from_le_bytes(name_len));
        if name_len == 0 || name_len > MAX_NAME_BYTES {
            return Err(BackupError::Damaged(
                "an entry name has an impossible length",
            ));
        }
        let mut name_bytes = vec![0u8; name_len];
        self.input.read_exact(&mut name_bytes)?;
        let name = String::from_utf8(name_bytes)
            .map_err(|_| BackupError::Damaged("an entry name is not UTF-8"))?;

        let mut len_bytes = [0u8; 8];
        self.input.read_exact(&mut len_bytes)?;
        let len = u64::from_le_bytes(len_bytes);
        if len > MAX_ENTRY_BYTES {
            return Err(BackupError::EntryTooLarge);
        }

        self.entries += 1;
        self.pending = Some(PendingEntry {
            remaining: len,
            digest: entry_digest(kind, &name, len),
            expected: [0u8; DIGEST_BYTES],
        });
        Ok(Some(EntryHeader { kind, name, len }))
    }

    /// Copies the current entry's data into `out` and checks its digest.
    pub(crate) fn copy_entry(&mut self, out: &mut dyn ByteWrite) -> Result<(), BackupError> {
        let pending = self
            .pending
            .as_mut()
            .ok_or(BackupError::Damaged("the entry data was read twice"))?;
        let mut buffer = [0u8; 64 * 1024];
        while pending.remaining > 0 {
            let wanted = pending.remaining.min(buffer.len() as u64) as usize;
            self.input.read_exact(&mut buffer[..wanted])?;
            pending.digest.update(&buffer[..wanted]);
            out.write_all(&buffer[..wanted])?;
            pending.remaining -= wanted as u64;
        }
        self.input.read_exact(&mut pending.expected)?;
        self.finish_entry()
    }

    /// Reads the current entry's data and throws it away, checking its digest.
    pub(crate) fn discard_entry(&mut self) -> Result<(), BackupError> {
        let pending = self
            .pending
            .as_mut()
            .ok_or(BackupError::Damaged("the entry data was read twice"))?;
        let mut buffer = [0u8; 64 * 1024];
        while pending.remaining > 0 {
            let wanted = pending.remaining.min(buffer.len() as u64) as usize;
            self.input.read_exact(&mut buffer[..wanted])?;
            pending.digest.update(&buffer[..wanted]);
            pending.remaining -= wanted as u64;
        }
        self.input.read_exact(&mut pending.expected)?;
        self.finish_entry()
    }

    fn finish_entry(&mut self) -> Result<(), BackupError> {
        let pending = self
            .pending
            .take()
            .ok_or(BackupError::Damaged("no entry is being read"))?;
        let computed = pending.digest.finalize();
        if computed.as_slice() != pending.expected {
            return Err(BackupError::Damaged("an entry's checksum does not match"));
        }
        Ok(())
    }
}

/// The digest of an entry's identifying fields and its data, as it is updated.
fn entry_digest(kind: EntryKind, name: &str, len: u64) -> Sha256 {
    let mut digest = Sha256::new();
    digest.update([kind.code()]);
    digest.update((name.len() as u16).to_le_bytes());
    digest.update(name.as_bytes());
    digest.update(len.to_le_bytes());
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(entries: &[(EntryKind, &str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut writer = ArchiveWriter::new(&mut out);
        for (kind, name, data) in entries {
            writer
                .entry_bytes(*kind, name, data)
                .expect("the entry should be written");
        }
        writer.finish().expect("the end marker should be written");
        out
    }

    fn read_all(bytes: &[u8]) -> Result<Vec<(EntryHeader, Vec<u8>)>, BackupError> {
        let mut reader = ArchiveReader::new(bytes);
        let mut result = Vec::new();
        while let Some(header) = reader.next_header()? {
            let mut data = Vec::new();
            reader.copy_entry(&mut data)?;
            result.push((header, data));
        }
        Ok(result)
    }

    #[test]
    fn entries_round_trip() {
        let bytes = written(&[
            (EntryKind::ProfileFile, "settings.json", b"{\"a\":1}"),
            (EntryKind::Sqlite, "places.sqlite", b"SQLite format 3\0"),
            (EntryKind::Passwords, "passwords.csv", b""),
        ]);

        let entries = read_all(&bytes).expect("the archive should be read");

        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].0.kind, EntryKind::ProfileFile);
        assert_eq!(entries[0].0.name, "settings.json");
        assert_eq!(entries[0].1, b"{\"a\":1}");
        assert_eq!(entries[2].0.kind, EntryKind::Passwords);
        assert!(entries[2].1.is_empty());
    }

    #[test]
    fn an_empty_archive_is_only_the_end_marker() {
        assert_eq!(written(&[]), [0]);
        assert_eq!(read_all(&[0]).expect("an empty archive"), []);
    }

    #[test]
    fn a_truncated_entry_is_damaged() {
        let bytes = written(&[(EntryKind::ProfileFile, "settings.json", b"hello")]);

        for cut in [5, 13, bytes.len() - 1] {
            assert!(
                matches!(read_all(&bytes[..cut]), Err(BackupError::Damaged(_))),
                "a cut at {cut}"
            );
        }
    }

    #[test]
    fn a_changed_byte_is_caught_by_the_digest() {
        let mut bytes = written(&[(EntryKind::ProfileFile, "settings.json", b"hello")]);
        let last_data = bytes
            .iter()
            .position(|byte| *byte == b'h')
            .expect("the data is in the archive");
        bytes[last_data] = b'H';

        assert!(matches!(read_all(&bytes), Err(BackupError::Damaged(_))));
    }

    #[test]
    fn a_changed_name_is_caught_by_the_digest() {
        let mut bytes = written(&[(EntryKind::ProfileFile, "settings.json", b"hello")]);
        let name = bytes
            .windows("settings.json".len())
            .position(|window| window == b"settings.json")
            .expect("the name is in the archive");
        bytes[name] = b'S';

        assert!(matches!(read_all(&bytes), Err(BackupError::Damaged(_))));
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        let mut bytes = written(&[(EntryKind::ProfileFile, "settings.json", b"x")]);
        bytes[0] = 9;

        assert!(matches!(read_all(&bytes), Err(BackupError::UnknownContent)));
    }

    #[test]
    fn data_after_the_end_marker_is_refused() {
        let mut bytes = written(&[]);
        bytes.push(1);

        assert!(matches!(read_all(&bytes), Err(BackupError::Damaged(_))));
    }

    #[test]
    fn reading_the_data_twice_is_refused() {
        let bytes = written(&[(EntryKind::ProfileFile, "settings.json", b"hello")]);
        let mut reader = ArchiveReader::new(bytes.as_slice());
        reader.next_header().expect("a header").expect("an entry");
        let mut data = Vec::new();
        reader.copy_entry(&mut data).expect("the first read");

        assert!(reader.copy_entry(&mut data).is_err());
    }

    #[test]
    fn too_many_entries_are_refused() {
        let mut writer_out = Vec::new();
        {
            let mut writer = ArchiveWriter::new(&mut writer_out);
            for index in 0..MAX_ENTRIES {
                writer
                    .entry_bytes(EntryKind::ProfileFile, &format!("file-{index}"), b"")
                    .expect("an entry");
            }
            assert!(matches!(
                writer.entry_bytes(EntryKind::ProfileFile, "one-too-many", b""),
                Err(BackupError::TooManyEntries)
            ));
            writer.finish().expect("the end marker");
        }
        assert_eq!(
            read_all(&writer_out)
                .expect("the entries within the limit")
                .len(),
            MAX_ENTRIES
        );
    }

    #[test]
    fn an_over_long_name_is_refused_when_writing() {
        let mut out = Vec::new();
        let mut writer = ArchiveWriter::new(&mut out);
        let name = "x".repeat(MAX_NAME_BYTES + 1);

        assert!(matches!(
            writer.entry_bytes(EntryKind::ProfileFile, &name, b""),
            Err(BackupError::UnsafeEntryName(_))
        ));
    }
}
