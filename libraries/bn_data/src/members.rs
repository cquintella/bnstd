// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNData` native members (`BNData.binding`, binding 2, ABI 0). Each
//! export runs under the provider SDK's protocol: a `T OR Error` member
//! reports a `DataFailure` as its `Error`; `CONSTRUCTOR`, `RowCount` and
//! `ColumnCount` have a stop record, so any failure of theirs stops.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own the argument and out-slot pointers"
)]

use bn_core_data::catalog::generated::data as txt;
use std::ffi::c_char;
use std::ptr;

use bn_core_data::{
    CellKind, DataFailure, DataFrameJoin, DataFrameJoinConfig, FillCells, StoredValue,
};
use bn_core_math::Reduction;
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::host::{Outcome, export_or_na_with, export_status, export_with};
use bn_provider_abi::numeric::{
    NumericElement, Region, Typed, with_booleans, with_elements, with_elements_of, with_region,
    with_string_pointers,
};

use crate::csv;
use crate::frame::{
    Frame, Operation, context, host_text, publish, report, text, with_frame, with_frame_mut,
    with_two_frames,
};

/// One `T OR Error` export whose value travels through `out`, starting at
/// `$initial`. `$body` sees the validated context as `$ctx` and yields a
/// `Result<$out, DataFailure>`, reported as the `Error` of `$operation`.
macro_rules! member {
    (
        $export:ident($($arg:ident: $ty:ty),*) -> $out:ty = $initial:expr,
        $operation:expr, |$ctx:ident| $body:expr
    ) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty,)* out: *mut $out) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<$out> {
                let run = || -> Result<$out, DataFailure> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                report(ctx_ref, $operation, run())
            };
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { export_with(ctx, out, $initial, body) }
        }
    };
}

/// One `VOID OR Error` export.
macro_rules! void_member {
    ($export:ident($($arg:ident: $ty:ty),*), $operation:expr, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty),*) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<()> {
                let run = || -> Result<(), DataFailure> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                report(ctx_ref, $operation, run())
            };
            // SAFETY: the host passes a readable context for this call.
            unsafe { export_status(ctx, body) }
        }
    };
}

/// One `T OR NA OR Error` export: `$body` yields `Some(value)` or `None`
/// for `NA`.
macro_rules! na_member {
    (
        $export:ident($($arg:ident: $ty:ty),*) -> $out:ty = $initial:expr,
        $operation:expr, |$ctx:ident| $body:expr
    ) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const bn_ctx,
            $($arg: $ty,)*
            out: *mut $out,
            na: *mut u8,
        ) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<Option<$out>> {
                let run = || -> Result<Option<$out>, DataFailure> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                report(ctx_ref, $operation, run())
            };
            // SAFETY: the host passes a readable context, an out-slot and an
            // NA flag for this call.
            unsafe { export_or_na_with(ctx, out, na, $initial, body) }
        }
    };
}

/// One export with a stop record: any failure is a non-zero status the host
/// stops on with `LIBRARY_CONTRACT_BROKEN`.
macro_rules! stop_member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty,)* out: *mut $out) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<$out> {
                let run = || -> Result<$out, DataFailure> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|_| BN_NULL_ARGUMENT)
            };
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { export_with(ctx, out, <$out>::default(), body) }
        }
    };
}

const fn operation(member: &'static str) -> Operation {
    member
}

macro_rules! op {
    ($member:literal) => {
        operation(bn_provider_abi::joined_text!(
            txt::CLASS_PREFIX_DATA_FRAME,
            $member
        ))
    };
}

// --- Construction and shape -------------------------------------------------

stop_member!(bn_data_data_frame_new() -> u64, |ctx| publish(
    ctx,
    Frame { columns: Vec::new() }
));

stop_member!(bn_data_data_frame_row_count(frame: u64) -> i64, |ctx| with_frame(
    ctx,
    frame,
    |source| Ok(count(source.columns.first().map_or(0, |column| column.values.len())))
));

stop_member!(bn_data_data_frame_column_count(frame: u64) -> i64, |ctx| with_frame(
    ctx,
    frame,
    |source| Ok(count(source.columns.len()))
));

