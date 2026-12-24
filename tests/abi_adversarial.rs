// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Adversarial C ABI boundary tests of the native libraries over the real
//! host table: a null text, an unknown handle, a released handle and a handle
//! of another library return a failure status and leave the out-slot empty.
//! Callbacks that call back into a library run as programs in `web_execute`.

#![allow(unsafe_code)]

use bn_provider_abi::abi_types::bn_ctx;
use std::ffi::c_char;

const UNKNOWN_HANDLE: u64 = u64::MAX;
const EMPTY: u64 = 0;

/// The program context the core hands to a library. Providers declare their
/// own view of the same C record and check its version and size on each call.
fn ctx() -> *const bn_ctx {
    bn_rt::bn_abi_program_context().cast()
}

fn release_handle(handle: u64) -> i32 {
    // SAFETY: the program context and its host table live as long as the process.
    let (host, host_context) = unsafe { ((*ctx()).host, (*ctx()).host_context) };
    // SAFETY: as above.
    let arc_release = unsafe { (*host).arc_release };
    arc_release(host_context, handle)
}

/// Calls `make` with a host `STRING` and an out-slot, and returns the handle.
fn made_from_text(make: extern "C" fn(*const bn_ctx, *const c_char, *mut u64) -> i32) -> u64 {
    let text = bn_rt::string::c_string_from_bytes(b"adversarial");
    let mut handle = EMPTY;
    let status = make(ctx(), text, &raw mut handle);
    bn_rt::string::bn_rt_str_release(text);
    assert_eq!(status, bn_abi::BN_OK);
    assert_ne!(handle, EMPTY);
    handle
}

/// Asserts that a call with a hostile argument fails and yields no handle.
fn refuses(name: &str, call: impl FnOnce(*mut u64) -> i32) {
    let mut handle = EMPTY;
    assert_ne!(call(&raw mut handle), bn_abi::BN_OK, "{name}: accepted");
    assert_eq!(handle, EMPTY, "{name}: wrote a handle on failure");
}

#[test]
fn null_texts_and_out_of_range_values_yield_no_handle() {
    let null = std::ptr::null();
    refuses("BNCrypto secret", |out| {
        bn_crypto::bn_crypto_secret_from_text(ctx(), null, out)
    });
    refuses("BNCompress text", |out| {
        bn_compress::bn_compress_from_text(ctx(), null, out)
    });
    refuses("BNCompress archive", |out| {
        bn_compress::bn_compress_native_zip_open(ctx(), null, out)
    });
    refuses("BNSqlite path", |out| {
        bn_sqlite::bn_sqlite_open(ctx(), null, out)
    });
    refuses("BNFfi text", |out| {
        bn_ffi::bn_ffi_string_new(ctx(), null, out)
    });
    refuses("BNDispatch workers", |out| {
        bn_dispatch::bn_dispatch_queue_concurrent(ctx(), -1, out)
    });
}

/// Every library refuses `handle`, which names no live value of its own.
fn every_library_refuses(handle: u64) {
    let mut length = 0_i64;
    assert_ne!(
        bn_crypto::bn_crypto_bytes_length(ctx(), handle, &raw mut length),
        bn_abi::BN_OK
    );
    assert_ne!(
        bn_compress::bn_compress_bytes_length(ctx(), handle, &raw mut length),
        bn_abi::BN_OK
    );
    assert_eq!(length, 0);
    assert_ne!(
        bn_sqlite::bn_sqlite_connection_close(ctx(), handle),
        bn_abi::BN_OK
    );
    assert_ne!(
        bn_dispatch::bn_dispatch_queue_close(ctx(), handle, 0),
        bn_abi::BN_OK
    );
    assert_ne!(
        bn_ffi::bn_ffi_byte_array_read_from(ctx(), handle, handle),
        bn_abi::BN_OK
    );
    assert_ne!(bn_web::bn_web_server_stop(ctx(), handle, 0), bn_abi::BN_OK);
}

#[test]
fn unknown_released_and_foreign_handles_are_refused_by_every_library() {
    every_library_refuses(EMPTY);
    every_library_refuses(UNKNOWN_HANDLE);

    // Live, but a value of a class none of the calls above accept.
    let foreign = made_from_text(bn_crypto::bn_crypto_secret_from_text);
    every_library_refuses(foreign);

    assert_eq!(release_handle(foreign), bn_abi::BN_OK);
    every_library_refuses(foreign);
}

#[test]
fn a_second_release_fails_for_every_library() {
    let mut queue = EMPTY;
    assert_eq!(
        bn_dispatch::bn_dispatch_queue_concurrent(ctx(), 1, &raw mut queue),
        bn_abi::BN_OK
    );
    let mut connection = EMPTY;
    assert_eq!(
        bn_sqlite::bn_sqlite_connection_new(ctx(), &raw mut connection),
        bn_abi::BN_OK
    );
    let mut server = EMPTY;
    assert_eq!(
        bn_web::bn_web_server_create(ctx(), &raw mut server),
        bn_abi::BN_OK
    );
    let handles = [
        (
            "BNCrypto",
            made_from_text(bn_crypto::bn_crypto_secret_from_text),
        ),
        (
            "BNCompress",
            made_from_text(bn_compress::bn_compress_from_text),
        ),
        ("BNFfi", made_from_text(bn_ffi::bn_ffi_string_new)),
        ("BNWeb", server),
        ("BNDispatch", queue),
        ("BNSqlite", connection),
    ];
    for (name, handle) in handles {
        assert_ne!(handle, EMPTY, "{name}");
        assert_eq!(release_handle(handle), bn_abi::BN_OK, "{name}");
        assert_ne!(
            release_handle(handle),
            bn_abi::BN_OK,
            "{name}: released twice"
        );
        every_library_refuses(handle);
    }
}
