// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A host table for provider tests: every slot refuses or does nothing, so a
//! test overrides only the slots it exercises (`bn_host_v1 { slot, ..table() }`).
//! A size that does not fit `u32` reads as `u32::MAX`, which the SDK refuses.

use std::ffi::{c_char, c_void};

use bn_provider_abi::abi_types::{
    BN_OK, BnCopyEndAction, HOST_ERR_INVALID_INPUT, bn_ctx, bn_host_v1, bn_report,
};

pub const ABI_VERSION: u32 = 0;

extern "C" fn allows(_: *mut c_void, _: *const c_char) -> i32 {
    BN_OK
}
extern "C" fn console_write(_: *mut c_void, _: *const u8, _: i64) -> i32 {
    BN_OK
}
extern "C" fn console_flush(_: *mut c_void) -> i32 {
    BN_OK
}
extern "C" fn file_open_append(_: *mut c_void, _: *const c_char, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn file_write(_: *mut c_void, _: u64, _: *const u8, _: i64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn file_close(_: *mut c_void, _: u64) -> i32 {
    BN_OK
}
extern "C" fn timestamp_ms(_: *mut c_void) -> i64 {
    0
}
extern "C" fn invoke(_: *mut c_void, _: u64, _: *const u64, _: i64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn arc_register(
    _: *mut c_void,
    _: *const c_char,
    _: *mut c_void,
    _: Option<extern "C" fn(*mut c_void)>,
) -> u64 {
    0
}
extern "C" fn arc_resolve(_: *mut c_void, _: u64, _: *const c_char) -> *mut c_void {
    std::ptr::null_mut()
}
extern "C" fn arc_retain(_: *mut c_void, _: u64) -> i32 {
    -1
}
extern "C" fn arc_release(_: *mut c_void, _: u64) -> i32 {
    -1
}
extern "C" fn string_bytes(
    _: *mut c_void,
    _: *const c_char,
    _: *mut *const u8,
    _: *mut u64,
) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn string_new(_: *mut c_void, _: *const u8, _: i64, _: *mut *mut c_char) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn string_release(_: *mut c_void, _: *mut c_char) -> i32 {
    BN_OK
}
extern "C" fn file_open(_: *mut c_void, _: *const c_char, _: i32, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn file_read(_: *mut c_void, _: u64, _: *mut u8, _: i64, _: *mut i64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn file_create_private(_: *mut c_void, _: *const c_char, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn file_discard(_: *mut c_void, _: u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn path_authorize(_: *mut c_void, _: *const c_char, _: i32) -> i32 {
    BN_OK
}

extern "C" fn file_seek(_: *mut c_void, _: u64, _: i64, _: i32, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn dir_create_all(_: *mut c_void, _: *const c_char) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn file_create_staged(_: *mut c_void, _: *const c_char, _: i32, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn ffi_path(_: *mut c_void, _: u32, _: *mut *mut c_char) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn copy_at_end(_: *mut c_void, _: Option<BnCopyEndAction>, _: u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn program_directory(_: *mut c_void, _: *mut *mut c_char) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn socket_place(_: *mut c_void) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn no_region(_: *mut c_void, _: u32) -> u64 {
    0
}

/// A complete host table whose slots refuse.
#[must_use]
pub fn table() -> bn_host_v1 {
    bn_host_v1 {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_host_v1>()).unwrap_or(u32::MAX),
        allows,
        console_write,
        console_flush,
        file_open_append,
        file_write,
        file_close,
        timestamp_ms,
        invoke,
        arc_register,
        arc_resolve,
        arc_retain,
        arc_release,
        string_bytes,
        string_new,
        string_release,
        file_open,
        file_read,
        file_create_private,
        file_discard,
        path_authorize,
        file_seek,
        dir_create_all,
        file_create_staged,
        ffi_path,
        copy_at_end,
        program_directory,
        socket_reserve: socket_place,
        socket_release: socket_place,
        borrowed_region_id: no_region,
    }
}

/// Runs `body` with a context over `host` and an empty report.
pub fn with_ctx(host: &bn_host_v1, body: impl FnOnce(&bn_ctx)) {
    let mut report = bn_report {
        code: 0,
        operation: std::ptr::null_mut(),
        message: std::ptr::null_mut(),
        cause: std::ptr::null_mut(),
        domain: std::ptr::null_mut(),
    };
    let ctx = bn_ctx {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_ctx>()).unwrap_or(u32::MAX),
        host: std::ptr::from_ref(host),
        host_context: std::ptr::null_mut(),
        copy: std::ptr::null_mut(),
        report: &raw mut report,
    };
    body(&ctx);
}

/// A `STRING` the [`table_with_fixture_strings`] slot reads as `"abc"`.
pub static VALID_TEXT: [u8; 4] = *b"abc\0";
/// A `STRING` the [`table_with_fixture_strings`] slot reads as three bytes that are
/// not UTF-8, as a broken host would hand them out.
pub static NOT_UTF8_TEXT: [u8; 4] = [0xff, 0xfe, 0xfd, 0];

/// The `string_bytes` slot of [`table_with_fixture_strings`]: it knows [`VALID_TEXT`] and [`NOT_UTF8_TEXT`] and
/// refuses every other pointer, `NULL` included, as the host refuses a value
/// it did not make.
#[allow(unsafe_code, reason = "a host slot writes the caller's out slots")]
extern "C" fn fixture_string_bytes(
    _: *mut c_void,
    text: *const c_char,
    bytes: *mut *const u8,
    length: *mut u64,
) -> i32 {
    let known = [&VALID_TEXT, &NOT_UTF8_TEXT]
        .into_iter()
        .find(|candidate| std::ptr::eq(candidate.as_ptr().cast::<c_char>(), text));
    let Some(found) = known else {
        return HOST_ERR_INVALID_INPUT;
    };
    if bytes.is_null() || length.is_null() {
        return HOST_ERR_INVALID_INPUT;
    }
    // SAFETY: the out slot was checked non-null; the SDK passes its own.
    unsafe { bytes.write(found.as_ptr()) };
    // SAFETY: as above.
    unsafe { length.write(3) };
    BN_OK
}

/// [`table`] whose `string_bytes` slot reads [`VALID_TEXT`] and
/// [`NOT_UTF8_TEXT`] and refuses every other pointer.
#[must_use]
pub fn table_with_fixture_strings() -> bn_host_v1 {
    bn_host_v1 {
        string_bytes: fixture_string_bytes,
        ..table()
    }
}

/// `text` as the pointer a provider receives for it.
#[must_use]
pub fn host_string(text: &'static [u8; 4]) -> *const c_char {
    text.as_ptr().cast()
}