/// A count as `INTEGER`'s `i64` slot; a frame holds fewer than 2^63 cells.
fn count(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

// --- Columns ------------------------------------------------------------------

/// The elements of a host `INTEGER[]` vector. The host passes only the
/// `INT32` code for it (`0.7.md`, "Vector parameters"); any other vector is a
/// broken contract.
#[allow(unsafe_code, reason = "C ABI: reads a host vector for one call")]
fn integer_vector(ptr: *const u8, len: i32, element: i32) -> Result<Vec<i32>, DataFailure> {
    let read = |typed: Typed<'_>| match typed {
        Typed::Int32(elements) => Some(elements.collect()),
        _ => None,
    };
    // SAFETY: the host passes a readable vector for this call.
    unsafe { with_elements_of(ptr, len, element, NumericElement::Int32, read) }
        .flatten()
        .ok_or(DataFailure::InvalidHandle)
}

fn add_column(
    ctx: &bn_ctx,
    frame: u64,
    name: &str,
    cells: Vec<StoredValue>,
) -> Result<(), DataFailure> {
    with_frame_mut(ctx, frame, |target| {
        bn_core_data::add_dataframe_column(target, name.to_owned(), cells)
    })
}

void_member!(
    bn_data_data_frame_add_integer_column(
        frame: u64, name: *const c_char, ptr: *const u8, len: i32, element: i32
    ),
    op!("AddIntegerColumn"),
    |ctx| {
        let name = text(ctx, name)?;
        let cells = integer_vector(ptr, len, element)?
            .into_iter()
            .map(|value| StoredValue::Integer(i64::from(value)))
            .collect();
        add_column(ctx, frame, name, cells)
    }
);

/// The elements of a host `INT64[]` vector; any other vector is a broken
/// contract (the frontend refuses it before the program runs).
#[allow(unsafe_code, reason = "C ABI: reads a host vector for one call")]
fn int64_vector(ptr: *const u8, len: i32, element: i32) -> Result<Vec<i64>, DataFailure> {
    let read = |typed: Typed<'_>| match typed {
        Typed::Int64(elements) => Some(elements.collect()),
        _ => None,
    };
    // SAFETY: the host passes a readable vector for this call.
    unsafe { with_elements_of(ptr, len, element, NumericElement::Int64, read) }
        .flatten()
        .ok_or(DataFailure::InvalidHandle)
}

void_member!(
    bn_data_data_frame_add_int64_column(
        frame: u64, name: *const c_char, ptr: *const u8, len: i32, element: i32
    ),
    op!("AddInt64Column"),
    |ctx| {
        let name = text(ctx, name)?;
        let cells = int64_vector(ptr, len, element)?
            .into_iter()
            .map(StoredValue::Integer)
            .collect();
        add_column(ctx, frame, name, cells)
    }
);

/// The `FLOAT` values of a `FLOAT32` or `FLOAT64` vector.
#[allow(unsafe_code, reason = "C ABI: reads a host vector for one call")]
fn float_vector(ptr: *const u8, len: i32, element: i32) -> Result<Vec<f64>, DataFailure> {
    let floats = |typed: Typed<'_>| match typed {
        Typed::Float32(elements) => Some(elements.map(f64::from).collect()),
        Typed::Float64(elements) => Some(elements.collect()),
        _ => None,
    };
    // SAFETY: the host passes a readable vector for this call.
    unsafe { with_elements(ptr, len, element, floats) }
        .flatten()
        .ok_or(DataFailure::InvalidHandle)
}

void_member!(
    bn_data_data_frame_add_float_column(
        frame: u64, name: *const c_char, ptr: *const u8, len: i32, element: i32
    ),
    op!("AddFloatColumn"),
    |ctx| {
        let name = text(ctx, name)?;
        let cells = float_vector(ptr, len, element)?
            .into_iter()
            .map(StoredValue::Float)
            .collect();
        add_column(ctx, frame, name, cells)
    }
);

void_member!(
    bn_data_data_frame_add_boolean_column(
        frame: u64, name: *const c_char, ptr: *const u8, len: i32, element: i32
    ),
    op!("AddBooleanColumn"),
    |ctx| {
        let name = text(ctx, name)?;
        // A BOOLEAN vector carries no element code (the host passes 0).
        let _ = element;
        // SAFETY: the host passes a readable BOOLEAN vector for this call.
        #[allow(unsafe_code, reason = "C ABI: reads a host vector for one call")]
        let cells = unsafe {
            with_booleans(ptr, len, |flags| {
                flags.iter().map(|flag| StoredValue::Boolean(*flag != 0)).collect()
            })
        }
        .ok_or(DataFailure::InvalidHandle)?;
        add_column(ctx, frame, name, cells)
    }
);

