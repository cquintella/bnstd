// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNCompress.binding` (`binding 2`, ABI 0) native exports.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own the argument and out-slot pointers"
)]

use std::ffi::c_char;

use bn_core_compress::{
    CompressError, ZipArchiveHandle, decode_hex, deflate, encode_hex, gunzip, gzip, inflate,
};
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::arc::InitialOut as Initial;
use bn_provider_abi::host::{Outcome, export_status, export_with};
use bn_provider_abi::host_file::with_host_io;

use crate::handles::{HostAccess, publish_bytes, publish_zip, with_bytes, with_zip};
use crate::outcome::{Done, context, count, host_text, index, text};

macro_rules! member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, $operation:literal, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty,)* out: *mut $out) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<$out> {
                let run = || -> Done<$out> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|failure| failure.report(ctx_ref, $operation))
            };
            // SAFETY: the caller owns `ctx` and `out` for this call.
            unsafe { export_with(ctx, out, <$out as Initial>::INITIAL, body) }
        }
    };
}

macro_rules! stop_member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty,)* out: *mut $out) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<$out> {
                let run = || -> Done<$out> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|failure| failure.stop(ctx_ref))
            };
            // SAFETY: the caller owns `ctx` and `out` for this call.
            unsafe { export_with(ctx, out, <$out as Initial>::INITIAL, body) }
        }
    };
}

macro_rules! void_member {
    ($export:ident($($arg:ident: $ty:ty),*), $operation:literal, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty),*) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<()> {
                let run = || -> Done<()> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|failure| failure.report(ctx_ref, $operation))
            };
            // SAFETY: the caller owns `ctx` for this call.
            unsafe { export_status(ctx, body) }
        }
    };
}

macro_rules! void_stop_member {
    ($export:ident($($arg:ident: $ty:ty),*), |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty),*) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<()> {
                let run = || -> Done<()> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|failure| failure.stop(ctx_ref))
            };
            // SAFETY: the caller owns `ctx` for this call.
            unsafe { export_status(ctx, body) }
        }
    };
}

// --- Bytes ---

stop_member!(bn_compress_bytes_new() -> u64, |ctx| {
    publish_bytes(ctx, Vec::new())
});

stop_member!(bn_compress_bytes_length(handle: u64) -> i64, |ctx| {
    with_bytes(ctx, handle, |bytes| count(bytes.len()))
});

stop_member!(bn_compress_bytes_to_hex(handle: u64) -> *mut c_char, |ctx| {
    with_bytes(ctx, handle, |bytes| host_text(ctx, &encode_hex(bytes)))
});

member!(bn_compress_bytes_to_text(handle: u64) -> *mut c_char, "Bytes.ToText", |ctx| {
    with_bytes(ctx, handle, |bytes| {
        let decoded = std::str::from_utf8(bytes)
            .map_err(|error| CompressError::invalid_utf8(error.to_string()))?;
        host_text(ctx, decoded)
    })
});

// --- Top-level functions ---

stop_member!(bn_compress_from_text(input: *const c_char) -> u64, |ctx| {
    let bytes = text(ctx, input)?.as_bytes().to_vec();
    publish_bytes(ctx, bytes)
});

member!(bn_compress_from_hex(input: *const c_char) -> u64, "FromHex", |ctx| {
    let hex = text(ctx, input)?;
    let decoded = decode_hex(hex).ok_or_else(CompressError::malformed_hex)?;
    publish_bytes(ctx, decoded)
});

member!(bn_compress_deflate(handle: u64) -> u64, "Deflate", |ctx| {
    let compressed = with_bytes(ctx, handle, |bytes| Ok(deflate(bytes)?))?;
    publish_bytes(ctx, compressed)
});

member!(bn_compress_inflate(handle: u64) -> u64, "Inflate", |ctx| {
    let expanded = with_bytes(ctx, handle, |bytes| Ok(inflate(bytes)?))?;
    publish_bytes(ctx, expanded)
});

member!(bn_compress_gzip(handle: u64) -> u64, "Gzip", |ctx| {
    let compressed = with_bytes(ctx, handle, |bytes| Ok(gzip(bytes)?))?;
    publish_bytes(ctx, compressed)
});

member!(bn_compress_gunzip(handle: u64) -> u64, "Gunzip", |ctx| {
    let expanded = with_bytes(ctx, handle, |bytes| Ok(gunzip(bytes)?))?;
    publish_bytes(ctx, expanded)
});

member!(bn_compress_deflate_text(input: *const c_char) -> u64, "DeflateText", |ctx| {
    let compressed = deflate(text(ctx, input)?.as_bytes())?;
    publish_bytes(ctx, compressed)
});

member!(bn_compress_inflate_text(handle: u64) -> *mut c_char, "InflateText", |ctx| {
    let expanded = with_bytes(ctx, handle, |bytes| Ok(inflate(bytes)?))?;
    let decoded = String::from_utf8(expanded)
        .map_err(|error| CompressError::invalid_utf8(error.to_string()))?;
    host_text(ctx, &decoded)
});

member!(bn_compress_gzip_text(input: *const c_char) -> u64, "GzipText", |ctx| {
    let compressed = gzip(text(ctx, input)?.as_bytes())?;
    publish_bytes(ctx, compressed)
});

member!(bn_compress_gunzip_text(handle: u64) -> *mut c_char, "GunzipText", |ctx| {
    let expanded = with_bytes(ctx, handle, |bytes| Ok(gunzip(bytes)?))?;
    let decoded = String::from_utf8(expanded)
        .map_err(|error| CompressError::invalid_utf8(error.to_string()))?;
    host_text(ctx, &decoded)
});

