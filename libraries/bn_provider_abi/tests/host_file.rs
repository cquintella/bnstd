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
    BN_OK, HOST_ERR_ALREADY_EXISTS, HOST_ERR_BROKEN_PIPE, HOST_ERR_INVALID_INPUT,
    HOST_ERR_PERMISSION_DENIED, bn_host_v1,
};
use bn_provider_abi::host_file::{HostFileError, PrivateFile, ReadFile, authorize_path};
use bn_provider_test::fake_host::{self, with_ctx};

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

fn reset() {
    for counter in [&CREATED, &OPENED, &CLOSED, &DISCARDED, &WRITTEN] {
        counter.store(0, Ordering::SeqCst);
    }
    CREATE_STATUS.store(BN_OK, Ordering::SeqCst);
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

/// The `write` argument and the path `path_authorize` last received.
static AUTHORIZED: Mutex<Option<(String, i32)>> = Mutex::new(None);

/// Refuses `"denied.db"` and allows any other path.
extern "C" fn path_authorize(_: *mut c_void, path: *const c_char, write: i32) -> i32 {
    // SAFETY: the provider passes a NUL-terminated path for the call.
    let path = unsafe { std::ffi::CStr::from_ptr(path) }
        .to_string_lossy()
        .into_owned();
    let refused = path == "denied.db";
    if let Ok(mut last) = AUTHORIZED.lock() {
        *last = Some((path, write));
    }
    if refused {
        HOST_ERR_PERMISSION_DENIED
    } else {
        BN_OK
    }
}

fn table() -> bn_host_v1 {
    bn_host_v1 {
        file_write,
        file_close,
        file_open,
        file_read,
        file_create_private,
        file_discard,
        path_authorize,
        ..fake_host::table()
    }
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

#[test]
fn authorize_path_passes_the_path_and_access_and_returns_the_host_answer() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset();
    let host = table();
    let last = || AUTHORIZED.lock().ok().and_then(|last| last.clone());
    with_ctx(&host, |ctx| {
        assert_eq!(authorize_path(ctx, "app.db", false), Ok(()));
        assert_eq!(last(), Some(("app.db".to_string(), 0)));
        assert_eq!(authorize_path(ctx, "app.db-journal", true), Ok(()));
        assert_eq!(last(), Some(("app.db-journal".to_string(), 1)));
        assert_eq!(
            authorize_path(ctx, "denied.db", true),
            Err(HostFileError(HOST_ERR_PERMISSION_DENIED))
        );
        // A path the host cannot receive never reaches it.
        assert_eq!(
            authorize_path(ctx, "bad\0path", false),
            Err(HostFileError(HOST_ERR_INVALID_INPUT))
        );
    });
    // Nothing is opened, created or held.
    for counter in [&CREATED, &OPENED, &CLOSED, &DISCARDED] {
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn a_table_without_path_authorize_refuses_every_path() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut host = table();
    host.size = u32::try_from(std::mem::offset_of!(bn_host_v1, path_authorize)).expect("size");
    with_ctx(&host, |ctx| {
        assert_eq!(
            authorize_path(ctx, "app.db", false),
            Err(HostFileError(HOST_ERR_INVALID_INPUT))
        );
    });
}