void_member!(
    bn_data_data_frame_add_string_column(
        frame: u64, name: *const c_char, ptr: *const u8, len: i32, element: i32
    ),
    op!("AddStringColumn"),
    |ctx| {
        let name = text(ctx, name)?;
        // A STRING vector carries no element code (the host passes 0).
        let _ = element;
        let read = |pointers: &[*const c_char]| {
            pointers
                .iter()
                .map(|pointer| Ok(StoredValue::String(text(ctx, *pointer)?.as_bytes().to_vec())))
                .collect::<Result<Vec<_>, DataFailure>>()
        };
        // SAFETY: the host passes a readable STRING vector for this call.
        #[allow(unsafe_code, reason = "C ABI: reads a host vector for one call")]
        let cells = unsafe { with_string_pointers(ptr, len, read) }
            .ok_or(DataFailure::InvalidHandle)??;
        add_column(ctx, frame, name, cells)
    }
);

member!(
    bn_data_data_frame_column_name(frame: u64, index: i32) -> *mut c_char = ptr::null_mut(),
    op!("ColumnName"),
    |ctx| {
        let name = with_frame(ctx, frame, |source| {
            usize::try_from(index)
                .ok()
                .and_then(|at| bn_core_data::column_name(source, at).ok())
                .map(str::to_owned)
                .ok_or(DataFailure::ColumnIndexOutOfRange {
                    column: i64::from(index),
                    count: source.columns.len(),
                })
        })?;
        host_text(ctx, &name)
    }
);

void_member!(
    bn_data_data_frame_set_label(frame: u64, old_label: *const c_char, new_label: *const c_char),
    op!("SetLabel"),
    |ctx| {
        let (old_label, new_label) = (text(ctx, old_label)?, text(ctx, new_label)?);
        with_frame_mut(ctx, frame, |target| {
            bn_core_data::set_column_label(target, old_label, new_label)
        })
    }
);

// --- Cells --------------------------------------------------------------------

/// The cell at `row` of column `name`.
fn cell(
    ctx: &bn_ctx,
    frame: u64,
    row: i32,
    name: *const c_char,
) -> Result<StoredValue, DataFailure> {
    let name = text(ctx, name)?;
    with_frame(ctx, frame, |source| {
        let Ok(at) = usize::try_from(row) else {
            return Err(DataFailure::RowIndexOutOfRange {
                row: i64::from(row),
                count: source
                    .columns
                    .first()
                    .map_or(0, |column| column.values.len()),
            });
        };
        bn_core_data::get_dataframe_cell(source, name, at).cloned()
    })
}

fn type_mismatch(ctx: &bn_ctx, name: *const c_char, expected: &'static str) -> DataFailure {
    DataFailure::TypeMismatch {
        expected,
        column: text(ctx, name).unwrap_or_default().to_owned(),
    }
}

na_member!(
    bn_data_data_frame_get_integer(frame: u64, row: i32, name: *const c_char) -> i64 = 0,
    op!("GetInteger"),
    |ctx| match cell(ctx, frame, row, name)? {
        // An integer cell holds 64 bits; `INTEGER` is `INT32`.
        StoredValue::Integer(value) if i32::try_from(value).is_ok() => Ok(Some(value)),
        StoredValue::NotAvailable | StoredValue::Null => Ok(None),
        _ => Err(type_mismatch(ctx, name, "INTEGER")),
    }
);

na_member!(
    bn_data_data_frame_get_int64(frame: u64, row: i32, name: *const c_char) -> i64 = 0,
    op!("GetInt64"),
    |ctx| match cell(ctx, frame, row, name)? {
        StoredValue::Integer(value) => Ok(Some(value)),
        StoredValue::NotAvailable | StoredValue::Null => Ok(None),
        _ => Err(type_mismatch(ctx, name, "INT64")),
    }
);

