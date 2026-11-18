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
pub extern "C" fn bn_rt_sqlite_open(path: *const c_char, out_handle: *mut u64) -> i32 {
    let Some(path_str) = input_string(path) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 path string".into())
            .report("BNSqlite.Open");
    };
    if out_handle.is_null() {
        return SqliteFailure::Misuse("null out_handle pointer".into()).report("BNSqlite.Open");
    }

    match open_connection(&path_str, OpenMode::CreateOrReadWrite) {
        Ok(handle) => {
            // SAFETY: out_handle pointer checked non-null above.
            unsafe { *out_handle = handle };
            0
        }
        Err(failure) => failure.report("BNSqlite.Open"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_open_read_only(path: *const c_char, out_handle: *mut u64) -> i32 {
    let Some(path_str) = input_string(path) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 path string".into())
            .report("BNSqlite.OpenReadOnly");
    };
    if out_handle.is_null() {
        return SqliteFailure::Misuse("null out_handle pointer".into())
            .report("BNSqlite.OpenReadOnly");
    }

    match open_connection(&path_str, OpenMode::ReadOnly) {
        Ok(handle) => {
            // SAFETY: out_handle pointer checked non-null above.
            unsafe { *out_handle = handle };
            0
        }
        Err(failure) => failure.report("BNSqlite.OpenReadOnly"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_open_existing(path: *const c_char, out_handle: *mut u64) -> i32 {
    let Some(path_str) = input_string(path) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 path string".into())
            .report("BNSqlite.OpenExisting");
    };
    if out_handle.is_null() {
        return SqliteFailure::Misuse("null out_handle pointer".into())
            .report("BNSqlite.OpenExisting");
    }

    match open_connection(&path_str, OpenMode::ExistingReadWrite) {
        Ok(handle) => {
            // SAFETY: out_handle pointer checked non-null above.
            unsafe { *out_handle = handle };
            0
        }
        Err(failure) => failure.report("BNSqlite.OpenExisting"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_retain(handle: u64) -> i32 {
    if handle == 0 {
        return 0;
    }
    if bn_core_sqlite::retain(handle) {
        0
    } else {
        SqliteFailure::Closed.report(bn_core_sqlite::catalog::text(
            "msg.bnsqlite_connection_retain",
        ))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_close(handle: u64) -> i32 {
    if handle == 0 {
        return 0;
    }
    match bn_core_sqlite::close(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report("BNSqlite.Connection.Close"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_exec(handle: u64, sql: *const c_char) -> i32 {
    let Some(sql_str) = input_string(sql) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 SQL string".into())
            .report("BNSqlite.Connection.Exec");
    };

    match bn_core_sqlite::exec(handle, &sql_str) {
        Ok(()) => 0,
        Err(failure) => failure.report("BNSqlite.Connection.Exec"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_query(handle: u64, sql: *const c_char, out_frame: *mut u64) -> i32 {
    let Some(sql_str) = input_string(sql) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 SQL string".into())
            .report(QUERY_OPERATION);
    };
    if out_frame.is_null() {
        return SqliteFailure::Misuse("null out_frame pointer".into()).report(QUERY_OPERATION);
    }

    match bn_core_sqlite::query(handle, &sql_str) {
        Ok(query_result) => match hand_to_bndata(&query_result) {
            Ok(frame_handle) => {
                // SAFETY: out_frame checked non-null above.
                unsafe { *out_frame = frame_handle };
                0
            }
            Err(status) => status,
        },
        Err(failure) => failure.report(QUERY_OPERATION),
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
    ) -> u32;
}

/// A length as the C ABI carries it.
fn abi_length(length: usize) -> Result<u32, i32> {
    u32::try_from(length).map_err(|_| {
        SqliteFailure::LimitExceeded(bn_core_sqlite::catalog::fill(
            "msg.query_length_too_large",
            &[("length", &length)],
        ))
        .report(QUERY_OPERATION)
    })
}

/// One cell as `BNData` reads it; text and blob bytes stay borrowed from the
/// query result.
fn abi_value(value: &SqliteValue) -> Result<BNValue, i32> {
    let bytes = |data: &[u8]| -> Result<BNValuePayload, i32> {
        Ok(BNValuePayload {
            bytes: BNValueBytes {
                data: data.as_ptr(),
                length: abi_length(data.len())?,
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
fn hand_to_bndata(result: &SqliteQueryResult) -> Result<BNDataFrameHandle, i32> {
    let names = result
        .columns
        .iter()
        .map(|column| CString::new(column.name.as_str()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|failure| SqliteFailure::Misuse(failure.to_string()).report(QUERY_OPERATION))?;
    let cells = result
        .columns
        .iter()
        .map(|column| column.values.iter().map(abi_value).collect())
        .collect::<Result<Vec<Vec<BNValue>>, i32>>()?;
    let views = names
        .iter()
        .zip(&cells)
        .map(|(name, values)| {
            Ok(BNDataFrameColumnView {
                name: name.as_ptr(),
                values: values.as_ptr(),
                length: abi_length(values.len())?,
            })
        })
        .collect::<Result<Vec<_>, i32>>()?;
    let mut frame: BNDataFrameHandle = 0;
    // SAFETY: `views`, `names`, `cells` and the bytes of `result` they borrow
    // outlive the call, which copies them; `frame` is a writable slot.
    let status =
        unsafe { bn_rt_dataframe_create(views.as_ptr(), abi_length(views.len())?, &raw mut frame) };
    if status == 0 {
        Ok(frame)
    } else {
        // `BNData` has already recorded the error report for this thread.
        Err(i32::try_from(status).unwrap_or(i32::MAX))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_begin(handle: u64) -> i32 {
    match bn_core_sqlite::begin(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report("BNSqlite.Connection.Begin"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_commit(handle: u64) -> i32 {
    match bn_core_sqlite::commit(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report("BNSqlite.Connection.Commit"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_rollback(handle: u64) -> i32 {
    match bn_core_sqlite::rollback(handle) {
        Ok(()) => 0,
        Err(failure) => failure.report("BNSqlite.Connection.Rollback"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_changes(handle: u64) -> i64 {
    bn_core_sqlite::changes(handle).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_last_insert_rowid(handle: u64) -> i64 {
    bn_core_sqlite::last_insert_rowid(handle).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_abi_rejects_null_and_invalid_utf8_boundaries() {
        let mut handle = 999u64;
        assert_ne!(bn_rt_sqlite_open(std::ptr::null(), &raw mut handle), 0);
        assert_ne!(
            bn_rt_sqlite_open_read_only(std::ptr::null(), &raw mut handle),
            0
        );
        assert_ne!(
            bn_rt_sqlite_open_existing(std::ptr::null(), &raw mut handle),
            0
        );

        let bad_utf8 = [0xFFu8, 0x00u8];
        assert_ne!(
            bn_rt_sqlite_open(bad_utf8.as_ptr().cast(), &raw mut handle),
            0
        );
        assert_ne!(
            bn_rt_sqlite_query(1, std::ptr::null(), std::ptr::null_mut()),
            0
        );
        assert_ne!(
            bn_rt_sqlite_query(1, bad_utf8.as_ptr().cast(), std::ptr::null_mut()),
            0
        );
    }
}
