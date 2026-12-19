// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNSqlite.binding` exports: one C function per native member of
//! `BNSqlite.bn`, each a thin crossing into `bn_core_sqlite`.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own the argument and out-slot pointers"
)]

use std::ffi::c_char;
use std::path::Path;
use std::sync::Arc;

use bn_core_sqlite::{
    Cells, ConnectionState, OpenMode, PreparedStatement, QueryRows, Value, begin, changes, close,
    commit, exec, last_insert_rowid, open_connection, query, rollback,
};
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::host::{Outcome, export_status, export_with};
use bn_provider_abi::host_file::authorize_path;

use crate::handles::{ConnectionValue, RowsValue, StatementValue, connection, publish, with};
use crate::outcome::{Done, Fail, context, count, host_text, index, text};

/// The value an out-slot holds until the member writes its result.
trait Initial: Copy {
    const INITIAL: Self;
}

impl Initial for u64 {
    const INITIAL: Self = 0;
}

impl Initial for i64 {
    const INITIAL: Self = 0;
}

impl Initial for i32 {
    const INITIAL: Self = 0;
}

impl Initial for f64 {
    const INITIAL: Self = 0.0;
}

impl Initial for *mut c_char {
    const INITIAL: Self = std::ptr::null_mut();
}

/// One `T OR Error` export of `$operation` whose value travels through `out`.
macro_rules! member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, $operation:literal, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty,)* out: *mut $out) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<$out> {
                let run = || -> Done<$out> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|fail| fail.report(ctx_ref, $operation))
            };
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { export_with(ctx, out, <$out as Initial>::INITIAL, body) }
        }
    };
}

/// One export with a `stop` record whose value travels through `out`.
macro_rules! stop_member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty,)* out: *mut $out) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<$out> {
                let run = || -> Done<$out> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|fail| fail.stop(ctx_ref))
            };
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { export_with(ctx, out, <$out as Initial>::INITIAL, body) }
        }
    };
}

/// One `VOID OR Error` export of `$operation`.
macro_rules! void_member {
    ($export:ident($($arg:ident: $ty:ty),*), $operation:literal, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty),*) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<()> {
                let run = || -> Done<()> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|fail| fail.report(ctx_ref, $operation))
            };
            // SAFETY: the host passes a readable context for this call.
            unsafe { export_status(ctx, body) }
        }
    };
}

// --- Opening ------------------------------------------------------------------

/// The host file policy as `open_connection` asks it: `path_authorize` for
/// one resolved path; a path that is not UTF-8, or any refusal, denies.
fn host_policy(ctx: &bn_ctx) -> impl Fn(&Path, bool) -> Result<(), String> + '_ {
    move |path, write| {
        let refused = || {
            let key = if write {
                "error.policy_refused_write"
            } else {
                "error.policy_refused_read"
            };
            bn_core_sqlite::catalog::fill(key, &[("path", &path.display())])
        };
        let path_text = path.to_str().ok_or_else(refused)?;
        authorize_path(ctx, path_text, write).map_err(|_| refused())
    }
}

fn open(ctx: &bn_ctx, path: *const c_char, mode: OpenMode) -> Done<u64> {
    let path = text(ctx, path)?;
    let state = open_connection(path, mode, host_policy(ctx))?;
    publish(ctx, ConnectionValue(Arc::new(state)))
}

member!(bn_sqlite_open(path: *const c_char) -> u64, "BNSqlite.Open", |ctx| {
    open(ctx, path, OpenMode::CreateOrReadWrite)
});

member!(bn_sqlite_open_read_only(path: *const c_char) -> u64, "BNSqlite.OpenReadOnly", |ctx| {
    open(ctx, path, OpenMode::ReadOnly)
});

member!(bn_sqlite_open_existing(path: *const c_char) -> u64, "BNSqlite.OpenExisting", |ctx| {
    open(ctx, path, OpenMode::ExistingReadWrite)
});

// --- Connection ---------------------------------------------------------------

stop_member!(bn_sqlite_connection_new() -> u64, |ctx| {
    publish(ctx, ConnectionValue(Arc::new(ConnectionState::closed())))
});