na_member!(
    bn_data_data_frame_get_float(frame: u64, row: i32, name: *const c_char) -> f64 = 0.0,
    op!("GetFloat"),
    |ctx| match cell(ctx, frame, row, name)? {
        StoredValue::Float(value) => Ok(Some(value)),
        StoredValue::NotAvailable | StoredValue::Null => Ok(None),
        _ => Err(type_mismatch(ctx, name, "FLOAT")),
    }
);

na_member!(
    bn_data_data_frame_get_boolean(frame: u64, row: i32, name: *const c_char) -> i32 = 0,
    op!("GetBoolean"),
    |ctx| match cell(ctx, frame, row, name)? {
        StoredValue::Boolean(value) => Ok(Some(i32::from(value))),
        StoredValue::NotAvailable | StoredValue::Null => Ok(None),
        _ => Err(type_mismatch(ctx, name, "BOOLEAN")),
    }
);

na_member!(
    bn_data_data_frame_get_string(frame: u64, row: i32, name: *const c_char) -> *mut c_char =
        ptr::null_mut(),
    op!("GetString"),
    |ctx| match cell(ctx, frame, row, name)? {
        StoredValue::String(bytes) | StoredValue::Bytes(bytes) => {
            let value = String::from_utf8_lossy(&bytes);
            host_text(ctx, &value).map(Some)
        }
        StoredValue::NotAvailable | StoredValue::Null => Ok(None),
        _ => Err(type_mismatch(ctx, name, "STRING")),
    }
);

// --- Conversion and missing values -------------------------------------------

/// `ConvertToInteger` / `ConvertToFloat`: each `STRING` cell through
/// `bn_core_data::convert_cell` (`bndata.md`).
fn convert_column(
    ctx: &bn_ctx,
    frame: u64,
    name: *const c_char,
    to_integer: bool,
) -> Result<(), DataFailure> {
    let name = text(ctx, name)?;
    let not_text = || bn_core_data::conversion_failed(name);
    with_frame_mut(ctx, frame, |target| {
        bn_core_data::convert_dataframe_column(target, name, |value| {
            let StoredValue::String(bytes) = value else {
                return Err(not_text());
            };
            let cell = std::str::from_utf8(bytes).map_err(|_| not_text())?;
            Ok(match bn_core_data::convert_cell(cell, to_integer, name)? {
                bn_core_data::ConvertedCell::Integer(number) => {
                    StoredValue::Integer(i64::from(number))
                }
                bn_core_data::ConvertedCell::Float(number) => StoredValue::Float(number),
                bn_core_data::ConvertedCell::NotAvailable => StoredValue::NotAvailable,
            })
        })
    })
}

void_member!(
    bn_data_data_frame_convert_to_integer(frame: u64, name: *const c_char),
    op!("ConvertToInteger"),
    |ctx| convert_column(ctx, frame, name, true)
);

void_member!(
    bn_data_data_frame_convert_to_float(frame: u64, name: *const c_char),
    op!("ConvertToFloat"),
    |ctx| convert_column(ctx, frame, name, false)
);

fn is_not_available(cell: &StoredValue) -> bool {
    matches!(cell, StoredValue::NotAvailable)
}

fn cell_kind(cell: &StoredValue) -> CellKind {
    match cell {
        StoredValue::NotAvailable => CellKind::NotAvailable,
        StoredValue::Integer(_) => CellKind::Integer,
        StoredValue::Float(_) => CellKind::Float,
        _ => CellKind::Other,
    }
}

const CELLS: FillCells<StoredValue> = FillCells {
    kind: cell_kind,
    integer: |number| StoredValue::Integer(i64::from(number)),
    float: StoredValue::Float,
};

member!(
    bn_data_data_frame_count_na(frame: u64, name: *const c_char) -> i64 = 0,
    op!("CountNA"),
    |ctx| {
        let name = text(ctx, name)?;
        with_frame(ctx, frame, |source| {
            bn_core_data::count_not_available(source, name, is_not_available).map(count)
        })
    }
);

member!(
    bn_data_data_frame_drop_na(frame: u64) -> u64 = 0,
    op!("DropNA"),
    |ctx| {
        let kept = with_frame(ctx, frame, |source| {
            Ok(bn_core_data::drop_not_available(source, is_not_available))
        })?;
        publish(ctx, kept)
    }
);

