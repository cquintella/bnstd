// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI for `BNCompress.Bytes` and `BNCompress.ZipArchive` using core ARC handles.
//! A compiled program calls these exports directly and `bni` through their generated thunks.

use bn_abi::bn_ctx;
use std::ffi::{CStr, c_char, c_void};
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use crate::secure_fs::OpenMode;
use crate::{c_str, c_string};
use bn_core_compress::{
    CompressError, FileAccess, ZipArchiveHandle, decode_hex, deflate, encode_hex, gunzip, gzip,
    inflate,
};
use bn_rt::FsEntryPolicy as _;

pub(crate) const BN_COMPRESS_OK: i32 = 0;
pub(crate) const BN_COMPRESS_INVALID_ARGUMENT: i32 = 1;

const BYTES_ARC_CLASS: &CStr = c"BNCompress.Bytes";
const ZIP_ARC_CLASS: &CStr = c"BNCompress.ZipArchive";

/// Destructor registered with the core ARC for `BNCompress.Bytes` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_bytes_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(bytes))` in `store_buffer`.
        drop(unsafe { Box::from_raw(payload.cast::<Vec<u8>>()) });
    }
}

/// Destructor registered with the core ARC for `BNCompress.ZipArchive` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::new(archive)))` in `store_archive`.
        let boxed = unsafe { Box::from_raw(payload.cast::<Mutex<ZipArchiveHandle>>()) };
        if let Ok(mut archive) = boxed.into_inner() {
            let _ = archive.close();
        }
    }
}

#[allow(unsafe_code)]
fn store_buffer(ctx: *const bn_ctx, bytes: Vec<u8>) -> u64 {
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return 0;
    }
    let payload = Box::into_raw(Box::new(bytes)).cast::<c_void>();
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_register = unsafe { (*host).arc_register };
    let id = arc_register(
        host_context,
        BYTES_ARC_CLASS.as_ptr(),
        payload,
        Some(bn_rt_compress_bytes_destroy),
    );
    if id == 0 {
        bn_rt_compress_bytes_destroy(payload);
    }
    id
}

#[allow(unsafe_code)]
fn resolve_buffer<'a>(ctx: *const bn_ctx, handle: u64) -> Option<&'a [u8]> {
    if ctx.is_null() || handle == 0 {
        return None;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return None;
    }
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_resolve = unsafe { (*host).arc_resolve };
    let ptr = arc_resolve(host_context, handle, BYTES_ARC_CLASS.as_ptr());
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `ptr` was registered for `Vec<u8>` under `BYTES_ARC_CLASS`.
        Some(unsafe { &*ptr.cast::<Vec<u8>>() }.as_slice())
    }
}

#[allow(unsafe_code)]
fn store_archive(ctx: *const bn_ctx, archive: ZipArchiveHandle) -> u64 {
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return 0;
    }
    let payload = Box::into_raw(Box::new(Mutex::new(archive))).cast::<c_void>();
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_register = unsafe { (*host).arc_register };
    let id = arc_register(
        host_context,
        ZIP_ARC_CLASS.as_ptr(),
        payload,
        Some(bn_rt_zip_destroy),
    );
    if id == 0 {
        bn_rt_zip_destroy(payload);
    }
    id
}

#[allow(unsafe_code)]
fn with_archive<T>(
    ctx: *const bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut ZipArchiveHandle) -> T,
) -> Option<T> {
    if ctx.is_null() || handle == 0 {
        return None;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return None;
    }
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_resolve = unsafe { (*host).arc_resolve };
    let ptr = arc_resolve(host_context, handle, ZIP_ARC_CLASS.as_ptr());
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `ptr` was registered for `Mutex<ZipArchiveHandle>` under `ZIP_ARC_CLASS`.
        let archive = unsafe { &*ptr.cast::<Mutex<ZipArchiveHandle>>() };
        let mut guard = archive.lock().unwrap_or_else(PoisonError::into_inner);
        Some(operation(&mut guard))
    }
}

/// The execution policy of the compiled program (`bn_rt`), through which
/// every file `BNCompress` touches is checked and opened
/// (`language/0.6/bncompress.md`); its rooted operations never follow a
/// symlink.
struct CompiledPolicy;

