//! Stable C ABI for the structural `BNData.DataFrame` operations.

use bn_abi::bn_ctx;
use std::ffi::{c_char, c_void};
use std::sync::PoisonError;

pub use bn_core_data::{
    CellKind, ConvertedCell, DataFrameColumn, DataFrameJoin, DataFrameJoinConfig,
    DataFrameResource, DataProvider, FillCells, StandardDataProvider, StoredValue,
    add_dataframe_column, convert_cell, convert_dataframe_column, copy_dataframe_column,
    copy_integer_element, count_not_available, dataframe_reduce_column, drop_not_available,
    fill_not_available, frame_from_csv_rows, get_dataframe_cell, join_dataframes, select_dataframe,
    set_column_label, slice_dataframe, transpose_dataframe, zscore_column,
};
use bn_core_data::{DATAFRAME_ARC_CLASS, DataFailure, DataFramePayload, destroy_dataframe};

pub use bn_core_data::abi::BNDataFrameHandle;
/// The `int32_t` status of an export: 0 is success (the version-0 ABI).
pub(crate) type BNDataFrameStatus = i32;

pub(crate) const BN_DATAFRAME_OK: BNDataFrameStatus = 0;
pub(crate) const BN_DATAFRAME_INVALID_ARGUMENT: BNDataFrameStatus =
    bn_core_data::codes::INVALID_ARGUMENT;
pub const BN_DATAFRAME_NOT_FOUND: BNDataFrameStatus = bn_core_data::codes::NOT_FOUND;
pub const BN_DATAFRAME_TYPE_MISMATCH: BNDataFrameStatus = bn_core_data::codes::TYPE_MISMATCH;
pub const BN_DATAFRAME_OUT_OF_RANGE: BNDataFrameStatus = bn_core_data::codes::OUT_OF_RANGE;
pub const BN_DATAFRAME_IO_FAILED: BNDataFrameStatus = bn_core_data::codes::IO_FAILED;
pub const BN_DATAFRAME_INVALID_FORMAT: BNDataFrameStatus = bn_core_data::codes::INVALID_FORMAT;

pub const BN_DATAFRAME_INVALID_HANDLE: BNDataFrameStatus = BN_DATAFRAME_INVALID_ARGUMENT;
#[cfg(test)]
pub(crate) const BN_DATAFRAME_CONTRACT_ERROR: BNDataFrameStatus = BN_DATAFRAME_INVALID_ARGUMENT;
pub const BN_DATAFRAME_DUPLICATE_COLUMN: BNDataFrameStatus = BN_DATAFRAME_INVALID_ARGUMENT;
pub const BN_DATAFRAME_COLUMN_LENGTH_MISMATCH: BNDataFrameStatus = BN_DATAFRAME_INVALID_ARGUMENT;
pub const BN_DATAFRAME_POLICY_DENIED: BNDataFrameStatus = BN_DATAFRAME_IO_FAILED;

/// Reports `failure` on the call's context and returns its status.
pub(crate) fn failed(
    ctx: *const bn_ctx,
    operation: &str,
    failure: &DataFailure,
) -> BNDataFrameStatus {
    bn_abi::report_failure(
        ctx,
        failure.code(),
        operation,
        &failure.message(),
        &failure.cause(),
    )
}

type Frame = DataFrameResource<StoredValue>;

/// Destructor registered with the core ARC for `BNData.DataFrame` payloads.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_destroy(payload: *mut c_void) {
    destroy_dataframe(payload);
}

pub(crate) fn render_value(value: &StoredValue) -> String {
    match value {
        StoredValue::Boolean(v) => v.to_string(),
        StoredValue::Integer(v) => v.to_string(),
        StoredValue::Float(v) => v.to_string(),
        StoredValue::String(v) | StoredValue::Bytes(v) => String::from_utf8_lossy(v).into_owned(),
        StoredValue::Null => "NULL".into(),
        StoredValue::NotAvailable => "NA".into(),
        StoredValue::EndOfFile => "EOF".into(),
        StoredValue::Handle(v) => v.to_string(),
    }
}