void_member!(
    bn_data_data_frame_fill_na(frame: u64, name: *const c_char, value: f64),
    op!("FillNA"),
    |ctx| {
        let name = text(ctx, name)?;
        with_frame_mut(ctx, frame, |target| {
            bn_core_data::fill_not_available(target, name, value, &CELLS)
        })
    }
);

void_member!(
    bn_data_data_frame_set_na(frame: u64, row: i32, name: *const c_char),
    op!("SetNA"),
    |ctx| {
        let name = text(ctx, name)?;
        with_frame_mut(ctx, frame, |target| {
            let Ok(at) = usize::try_from(row) else {
                return Err(DataFailure::RowIndexOutOfRange {
                    row: i64::from(row),
                    count: target.columns.first().map_or(0, |column| column.values.len()),
                });
            };
            bn_core_data::set_not_available(target, name, at, StoredValue::NotAvailable)
        })
    }
);

// --- Statistics ---------------------------------------------------------------

/// One statistic of column `name` (`bndata.md`, "Statistics on a column").
fn reduce(
    ctx: &bn_ctx,
    frame: u64,
    name: *const c_char,
    method: &str,
) -> Result<Reduction, DataFailure> {
    let name = text(ctx, name)?;
    with_frame(ctx, frame, |source| {
        bn_core_data::dataframe_reduce_column(source, name, method, |value| match value {
            #[allow(
                clippy::cast_precision_loss,
                reason = "INT64 to FLOAT as BNMath converts it"
            )]
            StoredValue::Integer(value) => Ok(Some(*value as f64)),
            StoredValue::Float(value) => Ok(Some(*value)),
            StoredValue::NotAvailable => Ok(None),
            _ => Err(DataFailure::NonNumericColumn(name.to_owned())),
        })
    })
}

/// A statistic whose result is `FLOAT`: only `Mode` has an `NA` result
/// (`bnmath.md`), so `NA` from another one is a broken contract.
fn float_statistic(
    ctx: &bn_ctx,
    frame: u64,
    name: *const c_char,
    method: &str,
) -> Result<f64, DataFailure> {
    match reduce(ctx, frame, name, method)? {
        Reduction::Float(value) => Ok(value),
        Reduction::Na => Err(DataFailure::InvalidHandle),
    }
}

macro_rules! statistic {
    ($($export:ident => $method:literal;)*) => {$(
        member!(
            $export(frame: u64, name: *const c_char) -> f64 = 0.0,
            op!($method),
            |ctx| float_statistic(ctx, frame, name, $method)
        );
    )*};
}

statistic! {
    bn_data_data_frame_mean => "Mean";
    bn_data_data_frame_median => "Median";
    bn_data_data_frame_quartile1 => "Quartile1";
    bn_data_data_frame_quartile3 => "Quartile3";
    bn_data_data_frame_stdev => "Stdev";
    bn_data_data_frame_variance => "Variance";
    bn_data_data_frame_range => "Range";
    bn_data_data_frame_min => "Min";
    bn_data_data_frame_max => "Max";
}

na_member!(
    bn_data_data_frame_mode(frame: u64, name: *const c_char) -> f64 = 0.0,
    op!("Mode"),
    |ctx| Ok(match reduce(ctx, frame, name, "Mode")? {
        Reduction::Float(value) => Some(value),
        Reduction::Na => None,
    })
);

member!(
    bn_data_data_frame_z_score(frame: u64, name: *const c_char) -> u64 = 0,
    op!("ZScore"),
    |ctx| {
        let name = text(ctx, name)?;
        let scored = with_frame(ctx, frame, |source| {
            bn_core_data::zscore_column(
                source,
                name,
                |value| match value {
                    #[allow(clippy::cast_precision_loss, reason = "INT64 to FLOAT as BNMath converts it")]
                    StoredValue::Integer(value) => Some(*value as f64),
                    StoredValue::Float(value) => Some(*value),
                    _ => None,
                },
                StoredValue::Float,
                &StoredValue::NotAvailable,
            )
        })?;
        publish(ctx, scored)
    }
);

// --- Copy-out -----------------------------------------------------------------

