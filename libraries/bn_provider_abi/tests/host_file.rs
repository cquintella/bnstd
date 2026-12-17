// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `host_file` against a recording host table: a private file is discarded
//! unless committed, a read file is closed, and a table without the slots
//! (an older host) fails closed without creating anything.

#![allow(
    unsafe_code,
    clippy::panic,
    clippy::expect_used,
    reason = "integration test building a C host table"
)]

use std::ffi::{c_char, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

use bn_provider_abi::abi_types::{
    BN_OK, HOST_ERR_ALREADY_EXISTS, HOST_ERR_BROKEN_PIPE, HOST_ERR_INVALID_INPUT, bn_ctx,
    bn_host_v1, bn_report,
};
use bn_provider_abi::host_file::{HostFileError, PrivateFile, ReadFile};

/// Serializes the tests: the recording host is process-wide.
static SERIAL: Mutex<()> = Mutex::new(());
static CREATED: AtomicU64 = AtomicU64::new(0);
static OPENED: AtomicU64 = AtomicU64::new(0);
static CLOSED: AtomicU64 = AtomicU64::new(0);
static DISCARDED: AtomicU64 = AtomicU64::new(0);
static WRITTEN: AtomicU64 = AtomicU64::new(0);
/// The status `file_create_private` returns next.
static CREATE_STATUS: AtomicI32 = AtomicI32::new(BN_OK);

const PRIVATE_HANDLE: u64 = 41;
const READ_HANDLE: u64 = 42;
const ABI_VERSION: u32 = 0;

fn reset() {
    for counter in [&CREATED, &OPENED, &CLOSED, &DISCARDED, &WRITTEN] {
        counter.store(0, Ordering::SeqCst);
    }
    CREATE_STATUS.store(BN_OK, Ordering::SeqCst);
}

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
extern "C" fn file_write(_: *mut c_void, file: u64, _: *const u8, length: i64) -> i32 {
    // A panic must not cross the C boundary: a wrong handle is a refusal.
    if file != PRIVATE_HANDLE {
        return HOST_ERR_BROKEN_PIPE;
    }
    WRITTEN.fetch_add(u64::try_from(length).unwrap_or(0), Ordering::SeqCst);
    BN_OK
}
extern "C" fn file_close(_: *mut c_void, _: u64) -> i32 {
    CLOSED.fetch_add(1, Ordering::SeqCst);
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
extern "C" fn file_open(_: *mut c_void, _: *const c_char, _: i32, out: *mut u64) -> i32 {
    OPENED.fetch_add(1, Ordering::SeqCst);
    // SAFETY: the provider passes its own out slot.
    unsafe { out.write(READ_HANDLE) };
    BN_OK
}
extern "C" fn file_read(_: *mut c_void, file: u64, _: *mut u8, _: i64, out: *mut i64) -> i32 {
    if file != READ_HANDLE {
        return HOST_ERR_BROKEN_PIPE;
    }
    // SAFETY: the provider passes its own out slot.
    unsafe { out.write(0) };
    BN_OK
}
extern "C" fn file_create_private(_: *mut c_void, _: *const c_char, out: *mut u64) -> i32 {
    let status = CREATE_STATUS.load(Ordering::SeqCst);
    if status != BN_OK {
        return status;
    }
    CREATED.fetch_add(1, Ordering::SeqCst);
    // SAFETY: the provider passes its own out slot.
    unsafe { out.write(PRIVATE_HANDLE) };
    BN_OK
}
extern "C" fn file_discard(_: *mut c_void, file: u64) -> i32 {
    // A panic must not cross the C boundary: a wrong handle is a refusal.
    if file != PRIVATE_HANDLE {
        return HOST_ERR_BROKEN_PIPE;
    }
    DISCARDED.fetch_add(1, Ordering::SeqCst);
    BN_OK
}

fn table() -> bn_host_v1 {
    bn_host_v1 {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_host_v1>()).expect("size"),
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
    }
}

fn with_ctx(host: &bn_host_v1, body: impl FnOnce(&bn_ctx)) {
    let mut report = bn_report {
        code: 0,
        operation: std::ptr::null_mut(),
        message: std::ptr::null_mut(),
        cause: std::ptr::null_mut(),
    };
    let ctx = bn_ctx {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_ctx>()).expect("size"),
        host: std::ptr::from_ref(host),
        host_context: std::ptr::null_mut(),
        copy: std::ptr::null_mut(),
        report: &raw mut report,
    };
    body(&ctx);
}

#[test]
fn a_private_file_dropped_without_commit_is_discarded() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset();
    let host = table();
    with_ctx(&host, |ctx| {
        let mut file = PrivateFile::create(ctx, "out.bin").expect("created");
        file.write_all(b"partial").expect("written");
        drop(file);
    });
    assert_eq!(CREATED.load(Ordering::SeqCst), 1);
    assert_eq!(WRITTEN.load(Ordering::SeqCst), 7);
    assert_eq!(DISCARDED.load(Ordering::SeqCst), 1);
    assert_eq!(CLOSED.load(Ordering::SeqCst), 0);
}

#[test]
fn a_committed_private_file_is_closed_and_kept() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset();
    let host = table();
    with_ctx(&host, |ctx| {
        let mut file = PrivateFile::create(ctx, "out.bin").expect("created");
        file.write_all(b"done").expect("written");
        file.commit().expect("committed");
    });
    assert_eq!(CLOSED.load(Ordering::SeqCst), 1);
    assert_eq!(DISCARDED.load(Ordering::SeqCst), 0);
}

#[test]
fn an_existing_path_is_refused_and_nothing_is_discarded() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset();
    CREATE_STATUS.store(HOST_ERR_ALREADY_EXISTS, Ordering::SeqCst);
    let host = table();
    with_ctx(&host, |ctx| {
        assert_eq!(
            PrivateFile::create(ctx, "taken.bin").map(drop),
            Err(HostFileError(HOST_ERR_ALREADY_EXISTS))
        );
        assert_eq!(
            PrivateFile::create(ctx, "nul\0inside").map(drop),
            Err(HostFileError(HOST_ERR_INVALID_INPUT))
        );
    });
    assert_eq!(DISCARDED.load(Ordering::SeqCst), 0);
}

#[test]
fn a_read_file_is_closed_when_dropped() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset();
    let host = table();
    with_ctx(&host, |ctx| {
        let mut file = ReadFile::open(ctx, "in.bin").expect("opened");
        let mut buffer = [0_u8; 8];
        assert_eq!(file.read(&mut buffer), Ok(0));
    });
    assert_eq!(OPENED.load(Ordering::SeqCst), 1);
    assert_eq!(CLOSED.load(Ordering::SeqCst), 1);
}

/// A host table that ends at `file_read` (a host before these slots) makes
/// `create` fail closed without calling anything.
#[test]
fn a_table_without_the_private_slots_fails_closed() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset();
    let mut host = table();
    host.size = u32::try_from(std::mem::offset_of!(bn_host_v1, file_create_private)).expect("size");
    with_ctx(&host, |ctx| {
        assert_eq!(
            PrivateFile::create(ctx, "out.bin").map(drop),
            Err(HostFileError(HOST_ERR_INVALID_INPUT))
        );
    });
    assert_eq!(CREATED.load(Ordering::SeqCst), 0);
}