/// Registers `frame` in the core ARC and returns its handle.
pub(crate) fn store_frame(ctx: *const bn_ctx, frame: Frame) -> BNDataFrameHandle {
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return 0;
    }
    let payload = Box::into_raw(Box::new(DataFramePayload::new(frame))).cast::<c_void>();
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_register = unsafe { (*host).arc_register };
    let id = arc_register(
        host_context,
        DATAFRAME_ARC_CLASS.as_ptr(),
        payload,
        Some(bn_rt_dataframe_destroy),
    );
    if id == 0 {
        destroy_dataframe(payload);
    }
    id
}

pub(crate) fn resolve_frame<'a>(
    ctx: *const bn_ctx,
    handle: BNDataFrameHandle,
) -> Option<&'a DataFramePayload> {
    if ctx.is_null() || handle == 0 {
        return None;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return None;
    }
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_resolve = unsafe { (*host).arc_resolve };
    let ptr = arc_resolve(host_context, handle, DATAFRAME_ARC_CLASS.as_ptr());
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `ptr` was registered for `DataFramePayload` under `DATAFRAME_ARC_CLASS`.
        Some(unsafe { &*ptr.cast::<DataFramePayload>() })
    }
}

pub(crate) fn with_frame<T>(
    ctx: *const bn_ctx,
    handle: BNDataFrameHandle,
    operation: impl FnOnce(&Frame) -> T,
) -> Option<T> {
    let payload = resolve_frame(ctx, handle)?;
    let guard = payload.lock().unwrap_or_else(PoisonError::into_inner);
    Some(operation(&guard))
}

pub(crate) fn with_frame_mut<T>(
    ctx: *const bn_ctx,
    handle: BNDataFrameHandle,
    operation: impl FnOnce(&mut Frame) -> T,
) -> Option<T> {
    let payload = resolve_frame(ctx, handle)?;
    let mut guard = payload.lock().unwrap_or_else(PoisonError::into_inner);
    Some(operation(&mut guard))
}

pub(crate) fn with_two_frames<T>(
    ctx: *const bn_ctx,
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    operation: impl FnOnce(&Frame, &Frame) -> T,
) -> Option<T> {
    let left_payload = resolve_frame(ctx, left)?;
    let right_payload = resolve_frame(ctx, right)?;
    if std::ptr::eq(left_payload, right_payload) {
        let guard = left_payload.lock().unwrap_or_else(PoisonError::into_inner);
        Some(operation(&guard, &guard))
    } else {
        let left_guard = left_payload.lock().unwrap_or_else(PoisonError::into_inner);
        let right_guard = right_payload.lock().unwrap_or_else(PoisonError::into_inner);
        Some(operation(&left_guard, &right_guard))
    }
}

pub(crate) fn input_string(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    bn_rt::string::string_text(pointer)
}

fn add_column(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    values: Vec<StoredValue>,
    op_name: &str,
) -> BNDataFrameStatus {
    let Some(name) = input_string(name) else {
        return failed(ctx, op_name, &DataFailure::InvalidHandle);
    };
    with_frame_mut(ctx, frame, |frame| {
        add_dataframe_column(frame, name, values).map_or_else(
            |failure| failed(ctx, op_name, &failure),
            |()| BN_DATAFRAME_OK,
        )
    })
    .unwrap_or_else(|| failed(ctx, op_name, &DataFailure::InvalidHandle))
}

