//! Stable C ABI for the structural `BNData.DataFrame` operations.

use bn_abi::bn_ctx;
use std::collections::HashMap;
use std::ffi::c_char;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::counted::{Counted, Release};
use bn_core_data::DataFailure;
pub use bn_core_data::{
    CellKind, ConvertedCell, DataFrameColumn, DataFrameJoin, DataFrameJoinConfig,
    DataFrameResource, DataProvider, FillCells, StandardDataProvider, StoredValue,
    add_dataframe_column, convert_cell, convert_dataframe_column, copy_dataframe_column,
    copy_integer_element, count_not_available, dataframe_reduce_column, drop_not_available,
    fill_not_available, frame_from_csv_rows, get_dataframe_cell, join_dataframes, select_dataframe,
    set_column_label, slice_dataframe, transpose_dataframe, zscore_column,
};

pub use bn_core_data::abi::{
    BNDataFrameColumnView, BNDataFrameHandle, BNValue, BNValueBytes, BNValueKind, BNValuePayload,
};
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
pub(crate) const BN_DATAFRAME_CONTRACT_ERROR: BNDataFrameStatus = BN_DATAFRAME_INVALID_ARGUMENT;
pub const BN_DATAFRAME_DUPLICATE_COLUMN: BNDataFrameStatus = BN_DATAFRAME_INVALID_ARGUMENT;
pub const BN_DATAFRAME_COLUMN_LENGTH_MISMATCH: BNDataFrameStatus = BN_DATAFRAME_INVALID_ARGUMENT;
pub const BN_DATAFRAME_POLICY_DENIED: BNDataFrameStatus = BN_DATAFRAME_IO_FAILED;

/// Reports `failure` on this thread's runtime report: for the C ABI that one
/// library calls in another (`bn_rt_dataframe_create`), which carries no
/// context of its own.
pub(crate) fn failed_on_thread(operation: &str, failure: &DataFailure) -> BNDataFrameStatus {
    bn_rt::set_error_report(
        failure.code(),
        operation,
        failure.message(),
        failure.cause(),
    );
    failure.code()
}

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

/// Maximum allowed byte length for column names passed across the C ABI.
pub(crate) const MAX_COLUMN_NAME_LENGTH: usize = 256;

type Frame = DataFrameResource<StoredValue>;

pub fn register_frame_columns(columns: Vec<DataFrameColumn<StoredValue>>) -> BNDataFrameHandle {
    store_frame(DataFrameResource { columns })
}

#[must_use]
pub fn get_frame_columns(handle: BNDataFrameHandle) -> Option<Vec<DataFrameColumn<StoredValue>>> {
    with_frames(|frames| frames.get(&handle).map(|f| f.columns.clone()))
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

/// The frames of the module copy that runs on this thread (`bn_core_copy`):
/// a task's are freed when the task ends.
struct Registry {
    next: AtomicU64,
    frames: Mutex<Counted<Frame>>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            next: AtomicU64::new(1),
            frames: Mutex::new(Counted::default()),
        }
    }
}

fn registry() -> std::sync::Arc<Registry> {
    bn_core_copy::table::<Registry>()
}

