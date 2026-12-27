// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The report a failed call leaves in its context: an `Error` with owned texts,
//! kept per thread (it works the same in a static and in a shared library), or
//! a stop with static ones.

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::ptr;

use crate::abi_types::{BN_OK, BN_STOP, bn_ctx};

/// Maximum NUL-terminated report string length readable by `bn_abi::bounded_text`
/// (4095 UTF-8 payload bytes + 1 trailing NUL byte = 4096 bytes).
const MAX_REPORT_PAYLOAD_BYTES: usize = 4095;
const EMPTY_CSTR: &CStr = c"";

struct OwnedReport {
    domain: Option<CString>,
    operation: CString,
    message: CString,
    cause: CString,
}

thread_local! {
    /// Holds owned NUL-terminated strings referenced by `(*ctx).report` on this
    /// thread until the next call on the same thread. Both `bni` (`report_texts`)
    /// and `bnc` (`bn_abi_adopt_report`) copy the report strings immediately upon
    /// return before calling `bn_report_clear`.
    static LAST_REPORT: RefCell<Option<OwnedReport>> = const { RefCell::new(None) };
}

fn to_cstring_sanitized(text: &str) -> CString {
    let bounded = bn_core_string::bounded_utf8_prefix(text, MAX_REPORT_PAYLOAD_BYTES);
    if !bounded.as_bytes().contains(&0)
        && let Ok(cstr) = CString::new(bounded)
    {
        return cstr;
    }
    let clean: Vec<u8> = bounded
        .bytes()
        .map(|byte| if byte == 0 { b' ' } else { byte })
        .collect();
    CString::new(clean).unwrap_or_default()
}

/// Clears `(*ctx).report` and releases any previous thread-local report
/// allocation so neither stale errors nor large strings persist across calls.
#[allow(
    unsafe_code,
    reason = "C ABI: clears validated host-owned bn_report at call entry"
)]
pub fn clear_report(ctx: Option<&bn_ctx>) {
    if let Some(ctx_ref) = ctx {
        let report = ctx_ref.report;
        if !report.is_null() && report.is_aligned() {
            // SAFETY: `report` is non-null, aligned, and owned by the caller frame.
            let slot = unsafe { &mut *report };
            slot.code = BN_OK;
            slot.operation = ptr::null_mut();
            slot.message = ptr::null_mut();
            slot.cause = ptr::null_mut();
            slot.domain = ptr::null_mut();
        }
    }
    if LAST_REPORT
        .try_with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                *guard = None;
            }
        })
        .is_err()
    {
        // Thread-local storage is already tearing down; nothing left to clear.
    }
}

/// Records a failure of the library itself: its code and three texts. The host
/// supplies the domain.
#[must_use]
pub fn record_error(
    ctx: Option<&bn_ctx>,
    code: i32,
    operation: &str,
    message: &str,
    cause: &str,
) -> i32 {
    write_report(ctx, None, code, operation, message, cause)
}

/// Records an `Error` the library received and gives back unchanged, with the
/// domain it already has (`error.md`, "Canonical domains").
#[must_use]
pub fn record_forwarded_error(
    ctx: Option<&bn_ctx>,
    domain: &str,
    code: i32,
    operation: &str,
    message: &str,
    cause: &str,
) -> i32 {
    write_report(ctx, Some(domain), code, operation, message, cause)
}

/// Writes `(*ctx).report`, backed by this thread's [`LAST_REPORT`] storage.
/// Never panics, even during TLS teardown or reentrant borrow.
#[allow(
    unsafe_code,
    reason = "C ABI: writes thread-local CString pointers into validated host bn_report"
)]
fn write_report(
    ctx: Option<&bn_ctx>,
    domain: Option<&str>,
    code: i32,
    operation: &str,
    message: &str,
    cause: &str,
) -> i32 {
    if let Some(ctx_ref) = ctx {
        let report = ctx_ref.report;
        if !report.is_null() && report.is_aligned() {
            let owned = OwnedReport {
                domain: domain.map(to_cstring_sanitized),
                operation: to_cstring_sanitized(operation),
                message: to_cstring_sanitized(message),
                cause: to_cstring_sanitized(cause),
            };
            if LAST_REPORT
                .try_with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        let stored = guard.insert(owned);
                        // SAFETY: `report` is non-null, aligned, and owned by the caller frame.
                        let slot = unsafe { &mut *report };
                        slot.code = code;
                        slot.operation = stored.operation.as_ptr().cast_mut();
                        slot.message = stored.message.as_ptr().cast_mut();
                        slot.cause = stored.cause.as_ptr().cast_mut();
                        slot.domain = stored
                            .domain
                            .as_ref()
                            .map_or(ptr::null_mut(), |domain| domain.as_ptr().cast_mut());
                    }
                })
                .is_err()
            {
                // Thread-local storage is unavailable during thread teardown.
            }
        }
    }
    code
}

/// Records a `BN_STOP` diagnostic directly in `(*ctx).report` using static C
/// string pointers so both `staticlib` and `cdylib` work without cross-binary
/// report tables or memory leaks.
#[allow(
    unsafe_code,
    reason = "C ABI: validates bn_ctx and bn_report before writing static diagnostic pointers"
)]
#[must_use]
pub fn record_stop(ctx: Option<&bn_ctx>, diag_code: &'static CStr) -> i32 {
    if let Some(ctx_ref) = ctx {
        let report = ctx_ref.report;
        if !report.is_null() && report.is_aligned() {
            // SAFETY: `report` is non-null, aligned, and owned by the host caller frame.
            let slot = unsafe { &mut *report };
            slot.code = BN_STOP;
            slot.operation = EMPTY_CSTR.as_ptr().cast_mut();
            slot.message = diag_code.as_ptr().cast_mut();
            slot.cause = EMPTY_CSTR.as_ptr().cast_mut();
            slot.domain = ptr::null_mut();
        }
    }
    BN_STOP
}