pub(crate) unsafe fn read_integer_vector(ptr: *const u8, len: i32, elem_code: i32) -> Vec<i64> {
    if ptr.is_null() || len <= 0 {
        return Vec::new();
    }
    let count = len as usize;
    match elem_code {
        0 => (0..count)
            .map(|i| unsafe { ptr.add(i).cast::<u8>().read_unaligned() as i64 })
            .collect(),
        1 => (0..count)
            .map(|i| unsafe { ptr.add(i).cast::<i8>().read_unaligned() as i64 })
            .collect(),
        2 => (0..count)
            .map(|i| unsafe { ptr.add(i * 2).cast::<i16>().read_unaligned() as i64 })
            .collect(),
        3 => (0..count)
            .map(|i| unsafe { ptr.add(i * 4).cast::<i32>().read_unaligned() as i64 })
            .collect(),
        4 => (0..count)
            .map(|i| unsafe { ptr.add(i * 8).cast::<i64>().read_unaligned() })
            .collect(),
        5 => (0..count)
            .map(|i| unsafe { ptr.add(i * 2).cast::<u16>().read_unaligned() as i64 })
            .collect(),
        6 => (0..count)
            .map(|i| unsafe { ptr.add(i * 4).cast::<u32>().read_unaligned() as i64 })
            .collect(),
        7 => (0..count)
            .map(|i| unsafe { ptr.add(i * 8).cast::<u64>().read_unaligned() as i64 })
            .collect(),
        _ => (0..count)
            .map(|i| unsafe { ptr.add(i * 8).cast::<i64>().read_unaligned() })
            .collect(),
    }
}

unsafe fn read_float_vector(ptr: *const u8, len: i32, elem_code: i32) -> Vec<f64> {
    if ptr.is_null() || len <= 0 {
        return Vec::new();
    }
    let count = len as usize;
    if elem_code == 8 {
        (0..count)
            .map(|i| unsafe { ptr.add(i * 4).cast::<f32>().read_unaligned() as f64 })
            .collect()
    } else {
        (0..count)
            .map(|i| unsafe { ptr.add(i * 8).cast::<f64>().read_unaligned() })
            .collect()
    }
}

unsafe fn read_boolean_vector(ptr: *const u8, len: i32) -> Vec<bool> {
    if ptr.is_null() || len <= 0 {
        return Vec::new();
    }
    let count = len as usize;
    (0..count).map(|i| unsafe { *ptr.add(i) != 0 }).collect()
}

