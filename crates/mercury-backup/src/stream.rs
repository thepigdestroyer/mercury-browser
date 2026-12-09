// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Byte streams with [`BackupError`] as their error type.
//!
//! The archive, the encryption layer and the code that reads and writes files all speak
//! these two traits instead of [`std::io::Read`] and [`std::io::Write`], so a failure deep
//! in a nested layer (a wrong password, a broken digest) arrives at the caller as its own
//! variant instead of being buried in an [`std::io::Error`].

use std::fs::File;
use std::io::{Read as _, Write as _};

use crate::error::BackupError;

/// A source of bytes.
pub(crate) trait ByteRead {
    /// Reads into `buffer`, returning 0 only at the end of the stream.
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, BackupError>;

    /// Fills `buffer` or fails: a stream that ends early is a damaged backup.
    fn read_exact(&mut self, buffer: &mut [u8]) -> Result<(), BackupError> {
        let mut filled = 0;
        while filled < buffer.len() {
            match self.read(&mut buffer[filled..])? {
                0 => {
                    return Err(BackupError::Damaged(
                        "the file ends in the middle of a value",
                    ));
                }
                read => filled += read,
            }
        }
        Ok(())
    }
}

/// A destination for bytes.
pub(crate) trait ByteWrite {
    /// Writes all of `buffer`.
    fn write_all(&mut self, buffer: &[u8]) -> Result<(), BackupError>;

    /// Pushes buffered bytes to the destination.
    fn flush(&mut self) -> Result<(), BackupError> {
        Ok(())
    }
}

impl ByteRead for &[u8] {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, BackupError> {
        let length = buffer.len().min(self.len());
        let (head, tail) = self.split_at(length);
        buffer[..length].copy_from_slice(head);
        *self = tail;
        Ok(length)
    }
}

impl ByteWrite for Vec<u8> {
    fn write_all(&mut self, buffer: &[u8]) -> Result<(), BackupError> {
        self.extend_from_slice(buffer);
        Ok(())
    }
}

impl ByteWrite for zeroize::Zeroizing<Vec<u8>> {
    fn write_all(&mut self, buffer: &[u8]) -> Result<(), BackupError> {
        self.extend_from_slice(buffer);
        Ok(())
    }
}

impl<T: ByteRead + ?Sized> ByteRead for &mut T {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, BackupError> {
        (**self).read(buffer)
    }
}

impl<T: ByteWrite + ?Sized> ByteWrite for &mut T {
    fn write_all(&mut self, buffer: &[u8]) -> Result<(), BackupError> {
        (**self).write_all(buffer)
    }

    fn flush(&mut self) -> Result<(), BackupError> {
        (**self).flush()
    }
}

/// A file read through [`ByteRead`].
pub(crate) struct FileReader(pub(crate) File);

impl ByteRead for FileReader {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, BackupError> {
        self.0.read(buffer).map_err(BackupError::Io)
    }
}

/// A file written through [`ByteWrite`].
pub(crate) struct FileWriter(pub(crate) File);

impl ByteWrite for FileWriter {
    fn write_all(&mut self, buffer: &[u8]) -> Result<(), BackupError> {
        self.0.write_all(buffer).map_err(BackupError::Io)
    }

    fn flush(&mut self) -> Result<(), BackupError> {
        self.0.flush().map_err(BackupError::Io)
    }
}
