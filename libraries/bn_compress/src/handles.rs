// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Host ARC handle classes and host-table `FileAccess` adapter for `BNCompress`.

use bn_core_compress::catalog::generated::compress as txt;
use std::io;
use std::path::Path;

use bn_core_compress::{FileAccess, ZipArchiveHandle};
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::arc::{publish_arc, publish_immutable_arc, with_arc, with_immutable_arc};
use bn_provider_abi::host_file::{HostFileError, HostHandle, dir_create_all, with_host_io};
use bn_provider_abi::{define_arc_class, define_immutable_arc_class};

use crate::outcome::{Done, Fail};

define_immutable_arc_class!(
    pub(crate) BytesValue(Box<[u8]>),
    bn_provider_abi::c_text!(txt::CLASS_BYTES),
    bn_compress_bytes_destroy
);

define_arc_class!(
    pub(crate) RawZipValue(ZipArchiveHandle<HostHandle>),
    bn_provider_abi::c_text!(txt::CLASS_RAW_ZIP),
    bn_compress_raw_zip_destroy
);

/// Registers an immutable `Bytes` buffer with the host ARC.
pub(crate) fn publish_bytes(ctx: &bn_ctx, bytes: Vec<u8>) -> Done<u64> {
    publish_immutable_arc(ctx, BytesValue(bytes.into_boxed_slice())).ok_or_else(Fail::contract)
}

/// Runs `operation` lock-free on the immutable `Bytes` payload of `handle`.
pub(crate) fn with_bytes<R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&[u8]) -> Done<R>,
) -> Done<R> {
    with_immutable_arc(ctx, handle, Fail::contract, |value: &BytesValue| {
        operation(&value.0)
    })
}

/// Registers a `RawZip` archive with the host ARC.
pub(crate) fn publish_zip(ctx: &bn_ctx, archive: ZipArchiveHandle<HostHandle>) -> Done<u64> {
    publish_arc(ctx, RawZipValue(archive)).ok_or_else(Fail::contract)
}

/// Runs `operation` on the `RawZip` payload of `handle` with `ctx` bound for
/// streaming host file I/O.
pub(crate) fn with_zip<R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut ZipArchiveHandle<HostHandle>, &HostAccess<'_>) -> Done<R>,
) -> Done<R> {
    with_arc(ctx, handle, Fail::contract, |value: &mut RawZipValue| {
        let access = HostAccess { ctx };
        with_host_io(ctx, || operation(&mut value.0, &access))
    })
}

/// `FileAccess` backed strictly by the host ABI table (`bn_host_v1`).
pub(crate) struct HostAccess<'ctx> {
    pub(crate) ctx: &'ctx bn_ctx,
}

fn path_str(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
}

impl FileAccess for HostAccess<'_> {
    type File = HostHandle;

    fn open_read(&self, path: &Path) -> io::Result<Self::File> {
        let text = path_str(path)?;
        HostHandle::open_read(self.ctx, text).map_err(HostFileError::into_io_error)
    }

    fn create_staged(&self, path: &Path, replace: bool) -> io::Result<Self::File> {
        let text = path_str(path)?;
        HostHandle::create_staged(self.ctx, text, replace).map_err(HostFileError::into_io_error)
    }

    fn commit_file(&self, file: Self::File) -> io::Result<()> {
        file.commit(self.ctx).map_err(HostFileError::into_io_error)
    }

    fn discard_file(&self, file: Self::File) -> io::Result<()> {
        file.discard(self.ctx).map_err(HostFileError::into_io_error)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        let text = path_str(path)?;
        dir_create_all(self.ctx, text).map_err(HostFileError::into_io_error)
    }

    fn is_refusal(&self, error: &io::Error) -> bool {
        error.kind() == io::ErrorKind::PermissionDenied
    }
}