unsafe fn read_string_vector(ptr: *const u8, len: i32) -> Vec<String> {
    if ptr.is_null() || len <= 0 {
        return Vec::new();
    }
    let count = len as usize;
    let ptr_slice = unsafe { std::slice::from_raw_parts(ptr.cast::<*const c_char>(), count) };
    ptr_slice
        .iter()
        .map(|&p| input_string(p).unwrap_or_default())
        .collect()
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_new(ctx: *const bn_ctx) -> u64 {
    store_frame(
        ctx,
        DataFrameResource {
            columns: Vec::new(),
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_add_integer(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    ptr: *const u8,
    len: i32,
    elem_code: i32,
) -> BNDataFrameStatus {
    if len < 0 || (len > 0 && ptr.is_null()) {
        return failed(
            ctx,
            "BNData.DataFrame.AddIntegerColumn",
            &DataFailure::InvalidHandle,
        );
    }
    let values = unsafe { read_integer_vector(ptr, len, elem_code) }
        .into_iter()
        .map(StoredValue::Integer)
        .collect();
    add_column(
        ctx,
        frame,
        name,
        values,
        "BNData.DataFrame.AddIntegerColumn",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_add_float(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    ptr: *const u8,
    len: i32,
    elem_code: i32,
) -> BNDataFrameStatus {
    if len < 0 || (len > 0 && ptr.is_null()) {
        return failed(
            ctx,
            "BNData.DataFrame.AddFloatColumn",
            &DataFailure::InvalidHandle,
        );
    }
    let values = unsafe { read_float_vector(ptr, len, elem_code) }
        .into_iter()
        .map(StoredValue::Float)
        .collect();
    add_column(ctx, frame, name, values, "BNData.DataFrame.AddFloatColumn")
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_add_boolean(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    ptr: *const u8,
    len: i32,
    _elem_code: i32,
) -> BNDataFrameStatus {
    if len < 0 || (len > 0 && ptr.is_null()) {
        return failed(
            ctx,
            "BNData.DataFrame.AddBooleanColumn",
            &DataFailure::InvalidHandle,
        );
    }
    let values = unsafe { read_boolean_vector(ptr, len) }
        .into_iter()
        .map(StoredValue::Boolean)
        .collect();
    add_column(
        ctx,
        frame,
        name,
        values,
        "BNData.DataFrame.AddBooleanColumn",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_add_string(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    ptr: *const u8,
    len: i32,
    _elem_code: i32,
) -> BNDataFrameStatus {
    if len < 0 || (len > 0 && ptr.is_null()) {
        return failed(
            ctx,
            "BNData.DataFrame.AddStringColumn",
            &DataFailure::InvalidHandle,
        );
    }
    let values = unsafe { read_string_vector(ptr, len) }
        .into_iter()
        .map(|s| StoredValue::String(s.into_bytes()))
        .collect();
    add_column(ctx, frame, name, values, "BNData.DataFrame.AddStringColumn")
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_set_label(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    old_label: *const c_char,
    new_label: *const c_char,
) -> BNDataFrameStatus {
    let (Some(old_label), Some(new_label)) = (input_string(old_label), input_string(new_label))
    else {
        return failed(
            ctx,
            "BNData.DataFrame.SetLabel",
            &DataFailure::InvalidHandle,
        );
    };
    with_frame_mut(ctx, frame, |frame| {
        set_column_label(frame, &old_label, &new_label).map_or_else(
            |failure| failed(ctx, "BNData.DataFrame.SetLabel", &failure),
            |()| BN_DATAFRAME_OK,
        )
    })
    .unwrap_or_else(|| {
        failed(
            ctx,
            "BNData.DataFrame.SetLabel",
            &DataFailure::InvalidHandle,
        )
    })
}

fn cell(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    row: i64,
    name: *const c_char,
) -> Result<StoredValue, DataFailure> {
    let Some(name) = input_string(name) else {
        return Err(DataFailure::InvalidHandle);
    };
    let Ok(row_idx) = usize::try_from(row) else {
        return Err(DataFailure::RowIndexOutOfRange { row, count: 0 });
    };
    with_frame(ctx, frame, |frame| {
        get_dataframe_cell(frame, &name, row_idx).cloned()
    })
    .unwrap_or(Err(DataFailure::InvalidHandle))
}

macro_rules! get_scalar {
    ($name:ident, $output:ty, $variant:ident, $method:literal, $expected:literal) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(
            ctx: *const bn_ctx,
            frame: BNDataFrameHandle,
            row: i64,
            name: *const c_char,
            out: *mut $output,
            out_na: *mut u8,
        ) -> BNDataFrameStatus {
            if out.is_null() || out_na.is_null() {
                return failed(
                    ctx,
                    concat!("BNData.DataFrame.", $method),
                    &DataFailure::InvalidHandle,
                );
            }
            match cell(ctx, frame, row, name) {
                // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
                Ok(StoredValue::$variant(value)) => unsafe {
                    out.write(value as $output);
                    out_na.write(0);
                    BN_DATAFRAME_OK
                },
                // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
                Ok(StoredValue::NotAvailable | StoredValue::Null) => unsafe {
                    out_na.write(1);
                    BN_DATAFRAME_OK
                },
                Ok(_) => {
                    let col_name = input_string(name).unwrap_or_default();
                    failed(
                        ctx,
                        concat!("BNData.DataFrame.", $method),
                        &DataFailure::TypeMismatch {
                            expected: $expected,
                            column: col_name,
                        },
                    )
                }
                Err(failure) => failed(ctx, concat!("BNData.DataFrame.", $method), &failure),
            }
        }
    };
}

get_scalar!(
    bn_rt_dataframe_get_integer,
    i64,
    Integer,
    "GetInteger",
    "INTEGER"
);
get_scalar!(bn_rt_dataframe_get_float, f64, Float, "GetFloat", "FLOAT");

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_get_boolean(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    row: i64,
    name: *const c_char,
    out: *mut i32,
    out_na: *mut u8,
) -> BNDataFrameStatus {
    if out.is_null() || out_na.is_null() {
        return failed(
            ctx,
            "BNData.DataFrame.GetBoolean",
            &DataFailure::InvalidHandle,
        );
    }
    match cell(ctx, frame, row, name) {
        Ok(StoredValue::Boolean(val)) => unsafe {
            out.write(if val { 1 } else { 0 });
            out_na.write(0);
            BN_DATAFRAME_OK
        },
        Ok(StoredValue::NotAvailable | StoredValue::Null) => unsafe {
            out_na.write(1);
            BN_DATAFRAME_OK
        },
        Ok(_) => {
            let col_name = input_string(name).unwrap_or_default();
            failed(
                ctx,
                "BNData.DataFrame.GetBoolean",
                &DataFailure::TypeMismatch {
                    expected: "BOOLEAN",
                    column: col_name,
                },
            )
        }
        Err(failure) => failed(ctx, "BNData.DataFrame.GetBoolean", &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_get_string(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    row: i64,
    name: *const c_char,
    out: *mut *mut c_char,
    out_na: *mut u8,
) -> BNDataFrameStatus {
    if out.is_null() || out_na.is_null() {
        return failed(
            ctx,
            "BNData.DataFrame.GetString",
            &DataFailure::InvalidHandle,
        );
    }
    match cell(ctx, frame, row, name) {
        Ok(StoredValue::String(value) | StoredValue::Bytes(value)) => {
            let value = bn_rt::text_abi::owned_c_string(&value);
            if value.is_null() {
                return failed(
                    ctx,
                    "BNData.DataFrame.GetString",
                    &DataFailure::InvalidFormat("out of memory".into()),
                );
            }
            // SAFETY: `out` and `out_na` were checked non-null and point at writable caller slots.
            unsafe { out.write(value) };
            // SAFETY: as above.
            unsafe { out_na.write(0) };
            BN_DATAFRAME_OK
        }
        Ok(StoredValue::NotAvailable | StoredValue::Null) => {
            // SAFETY: `out` and `out_na` were checked non-null and point at writable caller slots.
            unsafe { out.write(std::ptr::null_mut()) };
            // SAFETY: as above.
            unsafe { out_na.write(1) };
            BN_DATAFRAME_OK
        }
        Ok(_) => {
            let col_name = input_string(name).unwrap_or_default();
            failed(
                ctx,
                "BNData.DataFrame.GetString",
                &DataFailure::TypeMismatch {
                    expected: "STRING",
                    column: col_name,
                },
            )
        }
        Err(failure) => failed(ctx, "BNData.DataFrame.GetString", &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_reduce(
    ctx: *const bn_ctx,

    frame: BNDataFrameHandle,
    name: *const c_char,
    operation: u32,
    out: *mut f64,
    out_na: *mut u8,
) -> BNDataFrameStatus {
    let Some(method) = [
        "Mean",
        "Median",
        "Quartile1",
        "Quartile3",
        "Mode",
        "Stdev",
        "Variance",
        "Range",
        "Min",
        "Max",
    ]
    .get(operation as usize) else {
        return failed(ctx, "BNData.DataFrame.Reduce", &DataFailure::InvalidHandle);
    };
    let op_name = format!("BNData.DataFrame.{method}");
    if out.is_null() || out_na.is_null() {
        return failed(ctx, &op_name, &DataFailure::InvalidHandle);
    }
    let Some(name) = input_string(name) else {
        return failed(ctx, &op_name, &DataFailure::InvalidHandle);
    };
    let result = with_frame(ctx, frame, |frame| {
        dataframe_reduce_column(frame, &name, method, |value| match value {
            #[allow(clippy::cast_precision_loss)]
            StoredValue::Integer(value) => Ok(Some(*value as f64)),
            StoredValue::Float(value) => Ok(Some(*value)),
            StoredValue::NotAvailable => Ok(None),
            _ => Err(DataFailure::NonNumericColumn(name.clone())),
        })
    })
    .unwrap_or(Err(DataFailure::InvalidHandle));
    match result {
        Ok(bn_core_math::Reduction::Float(value)) => {
            // SAFETY: `out` and `out_na` were checked non-null and point at writable caller slots.
            unsafe { out.write(value) };
            // SAFETY: as above.
            unsafe { out_na.write(0) };
            BN_DATAFRAME_OK
        }
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        Ok(bn_core_math::Reduction::Na) => unsafe {
            out_na.write(1);
            BN_DATAFRAME_OK
        },
        Err(failure) => failed(ctx, &op_name, &failure),
    }
}

macro_rules! dataframe_stat {
    ($fn_name:ident, $op_idx:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $fn_name(
            ctx: *const bn_ctx,
            frame: BNDataFrameHandle,
            name: *const c_char,
            out: *mut f64,
        ) -> BNDataFrameStatus {
            let mut na: u8 = 0;
            bn_rt_dataframe_reduce(ctx, frame, name, $op_idx, out, &mut na)
        }
    };
}

dataframe_stat!(bn_rt_dataframe_mean, 0);
dataframe_stat!(bn_rt_dataframe_median, 1);
dataframe_stat!(bn_rt_dataframe_quartile1, 2);
dataframe_stat!(bn_rt_dataframe_quartile3, 3);
dataframe_stat!(bn_rt_dataframe_stdev, 5);
dataframe_stat!(bn_rt_dataframe_variance, 6);
dataframe_stat!(bn_rt_dataframe_range, 7);
dataframe_stat!(bn_rt_dataframe_min, 8);
dataframe_stat!(bn_rt_dataframe_max, 9);

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_mode(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    out: *mut f64,
    out_na: *mut u8,
) -> BNDataFrameStatus {
    bn_rt_dataframe_reduce(ctx, frame, name, 4, out, out_na)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_column_name(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    index: i64,
    out: *mut *mut c_char,
) -> BNDataFrameStatus {
    if out.is_null() {
        return failed(
            ctx,
            "BNData.DataFrame.ColumnName",
            &DataFailure::InvalidHandle,
        );
    }
    let Ok(idx) = usize::try_from(index) else {
        return failed(
            ctx,
            "BNData.DataFrame.ColumnName",
            &DataFailure::ColumnIndexOutOfRange {
                column: index,
                count: 0,
            },
        );
    };
    let result = with_frame(ctx, frame, |source| {
        bn_core_data::column_name(source, idx)
            .map(str::to_owned)
            .map_err(|_| DataFailure::ColumnIndexOutOfRange {
                column: index,
                count: source.columns.len(),
            })
    })
    .unwrap_or(Err(DataFailure::InvalidHandle));
    match result {
        Ok(name) => {
            let c_str = bn_rt::text_abi::owned_c_string(name.as_bytes());
            if c_str.is_null() {
                return failed(
                    ctx,
                    "BNData.DataFrame.ColumnName",
                    &DataFailure::InvalidFormat("out of memory".into()),
                );
            }
            unsafe {
                out.write(c_str);
            }
            BN_DATAFRAME_OK
        }
        Err(failure) => failed(ctx, "BNData.DataFrame.ColumnName", &failure),
    }
}

pub use crate::dataframe_csv::{bn_rt_dataframe_read_csv, bn_rt_dataframe_write_csv};
pub use crate::dataframe_ops::{
    bn_rt_dataframe_append_columns, bn_rt_dataframe_append_rows, bn_rt_dataframe_column_count,
    bn_rt_dataframe_convert_float, bn_rt_dataframe_convert_integer, bn_rt_dataframe_copy_float,
    bn_rt_dataframe_copy_integer, bn_rt_dataframe_full_join, bn_rt_dataframe_join,
    bn_rt_dataframe_left_join, bn_rt_dataframe_right_join, bn_rt_dataframe_row_count,
    bn_rt_dataframe_select, bn_rt_dataframe_slice, bn_rt_dataframe_transpose,
    bn_rt_dataframe_zscore,
};

#[cfg(test)]
#[path = "dataframe_csv_tests.rs"]
mod csv_tests;

#[cfg(test)]
#[path = "dataframe_abi_tests.rs"]
mod tests;
