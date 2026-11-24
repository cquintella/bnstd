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

use std::ffi::{CStr, c_char, c_void};
use std::sync::Mutex;

use bn_abi::bn_ctx;
use bn_core_data::{
    DATAFRAME_ARC_CLASS, DataFrameColumn, DataFrameResource, StoredValue, destroy_dataframe,
};
use bn_core_sqlite::{ConnectionState, OpenMode, SqliteFailure, SqliteQueryResult, SqliteValue};
use bn_rt::FsEntryPolicy as _;

use crate::sqlite_error::SqliteReport as _;

/// The operation a failed query names in its error report.
const QUERY_OPERATION: &str = "BNSqlite.Connection.Query";

const SQLITE_ARC_CLASS: &CStr = c"BNSqlite.Connection";

/// Destructor registered with the core ARC for `BNSqlite.Connection` payloads.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(state))` in `register_connection`.
        drop(unsafe { Box::from_raw(payload.cast::<ConnectionState>()) });
    }
}

fn register_connection(ctx: *const bn_ctx, state: ConnectionState) -> u64 {
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return 0;
    }
    let payload = Box::into_raw(Box::new(state)).cast::<c_void>();
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_register = unsafe { (*host).arc_register };
    let id = arc_register(
        host_context,
        SQLITE_ARC_CLASS.as_ptr(),
        payload,
        Some(bn_rt_sqlite_destroy),
    );
    if id == 0 {
        // SAFETY: `payload` was just allocated and not registered.
        drop(unsafe { Box::from_raw(payload.cast::<ConnectionState>()) });
    }
    id
}

fn resolve_connection<'a>(
    ctx: *const bn_ctx,
    handle: u64,
) -> Result<&'a ConnectionState, SqliteFailure> {
    if ctx.is_null() || handle == 0 {
        return Err(SqliteFailure::Closed);
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return Err(SqliteFailure::Closed);
    }
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_resolve = unsafe { (*host).arc_resolve };
    let ptr = arc_resolve(host_context, handle, SQLITE_ARC_CLASS.as_ptr());
    if ptr.is_null() {
        Err(SqliteFailure::Closed)
    } else {
        // SAFETY: `ptr` was registered for `ConnectionState` under `SQLITE_ARC_CLASS`.
        Ok(unsafe { &*ptr.cast::<ConnectionState>() })
    }
}

fn input_string(pointer: *const c_char) -> Option<String> {
    // Path and SQL arrive as STRING values. The header length keeps an
    // interior NUL, which `bn_core_sqlite` rejects.
    bn_rt::string::string_text(pointer)
}

fn open_connection(path_str: &str, mode: OpenMode) -> Result<ConnectionState, SqliteFailure> {
    bn_core_sqlite::open_connection(path_str, mode, |canonical_path, write_required| {
        if bn_rt::policy::allows_path(canonical_path, write_required) {
            Ok(())
        } else {
            let reason = bn_rt::policy::with_fs(|p| p.denial_reason(write_required));
            Err(reason.to_string())
        }
    })
}