/// Copies column `name` into the writable host region, element by element.
#[allow(unsafe_code, reason = "C ABI: writes a host region lent for one call")]
fn copy_out<U: Copy>(
    region: (*mut u8, i32, i32),
    store: impl Fn(&mut Region<'_>, usize, U) -> bool,
    column: impl FnOnce(usize) -> Result<Vec<U>, DataFailure>,
) -> Result<(), DataFailure> {
    let (ptr, len, element) = region;
    let fill = |mut target: Region<'_>| {
        let values = column(target.len())?;
        for (index, value) in values.into_iter().enumerate() {
            if !store(&mut target, index, value) {
                return Err(DataFailure::InvalidFormat(
                    bn_core_data::catalog::text("msg.integer_out_of_range").into(),
                ));
            }
        }
        Ok(())
    };
    // SAFETY: the host lends a writable region for this call.
    unsafe { with_region(ptr, len, element, fill) }.ok_or(DataFailure::InvalidHandle)?
}

void_member!(
    bn_data_data_frame_copy_integer_column(
        frame: u64, name: *const c_char, ptr: *mut u8, len: i32, element: i32
    ),
    op!("CopyIntegerColumn"),
    |ctx| {
        let name = text(ctx, name)?;
        with_frame(ctx, frame, |source| {
            copy_out(
                (ptr, len, element),
                |target, index, value: i32| target.store_integer(index, i64::from(value)),
                |target_len| {
                    bn_core_data::copy_dataframe_column(source, name, target_len, |value| match value {
                        StoredValue::Integer(value) => {
                            bn_core_data::copy_integer_element(i128::from(*value))
                        }
                        _ => Err(DataFailure::TypeMismatch {
                            expected: "INTEGER",
                            column: name.to_owned(),
                        }),
                    })
                },
            )
        })
    }
);

void_member!(
    bn_data_data_frame_copy_float_column(
        frame: u64, name: *const c_char, ptr: *mut u8, len: i32, element: i32
    ),
    op!("CopyFloatColumn"),
    |ctx| {
        let name = text(ctx, name)?;
        with_frame(ctx, frame, |source| {
            copy_out(
                (ptr, len, element),
                |target, index, value: f64| target.store_float(index, value),
                |target_len| {
                    bn_core_data::copy_dataframe_column(source, name, target_len, |value| match value {
                        StoredValue::Float(value) => Ok(*value),
                        _ => Err(DataFailure::TypeMismatch {
                            expected: "FLOAT",
                            column: name.to_owned(),
                        }),
                    })
                },
            )
        })
    }
);

// --- New frames ---------------------------------------------------------------

fn same_stored_type(left: &StoredValue, right: &StoredValue) -> bool {
    std::mem::discriminant(left) == std::mem::discriminant(right)
}

member!(
    bn_data_data_frame_append_rows(frame: u64, other: u64) -> u64 = 0,
    op!("AppendRows"),
    |ctx| {
        let joined = with_two_frames(ctx, frame, other, |left, right| {
            bn_core_data::append_rows(left, right, is_not_available, same_stored_type)
        })?;
        publish(ctx, joined)
    }
);

member!(
    bn_data_data_frame_append_columns(frame: u64, other: u64) -> u64 = 0,
    op!("AppendColumns"),
    |ctx| {
        let joined = with_two_frames(ctx, frame, other, bn_core_data::append_columns)?;
        publish(ctx, joined)
    }
);

fn join(
    ctx: &bn_ctx,
    (frame, other): (u64, u64),
    (left_key, right_key): (*const c_char, *const c_char),
    kind: DataFrameJoin,
) -> Result<u64, DataFailure> {
    let (left_label, right_label) = (text(ctx, left_key)?, text(ctx, right_key)?);
    let missing = StoredValue::NotAvailable;
    let joined = with_two_frames(ctx, frame, other, |left, right| {
        bn_core_data::join_dataframes(
            left,
            right,
            &DataFrameJoinConfig {
                left_label,
                right_label,
                kind,
                is_not_available,
                not_available: &missing,
            },
        )
    })?;
    publish(ctx, joined)
}

macro_rules! join_member {
    ($($export:ident => $kind:ident, $member:literal;)*) => {$(
        member!(
            $export(frame: u64, other: u64, left_key: *const c_char, right_key: *const c_char)
                -> u64 = 0,
            op!($member),
            |ctx| join(ctx, (frame, other), (left_key, right_key), DataFrameJoin::$kind)
        );
    )*};
}

