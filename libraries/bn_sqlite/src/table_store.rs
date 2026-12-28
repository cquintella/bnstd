// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own the argument and out-slot pointers"
)]

use std::ffi::c_char;

use bn_core_sqlite::catalog::generated::sqlite as txt;
use bn_core_sqlite::{Value, WritePlan, load_table, write_table};
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::numeric::{Typed, with_elements};
use bn_provider_abi::{member, stop_member, void_member};

use crate::handles::{TableWriteValue, connection, publish, with};
use crate::members::publish_rows;
use crate::outcome::{Done, Fail, index, text};

stop_member!(bn_sqlite_table_write_new() -> u64, |ctx| {
    publish(ctx, TableWriteValue(WritePlan::default()))
});

void_member!(
    bn_sqlite_table_write_column(handle: u64, name: *const c_char, kind: *const c_char, size: i64),
    txt::OP_CONNECTION_SAVE_TABLE,
    |ctx| with(ctx, handle, |value: &mut TableWriteValue| {
        let size = u32::try_from(size).map_err(|_| Fail::contract())?;
        Ok(value.0.column(text(ctx, name)?, text(ctx, kind)?, size)?)
    })
);

fn cell(ctx: &bn_ctx, handle: u64, cell: Value) -> Done<()> {
    with(ctx, handle, |value: &mut TableWriteValue| {
        Ok(value.0.cell(cell)?)
    })
}

void_member!(bn_sqlite_table_write_null_cell(handle: u64), txt::OP_CONNECTION_SAVE_TABLE, |ctx| {
    cell(ctx, handle, Value::Null)
});

void_member!(bn_sqlite_table_write_integer_cell(handle: u64, value: i64), txt::OP_CONNECTION_SAVE_TABLE, |ctx| {
    cell(ctx, handle, Value::Integer(value))
});

void_member!(bn_sqlite_table_write_float_cell(handle: u64, value: f64), txt::OP_CONNECTION_SAVE_TABLE, |ctx| {
    cell(ctx, handle, Value::Real(value))
});

void_member!(bn_sqlite_table_write_text_cell(handle: u64, value: *const c_char), txt::OP_CONNECTION_SAVE_TABLE, |ctx| {
    cell(ctx, handle, Value::Text(text(ctx, value)?.to_owned()))
});

void_member!(
    bn_sqlite_native_vector_cell(handle: u64, ptr: *const u8, len: i32, element: i32),
    txt::OP_CONNECTION_SAVE_TABLE,
    |ctx| with(ctx, handle, |value: &mut TableWriteValue| {
        bn_core_sqlite::vector::check_dimensions(index(len)?)?;
        let push = |components: Typed<'_>| match components {
            Typed::Float32(values) => Ok(value.0.vector(values.map(f64::from))?),
            Typed::Float64(values) => Ok(value.0.vector(values)?),
            _ => Err(Fail::contract()),
        };
        // SAFETY: the validated BN caller supplies the argument vector for this call.
        #[allow(unsafe_code, reason = "C ABI: reads a host vector for one call")]
        unsafe { with_elements(ptr, len, element, push) }.ok_or_else(Fail::contract)?
    })
);

fn write(ctx: &bn_ctx, handle: u64, name: *const c_char, plan: u64, append: bool) -> Done<()> {
    let state = connection(ctx, handle)?;
    with(ctx, plan, |value: &mut TableWriteValue| {
        Ok(write_table(&state, text(ctx, name)?, &value.0, append)?)
    })
}

void_member!(
    bn_sqlite_native_save_table(handle: u64, plan: u64, name: *const c_char),
    txt::OP_CONNECTION_SAVE_TABLE,
    |ctx| write(ctx, handle, name, plan, false)
);

void_member!(
    bn_sqlite_native_append_table(handle: u64, plan: u64, name: *const c_char),
    txt::OP_CONNECTION_APPEND_TABLE,
    |ctx| write(ctx, handle, name, plan, true)
);

member!(
    bn_sqlite_native_load_table(handle: u64, name: *const c_char) -> u64,
    txt::OP_CONNECTION_LOAD_TABLE,
    |ctx| {
        let rows = load_table(&*connection(ctx, handle)?, text(ctx, name)?)?;
        publish_rows(ctx, rows)
    }
);

stop_member!(bn_sqlite_search_new() -> u64, |ctx| {
    publish(ctx, crate::handles::SearchValue(bn_core_sqlite::Search {
        table: String::new(),
        column: String::new(),
        model: String::new(),
        limit: 0,
    }))
});

member!(
    bn_sqlite_native_search(table: *const c_char, column: *const c_char, model: *const c_char, limit: i64) -> u64,
    txt::OP_CONNECTION_NEAREST,
    |ctx| {
        let search = bn_core_sqlite::Search::new(
            text(ctx, table)?, text(ctx, column)?, text(ctx, model)?, limit,
        )?;
        publish(ctx, crate::handles::SearchValue(search))
    }
);

member!(
    bn_sqlite_native_nearest(handle: u64, search: u64, ptr: *const u8, len: i32, element: i32) -> u64,
    txt::OP_CONNECTION_NEAREST,
    |ctx| {
        let state = connection(ctx, handle)?;
        let rows = with(ctx, search, |search: &mut crate::handles::SearchValue| {
            bn_core_sqlite::vector::check_dimensions(index(len)?)?;
            let run = |query: Typed<'_>| match query {
                Typed::Float32(values) => Ok(bn_core_sqlite::nearest(&state, &search.0, &values.map(f64::from))?),
                Typed::Float64(values) => Ok(bn_core_sqlite::nearest(&state, &search.0, &values)?),
                _ => Err(Fail::contract()),
            };
            // SAFETY: the validated BN caller supplies the argument vector for this call.
            #[allow(unsafe_code, reason = "C ABI: reads a host vector for one call")]
            unsafe { with_elements(ptr, len, element, run) }.ok_or_else(Fail::contract)?
        })?;
        publish_rows(ctx, rows)
    }
);