fn open_and_register(
    ctx: *const bn_ctx,
    path: *const c_char,
    out_handle: *mut u64,
    mode: OpenMode,
    operation: &str,
) -> i32 {
    let Some(path_str) = input_string(path) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 path string".into())
            .report(ctx, operation);
    };
    if out_handle.is_null() {
        return SqliteFailure::Misuse("null out_handle pointer".into()).report(ctx, operation);
    }

    match open_connection(&path_str, mode) {
        Ok(state) => {
            let handle = register_connection(ctx, state);
            if handle == 0 {
                return SqliteFailure::Misuse("failed to register connection handle".into())
                    .report(ctx, operation);
            }
            // SAFETY: out_handle pointer checked non-null above.
            unsafe { *out_handle = handle };
            0
        }
        Err(failure) => failure.report(ctx, operation),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_open(
    ctx: *const bn_ctx,
    path: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    open_and_register(
        ctx,
        path,
        out_handle,
        OpenMode::CreateOrReadWrite,
        "BNSqlite.Open",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_open_read_only(
    ctx: *const bn_ctx,
    path: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    open_and_register(
        ctx,
        path,
        out_handle,
        OpenMode::ReadOnly,
        "BNSqlite.OpenReadOnly",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_open_existing(
    ctx: *const bn_ctx,
    path: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    open_and_register(
        ctx,
        path,
        out_handle,
        OpenMode::ExistingReadWrite,
        "BNSqlite.OpenExisting",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_close(ctx: *const bn_ctx, handle: u64) -> i32 {
    if handle == 0 {
        return 0;
    }
    let outcome = resolve_connection(ctx, handle).and_then(bn_core_sqlite::close);
    match outcome {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Close"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_exec(ctx: *const bn_ctx, handle: u64, sql: *const c_char) -> i32 {
    let Some(sql_str) = input_string(sql) else {
        return SqliteFailure::Misuse("invalid null or non-UTF8 SQL string".into())
            .report(ctx, "BNSqlite.Connection.Exec");
    };

    match resolve_connection(ctx, handle).and_then(|state| bn_core_sqlite::exec(state, &sql_str)) {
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

    match resolve_connection(ctx, handle).and_then(|state| bn_core_sqlite::query(state, &sql_str)) {
        Ok(query_result) => match register_query_frame(ctx, query_result) {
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

fn stored_value(value: SqliteValue) -> StoredValue {
    match value {
        SqliteValue::Integer(integer) => StoredValue::Integer(integer),
        SqliteValue::Float(floating) => StoredValue::Float(floating),
        SqliteValue::Text(text) => StoredValue::String(text),
        SqliteValue::Blob(blob) => StoredValue::Bytes(blob),
        SqliteValue::Null => StoredValue::Null,
        SqliteValue::NotAvailable => StoredValue::NotAvailable,
    }
}

/// Constructs a `BNData.DataFrame` ARC object directly from `result`.
fn register_query_frame(ctx: *const bn_ctx, result: SqliteQueryResult) -> Result<u64, i32> {
    if ctx.is_null() {
        return Err(SqliteFailure::Misuse("null call context".into()).report(ctx, QUERY_OPERATION));
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return Err(SqliteFailure::Misuse("null host table".into()).report(ctx, QUERY_OPERATION));
    }
    let columns = result
        .columns
        .into_iter()
        .map(|column| DataFrameColumn {
            name: column.name,
            values: column.values.into_iter().map(stored_value).collect(),
        })
        .collect();
    let payload =
        Box::into_raw(Box::new(Mutex::new(DataFrameResource { columns }))).cast::<c_void>();
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_register = unsafe { (*host).arc_register };
    let handle = arc_register(
        host_context,
        DATAFRAME_ARC_CLASS.as_ptr(),
        payload,
        Some(destroy_dataframe),
    );
    if handle == 0 {
        destroy_dataframe(payload);
        return Err(
            SqliteFailure::Misuse("failed to register DataFrame handle".into())
                .report(ctx, QUERY_OPERATION),
        );
    }
    Ok(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_begin(ctx: *const bn_ctx, handle: u64) -> i32 {
    match resolve_connection(ctx, handle).and_then(bn_core_sqlite::begin) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Begin"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_commit(ctx: *const bn_ctx, handle: u64) -> i32 {
    match resolve_connection(ctx, handle).and_then(bn_core_sqlite::commit) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Commit"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_rollback(ctx: *const bn_ctx, handle: u64) -> i32 {
    match resolve_connection(ctx, handle).and_then(bn_core_sqlite::rollback) {
        Ok(()) => 0,
        Err(failure) => failure.report(ctx, "BNSqlite.Connection.Rollback"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_changes(ctx: *const bn_ctx, handle: u64) -> i64 {
    resolve_connection(ctx, handle)
        .and_then(bn_core_sqlite::changes)
        .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_sqlite_last_insert_rowid(ctx: *const bn_ctx, handle: u64) -> i64 {
    resolve_connection(ctx, handle)
        .and_then(bn_core_sqlite::last_insert_rowid)
        .unwrap_or(0)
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
