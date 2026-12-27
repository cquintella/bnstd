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

use bn_core_sqlite::catalog::generated::sqlite as txt;
use std::ffi::c_char;
use std::path::Path;
use std::sync::Arc;

use bn_core_sqlite::{
    Cells, ConnectionState, OpenMode, PreparedStatement, QueryRows, Value, begin, changes, close,
    commit, exec, last_insert_rowid, open_connection, query, rollback,
};
use bn_provider_abi::abi_types::{HOST_STRING_MAX_BYTES, bn_ctx};
use bn_provider_abi::failure::CallFailure;
use bn_provider_abi::host_file::authorize_path;
use bn_provider_abi::numeric::{Typed, with_elements};
use bn_provider_abi::{member, stop_member, void_member};

use crate::handles::{ConnectionValue, RowsValue, StatementValue, connection, publish, with};
use crate::outcome::{Done, Fail, count, host_text, index, text};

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

member!(bn_sqlite_open(path: *const c_char) -> u64, txt::OP_OPEN, |ctx| {
    open(ctx, path, OpenMode::CreateOrReadWrite)
});

member!(bn_sqlite_open_read_only(path: *const c_char) -> u64, txt::OP_OPEN_READ_ONLY, |ctx| {
    open(ctx, path, OpenMode::ReadOnly)
});

member!(bn_sqlite_open_existing(path: *const c_char) -> u64, txt::OP_OPEN_EXISTING, |ctx| {
    open(ctx, path, OpenMode::ExistingReadWrite)
});

// --- Connection ---------------------------------------------------------------

stop_member!(bn_sqlite_connection_new() -> u64, |ctx| {
    publish(ctx, ConnectionValue(Arc::new(ConnectionState::closed())))
});

void_member!(
    bn_sqlite_connection_exec(handle: u64, sql: *const c_char),
    txt::OP_CONNECTION_EXEC,
    |ctx| Ok(exec(&*connection(ctx, handle)?, text(ctx, sql)?)?)
);

/// Publishes the rows of a query. Its texts reach the program after the query
/// has answered, in members that cannot answer an `Error`, so a text no `STRING`
/// holds is refused here.
pub(crate) fn publish_rows(ctx: &bn_ctx, rows: QueryRows) -> Done<u64> {
    let longest = rows.longest_text();
    if longest > HOST_STRING_MAX_BYTES {
        return Err(Fail::Call(CallFailure::Text(longest)));
    }
    publish(ctx, RowsValue(rows))
}

member!(
    bn_sqlite_native_query(handle: u64, sql: *const c_char) -> u64,
    txt::OP_CONNECTION_QUERY,
    |ctx| {
        let rows = query(&*connection(ctx, handle)?, text(ctx, sql)?)?;
        publish_rows(ctx, rows)
    }
);

member!(
    bn_sqlite_connection_prepare(handle: u64, sql: *const c_char) -> u64,
    txt::OP_CONNECTION_PREPARE,
    |ctx| {
        let statement = PreparedStatement::prepare(&connection(ctx, handle)?, text(ctx, sql)?)?;
        publish(ctx, StatementValue(statement))
    }
);

void_member!(bn_sqlite_connection_begin(handle: u64), txt::OP_CONNECTION_BEGIN, |ctx| {
    Ok(begin(&*connection(ctx, handle)?)?)
});

void_member!(bn_sqlite_connection_commit(handle: u64), txt::OP_CONNECTION_COMMIT, |ctx| {
    Ok(commit(&*connection(ctx, handle)?)?)
});

void_member!(
    bn_sqlite_connection_rollback(handle: u64),
    txt::OP_CONNECTION_ROLLBACK,
    |ctx| Ok(rollback(&*connection(ctx, handle)?)?)
);

stop_member!(bn_sqlite_connection_changes(handle: u64) -> i64, |ctx| {
    Ok(changes(&*connection(ctx, handle)?)?)
});

stop_member!(bn_sqlite_connection_last_insert_row_id(handle: u64) -> i64, |ctx| {
    Ok(last_insert_rowid(&*connection(ctx, handle)?)?)
});