void_member!(
    bn_sqlite_connection_exec(handle: u64, sql: *const c_char),
    "BNSqlite.Connection.Exec",
    |ctx| Ok(exec(&*connection(ctx, handle)?, text(ctx, sql)?)?)
);

member!(
    bn_sqlite_native_query(handle: u64, sql: *const c_char) -> u64,
    "BNSqlite.Connection.Query",
    |ctx| {
        let rows = query(&*connection(ctx, handle)?, text(ctx, sql)?)?;
        publish(ctx, RowsValue(rows))
    }
);

member!(
    bn_sqlite_connection_prepare(handle: u64, sql: *const c_char) -> u64,
    "BNSqlite.Connection.Prepare",
    |ctx| {
        let statement = PreparedStatement::prepare(&connection(ctx, handle)?, text(ctx, sql)?)?;
        publish(ctx, StatementValue(statement))
    }
);

void_member!(bn_sqlite_connection_begin(handle: u64), "BNSqlite.Connection.Begin", |ctx| {
    Ok(begin(&*connection(ctx, handle)?)?)
});

void_member!(bn_sqlite_connection_commit(handle: u64), "BNSqlite.Connection.Commit", |ctx| {
    Ok(commit(&*connection(ctx, handle)?)?)
});

void_member!(
    bn_sqlite_connection_rollback(handle: u64),
    "BNSqlite.Connection.Rollback",
    |ctx| Ok(rollback(&*connection(ctx, handle)?)?)
);

stop_member!(bn_sqlite_connection_changes(handle: u64) -> i64, |ctx| {
    Ok(changes(&*connection(ctx, handle)?)?)
});

stop_member!(bn_sqlite_connection_last_insert_row_id(handle: u64) -> i64, |ctx| {
    Ok(last_insert_rowid(&*connection(ctx, handle)?)?)
});

void_member!(bn_sqlite_connection_close(handle: u64), "BNSqlite.Connection.Close", |ctx| {
    Ok(close(&*connection(ctx, handle)?)?)
});

// --- Statement ----------------------------------------------------------------

stop_member!(bn_sqlite_statement_new() -> u64, |ctx| {
    publish(ctx, StatementValue(PreparedStatement::closed()))
});

/// Binds `value` to `position` of the `Statement` handle.
fn bind(ctx: &bn_ctx, handle: u64, position: i32, value: Value) -> Done<()> {
    with(ctx, handle, |statement: &mut StatementValue| {
        Ok(statement.0.bind(i64::from(position), value)?)
    })
}

void_member!(
    bn_sqlite_statement_bind_integer(handle: u64, position: i32, value: i32),
    "BNSqlite.Statement.BindInteger",
    |ctx| bind(ctx, handle, position, Value::Integer(i64::from(value)))
);

void_member!(
    bn_sqlite_statement_bind_int64(handle: u64, position: i32, value: i64),
    "BNSqlite.Statement.BindInt64",
    |ctx| bind(ctx, handle, position, Value::Integer(value))
);

void_member!(
    bn_sqlite_statement_bind_float(handle: u64, position: i32, value: f64),
    "BNSqlite.Statement.BindFloat",
    |ctx| bind(ctx, handle, position, Value::Real(value))
);

void_member!(
    bn_sqlite_statement_bind_string(handle: u64, position: i32, value: *const c_char),
    "BNSqlite.Statement.BindString",
    |ctx| bind(ctx, handle, position, Value::Text(text(ctx, value)?.to_owned()))
);

void_member!(
    bn_sqlite_statement_bind_boolean(handle: u64, position: i32, value: i32),
    "BNSqlite.Statement.BindBoolean",
    |ctx| bind(ctx, handle, position, Value::Integer(i64::from(value != 0)))
);

void_member!(
    bn_sqlite_statement_bind_null(handle: u64, position: i32),
    "BNSqlite.Statement.BindNull",
    |ctx| bind(ctx, handle, position, Value::Null)
);