join_member! {
    bn_data_data_frame_join => Inner, "Join";
    bn_data_data_frame_left_join => Left, "LeftJoin";
    bn_data_data_frame_right_join => Right, "RightJoin";
    bn_data_data_frame_full_join => Full, "FullJoin";
}

/// Indices of an `INTEGER` vector.
fn indices(ptr: *const u8, len: i32, element: i32) -> Result<Vec<i64>, DataFailure> {
    Ok(integer_vector(ptr, len, element)?
        .into_iter()
        .map(i64::from)
        .collect())
}

member!(
    bn_data_data_frame_select(
        frame: u64,
        rows_ptr: *const u8,
        rows_len: i32,
        rows_element: i32,
        columns_ptr: *const u8,
        columns_len: i32,
        columns_element: i32
    ) -> u64 = 0,
    op!("Select"),
    |ctx| {
        let rows = indices(rows_ptr, rows_len, rows_element)?;
        let columns = indices(columns_ptr, columns_len, columns_element)?;
        let selected = with_frame(ctx, frame, |source| {
            bn_core_data::select_dataframe(source, &rows, &columns)
        })?;
        publish(ctx, selected)
    }
);

member!(
    bn_data_data_frame_slice(
        frame: u64,
        start_row: i32,
        row_count: i32,
        start_column: i32,
        column_count: i32
    ) -> u64 = 0,
    op!("Slice"),
    |ctx| {
        let sliced = with_frame(ctx, frame, |source| {
            bn_core_data::slice_dataframe(
                source,
                i64::from(start_row),
                i64::from(row_count),
                i64::from(start_column),
                i64::from(column_count),
            )
        })?;
        publish(ctx, sliced)
    }
);

member!(
    bn_data_data_frame_transpose(frame: u64) -> u64 = 0,
    op!("Transpose"),
    |ctx| {
        let flipped = with_frame(ctx, frame, |source| {
            Ok(bn_core_data::transpose_dataframe(source, csv::render_value, |value| {
                StoredValue::String(value.into_bytes())
            }))
        })?;
        publish(ctx, flipped)
    }
);

// --- CSV (the I/O itself runs in BN, over FS.File) -----------------------------

const READ_CSV: Operation = txt::OP_READ_CSV;
const WRITE_CSV: Operation = txt::OP_WRITE_CSV;

void_member!(
    bn_data_native_check_separator(separator: *const c_char),
    READ_CSV,
    |ctx| csv::separator(text(ctx, separator)?).map(|_| ())
);

member!(
    bn_data_native_parse_csv(source: *const c_char, has_header: i32, separator: *const c_char)
        -> u64 = 0,
    READ_CSV,
    |ctx| {
        let separator = csv::separator(text(ctx, separator)?)?;
        let frame = csv::parse(text(ctx, source)?, has_header != 0, separator)?;
        publish(ctx, frame)
    }
);

member!(
    bn_data_native_format_csv(table: u64, write_header: i32, separator: *const c_char)
        -> *mut c_char = ptr::null_mut(),
    WRITE_CSV,
    |ctx| {
        let separator = csv::separator(text(ctx, separator)?)?;
        let output = with_frame(ctx, table, |source| {
            Ok(csv::format(source, write_header != 0, separator))
        })?;
        host_text(ctx, &output)
    }
);

/// The `Data.IO_FAILED` of a failed FS read or write, with the FS code and
/// message in `Cause` (`bndata.md`, "Errors").
fn io_failed(ctx: &bn_ctx, code: i32, message: *const c_char) -> DataFailure {
    let message = text(ctx, message).unwrap_or_default();
    DataFailure::IoFailed(bn_core_data::catalog::fill(
        "io.failed.cause",
        &[("code", &code), ("message", &message)],
    ))
}

member!(
    bn_data_native_read_failed(code: i32, message: *const c_char) -> u64 = 0,
    READ_CSV,
    |ctx| Err(io_failed(ctx, code, message))
);

void_member!(
    bn_data_native_write_failed(code: i32, message: *const c_char),
    WRITE_CSV,
    |ctx| Err(io_failed(ctx, code, message))
);