// --- RawZip (wrapped by BNCompress.ZipArchive) ---

stop_member!(bn_compress_raw_zip_new() -> u64, |ctx| {
    publish_zip(ctx, ZipArchiveHandle::closed())
});

member!(bn_compress_native_zip_create(path: *const c_char) -> u64, "ZipArchive.Create", |ctx| {
    let path = text(ctx, path)?;
    let access = HostAccess { ctx };
    with_host_io(ctx, || {
        let archive = ZipArchiveHandle::create(path, &access)?;
        publish_zip(ctx, archive)
    })
});

member!(bn_compress_native_zip_open(path: *const c_char) -> u64, "ZipArchive.Open", |ctx| {
    let path = text(ctx, path)?;
    let access = HostAccess { ctx };
    with_host_io(ctx, || {
        let archive = ZipArchiveHandle::open(path, &access)?;
        publish_zip(ctx, archive)
    })
});

void_member!(
    bn_compress_native_zip_add_file(raw: u64, entry_name: *const c_char, disk_path: *const c_char),
    "ZipArchive.AddFile",
    |ctx| {
        let entry = text(ctx, entry_name)?;
        let path = text(ctx, disk_path)?;
        with_zip(ctx, raw, |archive, access| {
            archive.add_file(entry, path, access)?;
            Ok(())
        })
    }
);

void_member!(
    bn_compress_native_zip_add_text(raw: u64, entry_name: *const c_char, content: *const c_char),
    "ZipArchive.AddText",
    |ctx| {
        let entry = text(ctx, entry_name)?;
        let body = text(ctx, content)?;
        with_zip(ctx, raw, |archive, _| {
            archive.add_text(entry, body)?;
            Ok(())
        })
    }
);

void_member!(
    bn_compress_native_zip_add_stored_text(raw: u64, entry_name: *const c_char, content: *const c_char),
    "ZipArchive.AddStoredText",
    |ctx| {
        let entry = text(ctx, entry_name)?;
        let body = text(ctx, content)?;
        with_zip(ctx, raw, |archive, _| {
            archive.add_stored_text(entry, body)?;
            Ok(())
        })
    }
);

void_member!(
    bn_compress_native_zip_add_bytes(raw: u64, entry_name: *const c_char, data: u64),
    "ZipArchive.AddBytes",
    |ctx| {
        let entry = text(ctx, entry_name)?;
        with_bytes(ctx, data, |bytes| {
            with_zip(ctx, raw, |archive, _| {
                archive.add_bytes(entry, bytes, false)?;
                Ok(())
            })
        })
    }
);

void_member!(
    bn_compress_native_zip_add_stored_bytes(raw: u64, entry_name: *const c_char, data: u64),
    "ZipArchive.AddStoredBytes",
    |ctx| {
        let entry = text(ctx, entry_name)?;
        with_bytes(ctx, data, |bytes| {
            with_zip(ctx, raw, |archive, _| {
                archive.add_stored_bytes(entry, bytes)?;
                Ok(())
            })
        })
    }
);

void_member!(
    bn_compress_native_zip_extract_all(raw: u64, destination_dir: *const c_char),
    "ZipArchive.ExtractAll",
    |ctx| {
        let dest = text(ctx, destination_dir)?;
        with_zip(ctx, raw, |archive, access| {
            archive.extract_all(dest, access)?;
            Ok(())
        })
    }
);

void_member!(
    bn_compress_native_zip_extract_file(raw: u64, entry_name: *const c_char, disk_path: *const c_char),
    "ZipArchive.ExtractFile",
    |ctx| {
        let entry = text(ctx, entry_name)?;
        let path = text(ctx, disk_path)?;
        with_zip(ctx, raw, |archive, access| {
            archive.extract_file(entry, path, access)?;
            Ok(())
        })
    }
);

member!(
    bn_compress_native_zip_extract_text(raw: u64, entry_name: *const c_char) -> *mut c_char,
    "ZipArchive.ExtractText",
    |ctx| {
        let entry = text(ctx, entry_name)?;
        let decoded = with_zip(ctx, raw, |archive, _| Ok(archive.extract_text(entry)?))?;
        host_text(ctx, &decoded)
    }
);

member!(
    bn_compress_native_zip_extract_bytes(raw: u64, entry_name: *const c_char) -> u64,
    "ZipArchive.ExtractBytes",
    |ctx| {
        let entry = text(ctx, entry_name)?;
        let bytes = with_zip(ctx, raw, |archive, _| Ok(archive.extract_bytes(entry)?))?;
        publish_bytes(ctx, bytes)
    }
);

stop_member!(bn_compress_native_zip_entry_count(raw: u64) -> i64, |ctx| {
    with_zip(ctx, raw, |archive, _| {
        let len = archive.entry_count().unwrap_or(0);
        count(len)
    })
});

member!(
    bn_compress_native_zip_entry_name(raw: u64, pos: i32) -> *mut c_char,
    "ZipArchive.EntryName",
    |ctx| {
        let idx = index(pos)?;
        let name = with_zip(ctx, raw, |archive, _| Ok(archive.entry_name(idx)?))?;
        host_text(ctx, &name)
    }
);

void_member!(bn_compress_native_zip_close(raw: u64), "ZipArchive.Close", |ctx| {
    with_zip(ctx, raw, |archive, access| {
        archive.close_with(access)?;
        Ok(())
    })
});

void_stop_member!(bn_compress_native_zip_close_quiet(raw: u64), |ctx| {
    with_zip(ctx, raw, |archive, access| {
        archive.close_with(access).ok();
        Ok(())
    })
});