impl FileAccess for CompiledPolicy {
    fn check(&self, path: &Path, write: bool) -> Result<(), String> {
        if crate::policy::allows_path(path, write) {
            Ok(())
        } else {
            Err(crate::policy::with_fs(|policy| policy.denial_reason(write)).to_string())
        }
    }
    fn open_read(&self, path: &Path) -> io::Result<File> {
        crate::policy::open_path(path, OpenMode::Read)
    }
    fn create(&self, path: &Path) -> io::Result<File> {
        crate::policy::open_path(path, OpenMode::Write)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        crate::policy::with_fs(|policy| policy.create_dir_all(path))
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        crate::policy::with_fs(|policy| policy.remove_file(path))
    }
    fn is_refusal(&self, error: &io::Error) -> bool {
        crate::secure_fs::is_policy_refusal(error)
    }
}

/// Records `err` on the call's context and returns its code.
fn failed(ctx: *const bn_ctx, err: &CompressError, operation: &str) -> i32 {
    bn_abi::report_failure(ctx, err.code, operation, &err.message, &err.cause)
}

// ---------------------------------------------------------------------------
// Bytes C ABI
// ---------------------------------------------------------------------------

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_bytes_from_text(ctx: *const bn_ctx, text: *const c_char) -> u64 {
    store_buffer(
        ctx,
        c_str(text)
            .map(|text| text.as_bytes().to_vec())
            .unwrap_or_default(),
    )
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_bytes_from_hex(
    ctx: *const bn_ctx,
    text: *const c_char,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(text) = c_str(text) else {
        return failed(ctx, &CompressError::invalid_text(), "FromHex");
    };
    let Some(bytes) = decode_hex(text) else {
        return failed(ctx, &CompressError::malformed_hex(), "FromHex");
    };
    let handle = store_buffer(ctx, bytes);
    if handle == 0 {
        return failed(ctx, &CompressError::missing_buffer(), "FromHex");
    }
    // SAFETY: caller guarantees non-null writable slot.
    unsafe { *out = handle };
    BN_COMPRESS_OK
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_bytes_length(ctx: *const bn_ctx, handle: u64) -> i64 {
    resolve_buffer(ctx, handle)
        .and_then(|bytes| i64::try_from(bytes.len()).ok())
        .unwrap_or(-1)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_bytes_to_hex(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    let hex = resolve_buffer(ctx, handle)
        .map(encode_hex)
        .unwrap_or_default();
    c_string(&hex)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_bytes_to_text(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(bytes) = resolve_buffer(ctx, handle) else {
        return failed(ctx, &CompressError::missing_buffer(), "ToText");
    };
    match String::from_utf8(bytes.to_vec()) {
        Ok(s) => {
            // SAFETY: pointer was checked non-null.
            unsafe { *out = c_string(&s) };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &CompressError::invalid_utf8(e.to_string()), "ToText"),
    }
}

// ---------------------------------------------------------------------------
// Compression C ABI
// ---------------------------------------------------------------------------

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_deflate(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(data) = resolve_buffer(ctx, handle) else {
        return failed(ctx, &CompressError::missing_buffer(), "Deflate");
    };
    match deflate(data) {
        Ok(compressed) => {
            let handle = store_buffer(ctx, compressed);
            if handle == 0 {
                return failed(ctx, &CompressError::missing_buffer(), "Deflate");
            }
            // SAFETY: pointer checked non-null.
            unsafe { *out = handle };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "Deflate"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_inflate(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(data) = resolve_buffer(ctx, handle) else {
        return failed(ctx, &CompressError::missing_buffer(), "Inflate");
    };
    match inflate(data) {
        Ok(decompressed) => {
            let handle = store_buffer(ctx, decompressed);
            if handle == 0 {
                return failed(ctx, &CompressError::missing_buffer(), "Inflate");
            }
            // SAFETY: pointer checked non-null.
            unsafe { *out = handle };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "Inflate"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_gzip(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(data) = resolve_buffer(ctx, handle) else {
        return failed(ctx, &CompressError::missing_buffer(), "Gzip");
    };
    match gzip(data) {
        Ok(compressed) => {
            let handle = store_buffer(ctx, compressed);
            if handle == 0 {
                return failed(ctx, &CompressError::missing_buffer(), "Gzip");
            }
            // SAFETY: pointer checked non-null.
            unsafe { *out = handle };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "Gzip"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_gunzip(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(data) = resolve_buffer(ctx, handle) else {
        return failed(ctx, &CompressError::missing_buffer(), "Gunzip");
    };
    match gunzip(data) {
        Ok(decompressed) => {
            let handle = store_buffer(ctx, decompressed);
            if handle == 0 {
                return failed(ctx, &CompressError::missing_buffer(), "Gunzip");
            }
            // SAFETY: pointer checked non-null.
            unsafe { *out = handle };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "Gunzip"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_deflate_text(
    ctx: *const bn_ctx,
    text: *const c_char,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(text) = c_str(text) else {
        return failed(ctx, &CompressError::invalid_text(), "DeflateText");
    };
    match deflate(text.as_bytes()) {
        Ok(compressed) => {
            let handle = store_buffer(ctx, compressed);
            if handle == 0 {
                return failed(ctx, &CompressError::missing_buffer(), "DeflateText");
            }
            // SAFETY: pointer checked non-null.
            unsafe { *out = handle };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "DeflateText"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_inflate_text(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(data) = resolve_buffer(ctx, handle) else {
        return failed(ctx, &CompressError::missing_buffer(), "InflateText");
    };
    match inflate(data) {
        Ok(decompressed) => match String::from_utf8(decompressed) {
            Ok(s) => {
                // SAFETY: pointer checked non-null.
                unsafe { *out = c_string(&s) };
                BN_COMPRESS_OK
            }
            Err(e) => failed(
                ctx,
                &CompressError::invalid_utf8(e.to_string()),
                "InflateText",
            ),
        },
        Err(e) => failed(ctx, &e, "InflateText"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_gzip_text(
    ctx: *const bn_ctx,
    text: *const c_char,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(text) = c_str(text) else {
        return failed(ctx, &CompressError::invalid_text(), "GzipText");
    };
    match gzip(text.as_bytes()) {
        Ok(compressed) => {
            let handle = store_buffer(ctx, compressed);
            if handle == 0 {
                return failed(ctx, &CompressError::missing_buffer(), "GzipText");
            }
            // SAFETY: pointer checked non-null.
            unsafe { *out = handle };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "GzipText"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_compress_gunzip_text(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(data) = resolve_buffer(ctx, handle) else {
        return failed(ctx, &CompressError::missing_buffer(), "GunzipText");
    };
    match gunzip(data) {
        Ok(decompressed) => match String::from_utf8(decompressed) {
            Ok(s) => {
                // SAFETY: pointer checked non-null.
                unsafe { *out = c_string(&s) };
                BN_COMPRESS_OK
            }
            Err(e) => failed(
                ctx,
                &CompressError::invalid_utf8(e.to_string()),
                "GunzipText",
            ),
        },
        Err(e) => failed(ctx, &e, "GunzipText"),
    }
}

// ---------------------------------------------------------------------------
// ZipArchive C ABI
// ---------------------------------------------------------------------------

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_create(ctx: *const bn_ctx, path: *const c_char, out: *mut u64) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(path) = c_str(path) else {
        return failed(ctx, &CompressError::invalid_text(), "ZipArchive.Create");
    };
    match ZipArchiveHandle::create(path, &CompiledPolicy) {
        Ok(archive) => {
            let handle = store_archive(ctx, archive);
            if handle == 0 {
                return failed(ctx, &CompressError::missing_archive(), "ZipArchive.Create");
            }
            // SAFETY: pointer checked non-null.
            unsafe { *out = handle };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "ZipArchive.Create"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_open(ctx: *const bn_ctx, path: *const c_char, out: *mut u64) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(path) = c_str(path) else {
        return failed(ctx, &CompressError::invalid_text(), "ZipArchive.Open");
    };
    match ZipArchiveHandle::open(path, &CompiledPolicy) {
        Ok(archive) => {
            let handle = store_archive(ctx, archive);
            if handle == 0 {
                return failed(ctx, &CompressError::missing_archive(), "ZipArchive.Open");
            }
            // SAFETY: pointer checked non-null.
            unsafe { *out = handle };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "ZipArchive.Open"),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_add_file(
    ctx: *const bn_ctx,
    handle: u64,
    entry_name: *const c_char,
    disk_path: *const c_char,
) -> i32 {
    let Some(entry_name) = c_str(entry_name) else {
        return failed(ctx, &CompressError::invalid_text(), "ZipArchive.AddFile");
    };
    let Some(disk_path) = c_str(disk_path) else {
        return failed(ctx, &CompressError::invalid_text(), "ZipArchive.AddFile");
    };
    with_archive(ctx, handle, |archive| {
        match archive.add_file(entry_name, disk_path, &CompiledPolicy) {
            Ok(()) => BN_COMPRESS_OK,
            Err(e) => failed(ctx, &e, "ZipArchive.AddFile"),
        }
    })
    .unwrap_or_else(|| failed(ctx, &CompressError::missing_archive(), "ZipArchive.AddFile"))
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_add_text(
    ctx: *const bn_ctx,
    handle: u64,
    entry_name: *const c_char,
    content: *const c_char,
) -> i32 {
    let Some(entry_name) = c_str(entry_name) else {
        return failed(ctx, &CompressError::invalid_text(), "ZipArchive.AddText");
    };
    let Some(content) = c_str(content) else {
        return failed(ctx, &CompressError::invalid_text(), "ZipArchive.AddText");
    };
    with_archive(ctx, handle, |archive| {
        match archive.add_text(entry_name, content) {
            Ok(()) => BN_COMPRESS_OK,
            Err(e) => failed(ctx, &e, "ZipArchive.AddText"),
        }
    })
    .unwrap_or_else(|| failed(ctx, &CompressError::missing_archive(), "ZipArchive.AddText"))
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_add_stored_text(
    ctx: *const bn_ctx,
    handle: u64,
    entry_name: *const c_char,
    content: *const c_char,
) -> i32 {
    let Some(entry_name) = c_str(entry_name) else {
        return failed(
            ctx,
            &CompressError::invalid_text(),
            "ZipArchive.AddStoredText",
        );
    };
    let Some(content) = c_str(content) else {
        return failed(
            ctx,
            &CompressError::invalid_text(),
            "ZipArchive.AddStoredText",
        );
    };
    with_archive(ctx, handle, |archive| {
        match archive.add_stored_text(entry_name, content) {
            Ok(()) => BN_COMPRESS_OK,
            Err(e) => failed(ctx, &e, "ZipArchive.AddStoredText"),
        }
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            &CompressError::missing_archive(),
            "ZipArchive.AddStoredText",
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_add_bytes(
    ctx: *const bn_ctx,
    handle: u64,
    entry_name: *const c_char,
    bytes_handle: u64,
) -> i32 {
    let Some(entry_name) = c_str(entry_name) else {
        return failed(ctx, &CompressError::invalid_text(), "ZipArchive.AddBytes");
    };
    let Some(data) = resolve_buffer(ctx, bytes_handle) else {
        return failed(ctx, &CompressError::missing_buffer(), "ZipArchive.AddBytes");
    };
    with_archive(ctx, handle, |archive| {
        match archive.add_bytes(entry_name, data, false) {
            Ok(()) => BN_COMPRESS_OK,
            Err(e) => failed(ctx, &e, "ZipArchive.AddBytes"),
        }
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            &CompressError::missing_archive(),
            "ZipArchive.AddBytes",
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_add_stored_bytes(
    ctx: *const bn_ctx,
    handle: u64,
    entry_name: *const c_char,
    bytes_handle: u64,
) -> i32 {
    let Some(entry_name) = c_str(entry_name) else {
        return failed(
            ctx,
            &CompressError::invalid_text(),
            "ZipArchive.AddStoredBytes",
        );
    };
    let Some(data) = resolve_buffer(ctx, bytes_handle) else {
        return failed(
            ctx,
            &CompressError::missing_buffer(),
            "ZipArchive.AddStoredBytes",
        );
    };
    with_archive(ctx, handle, |archive| {
        match archive.add_stored_bytes(entry_name, data) {
            Ok(()) => BN_COMPRESS_OK,
            Err(e) => failed(ctx, &e, "ZipArchive.AddStoredBytes"),
        }
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            &CompressError::missing_archive(),
            "ZipArchive.AddStoredBytes",
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_extract_all(
    ctx: *const bn_ctx,
    handle: u64,
    destination_dir: *const c_char,
) -> i32 {
    let Some(destination_dir) = c_str(destination_dir) else {
        return failed(ctx, &CompressError::invalid_text(), "ZipArchive.ExtractAll");
    };
    with_archive(ctx, handle, |archive| {
        match archive.extract_all(destination_dir, &CompiledPolicy) {
            Ok(()) => BN_COMPRESS_OK,
            Err(e) => failed(ctx, &e, "ZipArchive.ExtractAll"),
        }
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            &CompressError::missing_archive(),
            "ZipArchive.ExtractAll",
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_extract_file(
    ctx: *const bn_ctx,
    handle: u64,
    entry_name: *const c_char,
    disk_path: *const c_char,
) -> i32 {
    let Some(entry_name) = c_str(entry_name) else {
        return failed(
            ctx,
            &CompressError::invalid_text(),
            "ZipArchive.ExtractFile",
        );
    };
    let Some(disk_path) = c_str(disk_path) else {
        return failed(
            ctx,
            &CompressError::invalid_text(),
            "ZipArchive.ExtractFile",
        );
    };
    with_archive(ctx, handle, |archive| {
        match archive.extract_file(entry_name, disk_path, &CompiledPolicy) {
            Ok(()) => BN_COMPRESS_OK,
            Err(e) => failed(ctx, &e, "ZipArchive.ExtractFile"),
        }
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            &CompressError::missing_archive(),
            "ZipArchive.ExtractFile",
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_extract_text(
    ctx: *const bn_ctx,
    handle: u64,
    entry_name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(entry_name) = c_str(entry_name) else {
        return failed(
            ctx,
            &CompressError::invalid_text(),
            "ZipArchive.ExtractText",
        );
    };
    with_archive(ctx, handle, |archive| {
        match archive.extract_text(entry_name) {
            Ok(text) => {
                // SAFETY: pointer checked non-null.
                unsafe { *out = c_string(&text) };
                BN_COMPRESS_OK
            }
            Err(e) => failed(ctx, &e, "ZipArchive.ExtractText"),
        }
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            &CompressError::missing_archive(),
            "ZipArchive.ExtractText",
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_extract_bytes(
    ctx: *const bn_ctx,
    handle: u64,
    entry_name: *const c_char,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Some(entry_name) = c_str(entry_name) else {
        return failed(
            ctx,
            &CompressError::invalid_text(),
            "ZipArchive.ExtractBytes",
        );
    };
    with_archive(ctx, handle, |archive| {
        match archive.extract_bytes(entry_name) {
            Ok(bytes) => {
                let bytes_handle = store_buffer(ctx, bytes);
                if bytes_handle == 0 {
                    return failed(
                        ctx,
                        &CompressError::missing_buffer(),
                        "ZipArchive.ExtractBytes",
                    );
                }
                // SAFETY: pointer checked non-null.
                unsafe { *out = bytes_handle };
                BN_COMPRESS_OK
            }
            Err(e) => failed(ctx, &e, "ZipArchive.ExtractBytes"),
        }
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            &CompressError::missing_archive(),
            "ZipArchive.ExtractBytes",
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_entry_count(ctx: *const bn_ctx, handle: u64) -> i64 {
    with_archive(ctx, handle, |archive| {
        archive
            .entry_count()
            .ok()
            .and_then(|count| i64::try_from(count).ok())
            .unwrap_or(-1)
    })
    .unwrap_or(-1)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_entry_name(
    ctx: *const bn_ctx,
    handle: u64,
    index: i64,
    out: *mut *mut c_char,
) -> i32 {
    if out.is_null() {
        return BN_COMPRESS_INVALID_ARGUMENT;
    }
    let Ok(index) = usize::try_from(index) else {
        return failed(ctx, &CompressError::invalid_index(), "ZipArchive.EntryName");
    };
    with_archive(ctx, handle, |archive| match archive.entry_name(index) {
        Ok(name) => {
            // SAFETY: pointer checked non-null.
            unsafe { *out = c_string(&name) };
            BN_COMPRESS_OK
        }
        Err(e) => failed(ctx, &e, "ZipArchive.EntryName"),
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            &CompressError::missing_archive(),
            "ZipArchive.EntryName",
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_zip_close(ctx: *const bn_ctx, handle: u64) -> i32 {
    with_archive(ctx, handle, |archive| match archive.close() {
        Ok(()) => BN_COMPRESS_OK,
        Err(e) => failed(ctx, &e, "ZipArchive.Close"),
    })
    .unwrap_or(BN_COMPRESS_OK)
}