void_member!(bn_sqlite_connection_close(handle: u64), txt::OP_CONNECTION_CLOSE, |ctx| {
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
    txt::OP_STATEMENT_BIND_INTEGER,
    |ctx| bind(ctx, handle, position, Value::Integer(i64::from(value)))
);

void_member!(
    bn_sqlite_statement_bind_int64(handle: u64, position: i32, value: i64),
    txt::OP_STATEMENT_BIND_INT64,
    |ctx| bind(ctx, handle, position, Value::Integer(value))
);

void_member!(
    bn_sqlite_statement_bind_float(handle: u64, position: i32, value: f64),
    txt::OP_STATEMENT_BIND_FLOAT,
    |ctx| bind(ctx, handle, position, Value::Real(value))
);

void_member!(
    bn_sqlite_statement_bind_string(handle: u64, position: i32, value: *const c_char),
    txt::OP_STATEMENT_BIND_STRING,
    |ctx| bind(ctx, handle, position, Value::Text(text(ctx, value)?.to_owned()))
);

void_member!(
    bn_sqlite_statement_bind_boolean(handle: u64, position: i32, value: i32),
    txt::OP_STATEMENT_BIND_BOOLEAN,
    |ctx| bind(ctx, handle, position, Value::Integer(i64::from(value != 0)))
);

void_member!(
    bn_sqlite_statement_bind_null(handle: u64, position: i32),
    txt::OP_STATEMENT_BIND_NULL,
    |ctx| bind(ctx, handle, position, Value::Null)
);

void_member!(
    bn_sqlite_native_bind_vector(
        handle: u64, position: i64, ptr: *const u8, len: i32, element: i32
    ),
    txt::OP_STATEMENT_BIND_VECTOR,
    |ctx| with(ctx, handle, |statement: &mut StatementValue| {
        bn_core_sqlite::vector::check_dimensions(index(len)?)?;
        let bind = |value: Typed<'_>| match value {
            Typed::Float32(values) => Ok(statement.0.bind_vector(position, values.map(f64::from))?),
            Typed::Float64(values) => Ok(statement.0.bind_vector(position, values)?),
            _ => Err(Fail::contract()),
        };
        // SAFETY: the validated BN caller supplies the argument vector for this call.
        #[allow(unsafe_code, reason = "C ABI: reads a host vector for one call")]
        unsafe { with_elements(ptr, len, element, bind) }.ok_or_else(Fail::contract)?
    })
);

void_member!(bn_sqlite_statement_exec
(handle: u64), txt::OP_STATEMENT_EXEC, |ctx| {
    with(ctx, handle, |statement: &mut StatementValue| Ok(statement.0.exec()?))
});

member!(
    bn_sqlite_native_statement_query(handle: u64) -> u64,
    txt::OP_STATEMENT_QUERY,
    |ctx| {
        let rows = with(ctx, handle, |statement: &mut StatementValue| {
            Ok(statement.0.query()?)
        })?;
        publish_rows(ctx, rows)
    }
);

void_member!(bn_sqlite_statement_reset(handle: u64), txt::OP_STATEMENT_RESET, |ctx| {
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
            Cells::Int64(values) | Cells::Integer(values) | Cells::Boolean(values) => cell(values, row)?.is_none(),
            Cells::Float(values) => cell(values, row)?.is_none(),
            Cells::Text(values) => cell(values, row)?.is_none(),
            Cells::Vector { values, .. } => cell(values, row)?.is_none(),
        };
        Ok(i32::from(is_null))
    })
});

stop_member!(bn_sqlite_rows_int64_at(handle: u64, row: i32, column: i32) -> i64, |ctx| {
    rows(ctx, handle, |rows| match cells(rows, column)? {
        Cells::Int64(values) | Cells::Integer(values) | Cells::Boolean(values) => Ok(cell(values, row)?.unwrap_or_default()),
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

stop_member!(bn_sqlite_rows_vector_size(handle: u64, column: i32) -> i64, |ctx| {
    rows(ctx, handle, |rows| match cells(rows, column)? {
        Cells::Vector { size, .. } => Ok(i64::from(*size)),
        _ => Err(Fail::contract()),
    })
});

stop_member!(bn_sqlite_rows_vector_at(handle: u64, row: i32, column: i32, component: i32) -> f64, |ctx| {
    rows(ctx, handle, |rows| match cells(rows, column)? {
        Cells::Vector { values, .. } => {
            let component = index(component)?;
            cell(values, row)?.as_ref().and_then(|vector| vector.get(component))
                .map(|value| f64::from(*value)).ok_or_else(Fail::contract)
        }
        _ => Err(Fail::contract()),
    })
});