void_member!(bn_sqlite_statement_exec(handle: u64), "BNSqlite.Statement.Exec", |ctx| {
    with(ctx, handle, |statement: &mut StatementValue| Ok(statement.0.exec()?))
});

member!(
    bn_sqlite_native_statement_query(handle: u64) -> u64,
    "BNSqlite.Statement.Query",
    |ctx| {
        let rows = with(ctx, handle, |statement: &mut StatementValue| {
            Ok(statement.0.query()?)
        })?;
        publish(ctx, RowsValue(rows))
    }
);

void_member!(bn_sqlite_statement_reset(handle: u64), "BNSqlite.Statement.Reset", |ctx| {
    with(ctx, handle, |statement: &mut StatementValue| Ok(statement.0.reset()?))
});

// --- Rows (module-private; read only by BNSqlite.bn) ----------------------------

stop_member!(bn_sqlite_rows_new() -> u64, |ctx| {
    publish(ctx, RowsValue(QueryRows::default()))
});

/// Runs `read` on the rows of the `Rows` handle.
fn rows<R>(ctx: &bn_ctx, handle: u64, read: impl FnOnce(&QueryRows) -> Done<R>) -> Done<R> {
    with(ctx, handle, |value: &mut RowsValue| read(&value.0))
}

/// The cells of `column`; an index the module never asks for stops.
fn cells(rows: &QueryRows, column: i32) -> Done<&Cells> {
    rows.columns
        .get(index(column)?)
        .map(|column| &column.cells)
        .ok_or_else(Fail::contract)
}

/// Cell `row` of `values`; an index the module never asks for stops.
fn cell<T>(values: &[Option<T>], row: i32) -> Done<&Option<T>> {
    values.get(index(row)?).ok_or_else(Fail::contract)
}

stop_member!(bn_sqlite_rows_row_count(handle: u64) -> i64, |ctx| {
    rows(ctx, handle, |rows| count(rows.row_count))
});

stop_member!(bn_sqlite_rows_column_count(handle: u64) -> i64, |ctx| {
    rows(ctx, handle, |rows| count(rows.columns.len()))
});

stop_member!(bn_sqlite_rows_column_name(handle: u64, column: i32) -> *mut c_char, |ctx| {
    let name = rows(ctx, handle, |rows| {
        rows.columns
            .get(index(column)?)
            .map(|column| column.name.clone())
            .ok_or_else(Fail::contract)
    })?;
    host_text(ctx, &name)
});

stop_member!(bn_sqlite_rows_column_kind(handle: u64, column: i32) -> i64, |ctx| {
    rows(ctx, handle, |rows| Ok(cells(rows, column)?.kind() as i64))
});

stop_member!(bn_sqlite_rows_is_null(handle: u64, row: i32, column: i32) -> i32, |ctx| {
    rows(ctx, handle, |rows| {
        let is_null = match cells(rows, column)? {
            Cells::Int64(values) => cell(values, row)?.is_none(),
            Cells::Float(values) => cell(values, row)?.is_none(),
            Cells::Text(values) => cell(values, row)?.is_none(),
        };
        Ok(i32::from(is_null))
    })
});

stop_member!(bn_sqlite_rows_int64_at(handle: u64, row: i32, column: i32) -> i64, |ctx| {
    rows(ctx, handle, |rows| match cells(rows, column)? {
        Cells::Int64(values) => Ok(cell(values, row)?.unwrap_or_default()),
        _ => Err(Fail::contract()),
    })
});

stop_member!(bn_sqlite_rows_float_at(handle: u64, row: i32, column: i32) -> f64, |ctx| {
    rows(ctx, handle, |rows| match cells(rows, column)? {
        Cells::Float(values) => Ok(cell(values, row)?.unwrap_or_default()),
        _ => Err(Fail::contract()),
    })
});

stop_member!(bn_sqlite_rows_string_at(handle: u64, row: i32, column: i32) -> *mut c_char, |ctx| {
    let value = rows(ctx, handle, |rows| match cells(rows, column)? {
        Cells::Text(values) => Ok(cell(values, row)?.clone().unwrap_or_default()),
        _ => Err(Fail::contract()),
    })?;
    host_text(ctx, &value)
});