/// Stores `frame` under a new handle with one holder, count and frame in one
/// step.
pub(crate) fn store_frame(frame: Frame) -> BNDataFrameHandle {
    let reg = registry();
    let handle = reg.next.fetch_add(1, Ordering::Relaxed);
    reg.frames
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(handle, frame);
    handle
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
    with_frames(|frames| {
        let Some(frame) = frames.get_mut(&frame) else {
            return failed(ctx, op_name, &DataFailure::InvalidHandle);
        };
        add_dataframe_column(frame, name, values).map_or_else(
            |failure| failed(ctx, op_name, &failure),
            |()| BN_DATAFRAME_OK,
        )
    })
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
pub extern "C" fn bn_rt_dataframe_new(_ctx: *const bn_ctx) -> u64 {
    store_frame(DataFrameResource {
        columns: Vec::new(),
    })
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
    with_frames(|frames| {
        let Some(frame) = frames.get_mut(&frame) else {
            return failed(
                ctx,
                "BNData.DataFrame.SetLabel",
                &DataFailure::InvalidHandle,
            );
        };
        set_column_label(frame, &old_label, &new_label).map_or_else(
            |failure| failed(ctx, "BNData.DataFrame.SetLabel", &failure),
            |()| BN_DATAFRAME_OK,
        )
    })
}

fn cell(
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
    with_frames(|frames| {
        let frame = frames.get(&frame).ok_or(DataFailure::InvalidHandle)?;
        get_dataframe_cell(frame, &name, row_idx).cloned()
    })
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
            match cell(frame, row, name) {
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
    match cell(frame, row, name) {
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
    match cell(frame, row, name) {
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
    let result = with_frames(|frames| {
        let frame = frames.get(&frame).ok_or(DataFailure::InvalidHandle)?;
        dataframe_reduce_column(frame, &name, method, |value| match value {
            #[allow(clippy::cast_precision_loss)]
            StoredValue::Integer(value) => Ok(Some(*value as f64)),
            StoredValue::Float(value) => Ok(Some(*value)),
            StoredValue::NotAvailable => Ok(None),
            _ => Err(DataFailure::NonNumericColumn(name.clone())),
        })
    });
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
    let result = with_frames(|frames| {
        let Some(source) = frames.get(&frame) else {
            return Err(DataFailure::InvalidHandle);
        };
        bn_core_data::column_name(source, idx)
            .map(str::to_owned)
            .map_err(|_| DataFailure::ColumnIndexOutOfRange {
                column: index,
                count: source.columns.len(),
            })
    });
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

pub(crate) fn with_frames<T>(
    operation: impl FnOnce(&mut HashMap<BNDataFrameHandle, Frame>) -> T,
) -> T {
    operation(
        &mut registry()
            .frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values,
    )
}

pub(crate) fn add_integer_column_storage(
    frame: BNDataFrameHandle,
    name: &str,
    length: u32,
) -> Result<u32, BNDataFrameStatus> {
    with_frames(|frames| {
        let Some(resource) = frames.get_mut(&frame) else {
            return Err(failed_on_thread(
                "BNData.DataFrame.AddIntegerColumn",
                &DataFailure::InvalidHandle,
            ));
        };
        let index = u32::try_from(resource.columns.len()).map_err(|_| {
            failed_on_thread(
                "BNData.DataFrame.AddIntegerColumn",
                &DataFailure::InvalidFormat("column count overflow".into()),
            )
        })?;
        add_dataframe_column(
            resource,
            name.to_owned(),
            vec![StoredValue::Integer(0); usize::try_from(length).unwrap_or(0)],
        )
        .map_err(|failure| failed_on_thread("BNData.DataFrame.AddIntegerColumn", &failure))?;
        Ok(index)
    })
}

pub(crate) fn set_integer_cell_storage(
    frame: BNDataFrameHandle,
    column: u32,
    row: u32,
    value: i64,
) -> BNDataFrameStatus {
    with_frames(|frames| {
        let Some(resource) = frames.get_mut(&frame) else {
            return failed_on_thread(
                "BNData.DataFrame.SetIntegerCell",
                &DataFailure::InvalidHandle,
            );
        };
        let Some(cell) = resource
            .columns
            .get_mut(usize::try_from(column).unwrap_or(usize::MAX))
            .and_then(|column| {
                column
                    .values
                    .get_mut(usize::try_from(row).unwrap_or(usize::MAX))
            })
        else {
            return failed_on_thread(
                "BNData.DataFrame.SetIntegerCell",
                &DataFailure::RowIndexOutOfRange {
                    row: i64::from(row),
                    count: resource.columns.first().map_or(0, |c| c.values.len()),
                },
            );
        };
        *cell = StoredValue::Integer(value);
        BN_DATAFRAME_OK
    })
}

pub(crate) fn column_name_storage(
    frame: BNDataFrameHandle,
    index: u32,
) -> Result<String, BNDataFrameStatus> {
    with_frames(|frames| {
        let Some(resource) = frames.get(&frame) else {
            return Err(failed_on_thread(
                "BNData.DataFrame.ColumnName",
                &DataFailure::InvalidHandle,
            ));
        };
        bn_core_data::column_name(resource, usize::try_from(index).unwrap_or(usize::MAX))
            .map(str::to_owned)
            .map_err(|_| {
                failed_on_thread(
                    "BNData.DataFrame.ColumnName",
                    &DataFailure::ColumnIndexOutOfRange {
                        column: i64::from(index),
                        count: resource.columns.len(),
                    },
                )
            })
    })
}

#[allow(unsafe_code)]
// SAFETY: the caller meets the precondition on this function; an AVX2 kernel runs only after the runtime feature check.
unsafe fn copy_value(value: &BNValue) -> Option<StoredValue> {
    // Validate value.kind range before inspecting union payload to avoid UB on hostile/uninitialized FFI values.
    // We read the raw 4-byte discriminant at value's address.
    // SAFETY: this match arm is the active field of the C union, and the kind was range-checked before the read.
    let raw_kind = unsafe { *std::ptr::from_ref::<BNValue>(value).cast::<u32>() };
    if raw_kind > (BNValueKind::EndOfFile as u32) {
        return None;
    }
    match value.kind {
        BNValueKind::Boolean => {
            // SAFETY: this match arm is the active field of the C union, and the kind was range-checked before the read.
            Some(StoredValue::Boolean(unsafe { value.payload.boolean != 0 }))
        }
        BNValueKind::Integer => {
            // SAFETY: this match arm is the active field of the C union, and the kind was range-checked before the read.
            Some(StoredValue::Integer(unsafe { value.payload.integer }))
        }
        BNValueKind::Float => {
            // SAFETY: this match arm is the active field of the C union, and the kind was range-checked before the read.
            Some(StoredValue::Float(unsafe { value.payload.floating }))
        }
        BNValueKind::String | BNValueKind::Bytes => {
            // SAFETY: this match arm is the active field of the C union, and the kind was range-checked before the read.
            let bytes = unsafe { value.payload.bytes };
            if bytes.length > 0 && bytes.data.is_null() {
                return None;
            }
            let copied = if bytes.length == 0 {
                Vec::new()
            } else {
                // SAFETY: the pointer and the length describe a buffer the caller allocated and keeps alive for this call.
                unsafe {
                    std::slice::from_raw_parts(bytes.data, usize::try_from(bytes.length).ok()?)
                }
                .to_vec()
            };
            if value.kind == BNValueKind::String {
                Some(StoredValue::String(copied))
            } else {
                Some(StoredValue::Bytes(copied))
            }
        }
        BNValueKind::Null => Some(StoredValue::Null),
        BNValueKind::NotAvailable => Some(StoredValue::NotAvailable),
        BNValueKind::EndOfFile => Some(StoredValue::EndOfFile),
        BNValueKind::Handle => {
            // SAFETY: the caller meets the precondition on this function; an AVX2 kernel runs only after the runtime feature check.
            Some(StoredValue::Handle(unsafe { value.payload.handle }))
        }
    }
}

#[allow(unsafe_code)]
// SAFETY: the caller meets the precondition on this function; an AVX2 kernel runs only after the runtime feature check.
unsafe fn copy_column(view: &BNDataFrameColumnView) -> Option<DataFrameColumn<StoredValue>> {
    if view.name.is_null() || (view.length > 0 && view.values.is_null()) {
        return None;
    }
    // The name is a NUL-terminated C string of unknown allocation size: read
    // it one byte at a time and stop at its terminator, never past it. A
    // slice of the whole bound would read beyond a short name's allocation.
    let start = view.name.cast::<u8>();
    let name_bytes = (0..=MAX_COLUMN_NAME_LENGTH)
        .map(|offset| {
            let byte = start.wrapping_add(offset);
            // SAFETY: every byte up to and including the terminator belongs to
            // the caller's string; the scan stops at the first NUL.
            unsafe { byte.read() }
        })
        .take_while(|&byte| byte != 0)
        .collect::<Vec<u8>>();
    if name_bytes.len() > MAX_COLUMN_NAME_LENGTH {
        return None;
    }
    let name = String::from_utf8(name_bytes).ok()?;
    let values = if view.length == 0 {
        Vec::new()
    } else {
        // SAFETY: the pointer and the length describe a buffer the caller allocated and keeps alive for this call.
        unsafe { std::slice::from_raw_parts(view.values, usize::try_from(view.length).ok()?) }
            .iter()
            // SAFETY: the callee checks the kind and the pointers before it reads them.
            .map(|value| unsafe { copy_value(value) })
            .collect::<Option<Vec<_>>>()?
    };
    Some(DataFrameColumn { name, values })
}

/// Creates a frame by copying borrowed column views into the runtime registry.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_create(
    columns: *const BNDataFrameColumnView,
    column_count: u32,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null() || (column_count > 0 && columns.is_null()) {
            return failed_on_thread("BNData.DataFrame.Create", &DataFailure::InvalidHandle);
        }
        let views = if column_count == 0 {
            &[]
        } else {
            // SAFETY: the pointer and the length describe a buffer the caller allocated and keeps alive for this call.
            unsafe {
                std::slice::from_raw_parts(columns, usize::try_from(column_count).unwrap_or(0))
            }
        };
        let Some(columns) = views
            .iter()
            // SAFETY: the callee checks the kind and the pointers before it reads them.
            .map(|view| unsafe { copy_column(view) })
            .collect::<Option<Vec<_>>>()
        else {
            return failed_on_thread(
                "BNData.DataFrame.Create",
                &DataFailure::InvalidArgument("invalid column view".into()),
            );
        };
        let handle = store_frame(DataFrameResource { columns });
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_frame = handle;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed_on_thread("BNData.DataFrame.Create", &DataFailure::InvalidHandle))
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

/// One more binding holds the frame behind `frame` (a copy). Handle 0 is
/// the error case of `DataFrame OR Error`, which holds no frame.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_retain(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
) -> BNDataFrameStatus {
    if frame == 0 {
        return BN_DATAFRAME_OK;
    }
    let held = registry()
        .frames
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(frame);
    if held {
        BN_DATAFRAME_OK
    } else {
        failed(
            ctx,
            bn_core_data::catalog::text("msg.bndata_dataframe_retain"),
            &DataFailure::InvalidHandle,
        )
    }
}

/// Closes a frame handle. Decrements reference count, freeing the frame when
/// reaching 0. Handle 0 is the error case of `DataFrame OR Error`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_close(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
) -> BNDataFrameStatus {
    if frame == 0 {
        return BN_DATAFRAME_OK;
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let released = registry()
            .frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .release(frame);
        if matches!(released, Release::Unknown) {
            return failed(ctx, "BNData.DataFrame.Close", &DataFailure::InvalidHandle);
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed(ctx, "BNData.DataFrame.Close", &DataFailure::InvalidHandle))
}

#[cfg(test)]
#[path = "dataframe_csv_tests.rs"]
mod csv_tests;

#[cfg(test)]
#[path = "dataframe_abi_tests.rs"]
mod tests;
