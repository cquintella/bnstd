// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The file members' input and output through the host table: a file read
//! under the host's read policy, and a new owner-only output file the host
//! creates exclusively and removes unless the member commits it.

use std::io::{self, Read, Write};

use bn_core_crypto::CryptoFailure;
use bn_core_crypto::crypto_file::NewFile;
use bn_provider_abi::abi_types::{bn_ctx, io_error_from_host_status};
use bn_provider_abi::host_file::{HostFileError, PrivateFile, ReadFile};

/// A host file status as the `IO_ERROR` failure the file members report.
fn file_failure(error: HostFileError) -> CryptoFailure {
    CryptoFailure::FileIo(io_error_from_host_status(error.0, io::ErrorKind::Other).to_string())
}

/// A host file status as an `io::Error`, for the core's streaming readers.
fn io_failure(error: HostFileError) -> io::Error {
    io_error_from_host_status(error.0, io::ErrorKind::Other)
}

/// A file opened for reading through the host.
pub(crate) struct Input<'ctx>(ReadFile<'ctx>);

impl<'ctx> Input<'ctx> {
    /// Opens `path` for reading.
    pub(crate) fn open(ctx: &'ctx bn_ctx, path: &str) -> Result<Self, CryptoFailure> {
        ReadFile::open(ctx, path).map(Self).map_err(file_failure)
    }
}

impl Read for Input<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer).map_err(io_failure)
    }
}

/// A new owner-only output file; dropped uncommitted, the host removes it.
pub(crate) struct Output<'ctx>(Option<PrivateFile<'ctx>>);

impl<'ctx> Output<'ctx> {
    /// The creator of `path` the core calls once the input is valid, so a
    /// refused input never creates the output.
    pub(crate) fn creator(
        ctx: &'ctx bn_ctx,
        path: &'ctx str,
    ) -> impl FnOnce() -> Result<Self, CryptoFailure> + 'ctx {
        move || {
            PrivateFile::create(ctx, path)
                .map(|file| Self(Some(file)))
                .map_err(file_failure)
        }
    }

    fn file(&mut self) -> io::Result<&mut PrivateFile<'ctx>> {
        self.0
            .as_mut()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))
    }
}

impl Write for Output<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.file()?.write_all(bytes).map_err(io_failure)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl NewFile for Output<'_> {
    fn commit(mut self) -> Result<(), CryptoFailure> {
        match self.0.take() {
            Some(file) => file.commit().map_err(file_failure),
            None => Err(file_failure(HostFileError(0))),
        }
    }
}
