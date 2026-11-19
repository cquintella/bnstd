// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Stable C ABI and runtime adapter for `BNSqlite` database operations.
#![allow(unsafe_code)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::missing_panics_doc)]
#![allow(clippy::must_use_candidate)]
#![allow(clippy::borrow_as_ptr)]

use std::ffi::{CString, c_char};

use bn_abi::bn_ctx;

use bn_core_sqlite::{OpenMode, SqliteFailure, SqliteQueryResult, SqliteValue};
use bn_rt::FsEntryPolicy as _;

use crate::sqlite_error::SqliteReport as _;
use bn_core_data::abi::{
    BNDataFrameColumnView, BNDataFrameHandle, BNValue, BNValueBytes, BNValueKind, BNValuePayload,
};

/// The operation a failed query names in its error report.
const QUERY_OPERATION: &str = "BNSqlite.Connection.Query";

fn input_string(pointer: *const c_char) -> Option<String> {
    // Path and SQL arrive as STRING values. The header length keeps an
    // interior NUL, which `bn_core_sqlite` rejects.
    bn_rt::string::string_text(pointer)
}

fn open_connection(path_str: &str, mode: OpenMode) -> Result<u64, SqliteFailure> {
    bn_core_sqlite::open_connection(path_str, mode, |canonical_path, write_required| {
        if bn_rt::policy::allows_path(canonical_path, write_required) {
            Ok(())
        } else {
            let reason = bn_rt::policy::with_fs(|p| p.denial_reason(write_required));
            Err(reason.to_string())
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_open(
    ctx: *const bn_ctx,
    path: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    let Some(path_str) = input_string(path) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 path string".into())
            .report(ctx, "BNSqlite.Open");
    };
    if out_handle.is_null() {
        return SqliteFailure::Misuse("null out_handle pointer".into())
            .report(ctx, "BNSqlite.Open");
    }

    match open_connection(&path_str, OpenMode::CreateOrReadWrite) {
        Ok(handle) => {
            // SAFETY: out_handle pointer checked non-null above.
            unsafe { *out_handle = handle };
            0
        }
        Err(failure) => failure.report(ctx, "BNSqlite.Open"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_open_read_only(
    ctx: *const bn_ctx,
    path: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    let Some(path_str) = input_string(path) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 path string".into())
            .report(ctx, "BNSqlite.OpenReadOnly");
    };
    if out_handle.is_null() {
        return SqliteFailure::Misuse("null out_handle pointer".into())
            .report(ctx, "BNSqlite.OpenReadOnly");
    }

    match open_connection(&path_str, OpenMode::ReadOnly) {
        Ok(handle) => {
            // SAFETY: out_handle pointer checked non-null above.
            unsafe { *out_handle = handle };
            0
        }
        Err(failure) => failure.report(ctx, "BNSqlite.OpenReadOnly"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_open_existing(
    ctx: *const bn_ctx,
    path: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    let Some(path_str) = input_string(path) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 path string".into())
            .report(ctx, "BNSqlite.OpenExisting");
    };
    if out_handle.is_null() {
        return SqliteFailure::Misuse("null out_handle pointer".into())
            .report(ctx, "BNSqlite.OpenExisting");
    }

    match open_connection(&path_str, OpenMode::ExistingReadWrite) {
        Ok(handle) => {
            // SAFETY: out_handle pointer checked non-null above.
            unsafe { *out_handle = handle };
            0
        }
        Err(failure) => failure.report(ctx, "BNSqlite.OpenExisting"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_retain(ctx: *const bn_ctx, handle: u64) -> i32 {
    if handle == 0 {
        return 0;
    }
    if bn_core_sqlite::retain(handle) {
        0
    } else {
        SqliteFailure::Closed.report(
            ctx,
            bn_core_sqlite::catalog::text("msg.bnsqlite_connection_retain"),
        )
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_close(ctx: *const bn_ctx, handle: u64) -> i32 {
    if handle == 0 {
        return 0;
    }
    match bn_core_sqlite::close(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Close"),
    }
}

/// The end of one binding of a connection (the handle's release hook).
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_release(ctx: *const bn_ctx, handle: u64) -> i32 {
    match bn_core_sqlite::release(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Release"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_exec(ctx: *const bn_ctx, handle: u64, sql: *const c_char) -> i32 {
    let Some(sql_str) = input_string(sql) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 SQL string".into())
            .report(ctx, "BNSqlite.Connection.Exec");
    };

    match bn_core_sqlite::exec(handle, &sql_str) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Exec"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_query(
    ctx: *const bn_ctx,
    handle: u64,
    sql: *const c_char,
    out_frame: *mut u64,
) -> i32 {
    let Some(sql_str) = input_string(sql) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 SQL string".into())
            .report(ctx, QUERY_OPERATION);
    };
    if out_frame.is_null() {
        return SqliteFailure::Misuse("null out_frame pointer".into()).report(ctx, QUERY_OPERATION);
    }

    match bn_core_sqlite::query(handle, &sql_str) {
        Ok(query_result) => match hand_to_bndata(ctx, &query_result) {
            Ok(frame_handle) => {
                // SAFETY: out_frame checked non-null above.
                unsafe { *out_frame = frame_handle };
                0
            }
            Err(status) => status,
        },
        Err(failure) => failure.report(ctx, QUERY_OPERATION),
    }
}

unsafe extern "C" {
    /// `BNData`'s exported constructor. A frame lives in `BNData`'s one
    /// registry; this archive carries no copy of it, so the frame a query
    /// returns is the frame every `BNData` member sees.
    fn bn_rt_dataframe_create(
        columns: *const BNDataFrameColumnView,
        column_count: u32,
        out_frame: *mut BNDataFrameHandle,
    ) -> i32;
}

/// A length as the C ABI carries it.
fn abi_length(ctx: *const bn_ctx, length: usize) -> Result<u32, i32> {
    u32::try_from(length).map_err(|_| {
        SqliteFailure::LimitExceeded(bn_core_sqlite::catalog::fill(
            "msg.query_length_too_large",
            &[("length", &length)],
        ))
        .report(ctx, QUERY_OPERATION)
    })
}

/// One cell as `BNData` reads it; text and blob bytes stay borrowed from the
/// query result.
fn abi_value(ctx: *const bn_ctx, value: &SqliteValue) -> Result<BNValue, i32> {
    let bytes = |data: &[u8]| -> Result<BNValuePayload, i32> {
        Ok(BNValuePayload {
            bytes: BNValueBytes {
                data: data.as_ptr(),
                length: abi_length(ctx, data.len())?,
            },
        })
    };
    let (kind, payload) = match value {
        SqliteValue::Integer(integer) => {
            (BNValueKind::Integer, BNValuePayload { integer: *integer })
        }
        SqliteValue::Float(floating) => (
            BNValueKind::Float,
            BNValuePayload {
                floating: *floating,
            },
        ),
        SqliteValue::Text(text) => (BNValueKind::String, bytes(text)?),
        SqliteValue::Blob(blob) => (BNValueKind::Bytes, bytes(blob)?),
        SqliteValue::Null => (BNValueKind::Null, BNValuePayload { integer: 0 }),
        SqliteValue::NotAvailable => (BNValueKind::NotAvailable, BNValuePayload { integer: 0 }),
    };
    Ok(BNValue {
        kind,
        flags: 0,
        payload,
    })
}

/// Hands the result to `BNData`, which copies it into a new frame.
fn hand_to_bndata(
    ctx: *const bn_ctx,
    result: &SqliteQueryResult,
) -> Result<BNDataFrameHandle, i32> {
    let names = result
        .columns
        .iter()
        .map(|column| CString::new(column.name.as_str()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|failure| {
            SqliteFailure::Misuse(failure.to_string()).report(ctx, QUERY_OPERATION)
        })?;
    let cells = result
        .columns
        .iter()
        .map(|column| {
            column
                .values
                .iter()
                .map(|value| abi_value(ctx, value))
                .collect()
        })
        .collect::<Result<Vec<Vec<BNValue>>, i32>>()?;
    let views = names
        .iter()
        .zip(&cells)
        .map(|(name, values)| {
            Ok(BNDataFrameColumnView {
                name: name.as_ptr(),
                values: values.as_ptr(),
                length: abi_length(ctx, values.len())?,
            })
        })
        .collect::<Result<Vec<_>, i32>>()?;
    let mut frame: BNDataFrameHandle = 0;
    // SAFETY: `views`, `names`, `cells` and the bytes of `result` they borrow
    // outlive the call, which copies them; `frame` is a writable slot.
    let status = unsafe {
        bn_rt_dataframe_create(
            views.as_ptr(),
            abi_length(ctx, views.len())?,
            &raw mut frame,
        )
    };
    if status == 0 {
        Ok(frame)
    } else {
        // `BNData` recorded the report on this thread (its C ABI between
        // libraries carries no context); it moves to this call's context.
        let (code, operation, message, cause) = bn_rt::take_error_report();
        Err(bn_abi::report_failure(
            ctx, code, &operation, &message, &cause,
        ))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_begin(ctx: *const bn_ctx, handle: u64) -> i32 {
    match bn_core_sqlite::begin(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Begin"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_commit(ctx: *const bn_ctx, handle: u64) -> i32 {
    match bn_core_sqlite::commit(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Commit"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_rollback(ctx: *const bn_ctx, handle: u64) -> i32 {
    match bn_core_sqlite::rollback(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Rollback"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_changes(_ctx: *const bn_ctx, handle: u64) -> i64 {
    bn_core_sqlite::changes(handle).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_last_insert_rowid(_ctx: *const bn_ctx, handle: u64) -> i64 {
    bn_core_sqlite::last_insert_rowid(handle).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The context a compiled program passes.
    fn ctx() -> *const bn_abi::bn_ctx {
        bn_rt::bn_abi_program_context()
    }

    #[test]
    fn sqlite_abi_rejects_null_and_invalid_utf8_boundaries() {
        let mut handle = 999u64;
        assert_ne!(
            bn_rt_sqlite_open(ctx(), std::ptr::null(), &raw mut handle),
            0
        );
        assert_ne!(
            bn_rt_sqlite_open_read_only(ctx(), std::ptr::null(), &raw mut handle),
            0
        );
        assert_ne!(
            bn_rt_sqlite_open_existing(ctx(), std::ptr::null(), &raw mut handle),
            0
        );

        let bad_utf8 = [0xFFu8, 0x00u8];
        assert_ne!(
            bn_rt_sqlite_open(ctx(), bad_utf8.as_ptr().cast(), &raw mut handle),
            0
        );
        assert_ne!(
            bn_rt_sqlite_query(ctx(), 1, std::ptr::null(), std::ptr::null_mut()),
            0
        );
        assert_ne!(
            bn_rt_sqlite_query(ctx(), 1, bad_utf8.as_ptr().cast(), std::ptr::null_mut()),
            0
        );
    }
}
