// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members that read a `STRING` make no value from one the host does
//! not vouch for: a `NULL` or foreign pointer, or bytes that are not UTF-8,
//! fail before any handle is registered; a valid text still makes one.

use std::ffi::{c_char, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use bn_provider_abi::abi_types::bn_host_v1;
use bn_provider_test::fake_host::{self, NOT_UTF8_TEXT, VALID_TEXT, host_string, with_ctx};

static SERIAL: Mutex<()> = Mutex::new(());
static REGISTERED: AtomicU64 = AtomicU64::new(0);
const HANDLE: u64 = 7;

extern "C" fn arc_register(
    _: *mut c_void,
    _: *const c_char,
    _: *mut c_void,
    _: Option<extern "C" fn(*mut c_void)>,
) -> u64 {
    REGISTERED.fetch_add(1, Ordering::SeqCst);
    HANDLE
}

type TextMember =
    extern "C" fn(*const bn_provider_abi::abi_types::bn_ctx, *const c_char, *mut u64) -> i32;

#[test]
fn text_members_register_nothing_for_text_the_host_does_not_vouch_for() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let host = bn_host_v1 {
        arc_register,
        ..fake_host::table_with_fixture_strings()
    };
    let foreign = b"not a bn string\0";
    let members: [(&str, TextMember); 3] = [
        ("FromText", bn_crypto::bn_crypto_from_text),
        ("SecretFromText", bn_crypto::bn_crypto_secret_from_text),
        ("FromHex", bn_crypto::bn_crypto_from_hex),
    ];
    with_ctx(&host, |ctx| {
        for (name, member) in members {
            for (label, text) in [
                ("null", std::ptr::null()),
                ("foreign", foreign.as_ptr().cast()),
                ("not utf-8", host_string(&NOT_UTF8_TEXT)),
            ] {
                REGISTERED.store(0, Ordering::SeqCst);
                let mut out = 0_u64;
                assert_ne!(member(ctx, text, &raw mut out), 0, "{name} {label}");
                assert_eq!(out, 0, "{name} {label}: no handle");
                assert_eq!(REGISTERED.load(Ordering::SeqCst), 0, "{name} {label}");
            }
        }
        // "abc" is a valid text but not hex: only the text members make a value.
        for (name, member, makes) in [
            ("FromText", members[0].1, true),
            ("SecretFromText", members[1].1, true),
            ("FromHex", members[2].1, false),
        ] {
            REGISTERED.store(0, Ordering::SeqCst);
            let mut out = 0_u64;
            let status = member(ctx, host_string(&VALID_TEXT), &raw mut out);
            assert_eq!(status == 0, makes, "{name}");
            assert_eq!(out == HANDLE, makes, "{name}");
            assert_eq!(
                REGISTERED.load(Ordering::SeqCst),
                u64::from(makes),
                "{name}"
            );
        }
    });
}
