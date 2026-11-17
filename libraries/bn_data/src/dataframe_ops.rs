//! Structural and transform operations for the C ABI `BNData.DataFrame`.

use bn_core_data::{
    DataFailure, DataFrameJoin, DataFrameJoinConfig, StoredValue, copy_dataframe_column,
    join_dataframes, select_dataframe, transpose_dataframe, zscore_column,
};
use std::ffi::c_char;

use crate::dataframe_abi::{
    BN_DATAFRAME_OK, BNDataFrameHandle, BNDataFrameStatus, failed, input_string, render_value,
    store_frame, with_frames,
};

pub(crate) fn same_stored_type(left: &StoredValue, right: &StoredValue) -> bool {
    std::mem::discriminant(left) == std::mem::discriminant(right)
}

pub(crate) fn is_missing(value: &StoredValue) -> bool {
    matches!(value, StoredValue::NotAvailable)
}

/// Appends rows and returns a new owning frame handle.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_append_rows(
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null() {
            return failed("BNData.DataFrame.AppendRows", &DataFailure::InvalidHandle);
        }
        let result = with_frames(|frames| {
            let (Some(left), Some(right)) = (frames.get(&left), frames.get(&right)) else {
                return Err(DataFailure::InvalidHandle);
            };
            bn_core_data::append_rows(left, right, is_missing, same_stored_type)
        });
        let frame = match result {
            Ok(frame) => frame,
            Err(failure) => return failed("BNData.DataFrame.AppendRows", &failure),
        };
        let handle = store_frame(frame);
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_frame = handle;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed("BNData.DataFrame.AppendRows", &DataFailure::InvalidHandle))
}

/// Appends columns and returns a new owning frame handle.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_append_columns(
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null() {
            return failed(
                "BNData.DataFrame.AppendColumns",
                &DataFailure::InvalidHandle,
            );
        }
        let result = with_frames(|frames| {
            let (Some(left), Some(right)) = (frames.get(&left), frames.get(&right)) else {
                return Err(DataFailure::InvalidHandle);
            };
            bn_core_data::append_columns(left, right)
        });
        let frame = match result {
            Ok(frame) => frame,
            Err(failure) => return failed("BNData.DataFrame.AppendColumns", &failure),
        };
        let handle = store_frame(frame);
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_frame = handle;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| {
        failed(
            "BNData.DataFrame.AppendColumns",
            &DataFailure::InvalidHandle,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_join(
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    left_key: *const c_char,
    right_key: *const c_char,
    kind: u32,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    if out_frame.is_null() {
        return failed("BNData.DataFrame.Join", &DataFailure::InvalidHandle);
    }
    let (Some(left_key), Some(right_key)) = (input_string(left_key), input_string(right_key))
    else {
        return failed("BNData.DataFrame.Join", &DataFailure::InvalidHandle);
    };
    let Some(join_kind) = [
        DataFrameJoin::Inner,
        DataFrameJoin::Left,
        DataFrameJoin::Right,
        DataFrameJoin::Full,
    ]
    .get(kind as usize)
    .copied() else {
        return failed("BNData.DataFrame.Join", &DataFailure::InvalidHandle);
    };
    let result = with_frames(|frames| {
        let (Some(left), Some(right)) = (frames.get(&left), frames.get(&right)) else {
            return Err(DataFailure::InvalidHandle);
        };
        let missing = StoredValue::NotAvailable;
        join_dataframes(
            left,
            right,
            &DataFrameJoinConfig {
                left_label: &left_key,
                right_label: &right_key,
                kind: join_kind,
                equals: |a, b| a == b,
                is_not_available: is_missing,
                not_available: &missing,
            },
        )
    });
    let result = match result {
        Ok(value) => value,
        Err(failure) => return failed("BNData.DataFrame.Join", &failure),
    };
    let handle = store_frame(result);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        out_frame.write(handle);
    }
    BN_DATAFRAME_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_convert_integer(
    frame: BNDataFrameHandle,
    name: *const c_char,
) -> BNDataFrameStatus {
    convert_text_column(frame, name, "BNData.DataFrame.ConvertToInteger", true)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_convert_float(
    frame: BNDataFrameHandle,
    name: *const c_char,
) -> BNDataFrameStatus {
    convert_text_column(frame, name, "BNData.DataFrame.ConvertToFloat", false)
}

/// `ConvertToInteger` / `ConvertToFloat` with the rule `bni` uses
/// (`dataframe::convert_cell`); only the cell representation differs.
fn convert_text_column(
    frame: BNDataFrameHandle,
    name: *const c_char,
    operation: &'static str,
    to_integer: bool,
) -> BNDataFrameStatus {
    let Some(name) = input_string(name) else {
        return failed(operation, &DataFailure::InvalidHandle);
    };
    let not_text = || bn_core_data::conversion_failed(&name);
    with_frames(|frames| {
        let Some(resource) = frames.get_mut(&frame) else {
            return failed(operation, &DataFailure::InvalidHandle);
        };
        let converted = bn_core_data::convert_dataframe_column(resource, &name, |value| {
            let StoredValue::String(bytes) = value else {
                return Err(not_text());
            };
            let text = std::str::from_utf8(bytes.as_slice()).map_err(|_| not_text())?;
            Ok(match bn_core_data::convert_cell(text, to_integer, &name)? {
                bn_core_data::ConvertedCell::Integer(number) => {
                    StoredValue::Integer(i64::from(number))
                }
                bn_core_data::ConvertedCell::Float(number) => StoredValue::Float(number),
                bn_core_data::ConvertedCell::NotAvailable => StoredValue::NotAvailable,
            })
        });
        converted.map_or_else(|failure| failed(operation, &failure), |()| BN_DATAFRAME_OK)
    })
}

/// Returns the number of rows in a frame.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_row_count(
    frame: BNDataFrameHandle,
    out_count: *mut u32,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_count.is_null() {
            return failed("BNData.DataFrame.RowCount", &DataFailure::InvalidHandle);
        }
        let Some(count) = with_frames(|frames| {
            frames.get(&frame).map(|resource| {
                resource
                    .columns
                    .first()
                    .map_or(0, |column| column.values.len())
            })
        }) else {
            return failed("BNData.DataFrame.RowCount", &DataFailure::InvalidHandle);
        };
        let Ok(count) = u32::try_from(count) else {
            return failed(
                "BNData.DataFrame.RowCount",
                &DataFailure::InvalidFormat("row count overflow".into()),
            );
        };
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_count = count;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed("BNData.DataFrame.RowCount", &DataFailure::InvalidHandle))
}

/// Returns the number of columns in a frame.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_column_count(
    frame: BNDataFrameHandle,
    out_count: *mut u32,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_count.is_null() {
            return failed("BNData.DataFrame.ColumnCount", &DataFailure::InvalidHandle);
        }
        let Some(count) =
            with_frames(|frames| frames.get(&frame).map(|resource| resource.columns.len()))
        else {
            return failed("BNData.DataFrame.ColumnCount", &DataFailure::InvalidHandle);
        };
        let Ok(count) = u32::try_from(count) else {
            return failed(
                "BNData.DataFrame.ColumnCount",
                &DataFailure::InvalidFormat("column count overflow".into()),
            );
        };
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_count = count;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed("BNData.DataFrame.ColumnCount", &DataFailure::InvalidHandle))
}

fn signed(bits: u32) -> i64 {
    i64::from(bits.cast_signed())
}

/// Selects rows and columns and returns a new owning frame handle.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_select(
    frame: BNDataFrameHandle,
    rows: *const u32,
    row_count: u32,
    columns: *const u32,
    column_count: u32,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null()
            || (row_count > 0 && rows.is_null())
            || (column_count > 0 && columns.is_null())
        {
            return failed("BNData.DataFrame.Select", &DataFailure::InvalidHandle);
        }
        let row_slice = if row_count == 0 {
            &[]
        } else {
            // SAFETY: the pointer and the length describe a buffer the caller allocated and keeps alive for this call.
            unsafe { std::slice::from_raw_parts(rows, usize::try_from(row_count).unwrap_or(0)) }
        };
        let column_slice = if column_count == 0 {
            &[]
        } else {
            // SAFETY: the pointer and the length describe a buffer the caller allocated and keeps alive for this call.
            unsafe {
                std::slice::from_raw_parts(columns, usize::try_from(column_count).unwrap_or(0))
            }
        };
        let row_indices = row_slice.iter().copied().map(signed).collect::<Vec<_>>();
        let column_indices = column_slice.iter().copied().map(signed).collect::<Vec<_>>();
        let result = with_frames(|frames| {
            let Some(source) = frames.get(&frame) else {
                return Err(DataFailure::InvalidHandle);
            };
            select_dataframe(source, &row_indices, &column_indices)
        });
        let result = match result {
            Ok(result) => result,
            Err(failure) => return failed("BNData.DataFrame.Select", &failure),
        };
        let handle = store_frame(result);
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_frame = handle;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed("BNData.DataFrame.Select", &DataFailure::InvalidHandle))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_slice(
    frame: BNDataFrameHandle,
    start_row: u32,
    row_count: u32,
    start_column: u32,
    column_count: u32,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    if out_frame.is_null() {
        return failed("BNData.DataFrame.Slice", &DataFailure::InvalidHandle);
    }
    let result = with_frames(|frames| {
        let Some(source) = frames.get(&frame) else {
            return Err(DataFailure::InvalidHandle);
        };
        bn_core_data::slice_dataframe(
            source,
            signed(start_row),
            signed(row_count),
            signed(start_column),
            signed(column_count),
        )
    });
    let result = match result {
        Ok(value) => value,
        Err(failure) => return failed("BNData.DataFrame.Slice", &failure),
    };
    let handle = store_frame(result);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        out_frame.write(handle);
    }
    BN_DATAFRAME_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_transpose(
    frame: BNDataFrameHandle,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    if out_frame.is_null() {
        return failed("BNData.DataFrame.Transpose", &DataFailure::InvalidHandle);
    }
    let result = with_frames(|frames| {
        frames
            .get(&frame)
            .cloned()
            .ok_or(DataFailure::InvalidHandle)
            .map(|source| {
                transpose_dataframe(&source, render_value, |value| {
                    StoredValue::String(value.into_bytes())
                })
            })
    });
    let result = match result {
        Ok(value) => value,
        Err(failure) => return failed("BNData.DataFrame.Transpose", &failure),
    };
    let handle = store_frame(result);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        out_frame.write(handle);
    }
    BN_DATAFRAME_OK
}

/// Computes a numeric z-score column and returns a new owning frame.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_zscore(
    frame: BNDataFrameHandle,
    name: *const c_char,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null() {
            return failed("BNData.DataFrame.ZScore", &DataFailure::InvalidHandle);
        }
        let Some(name) = input_string(name) else {
            return failed("BNData.DataFrame.ZScore", &DataFailure::InvalidHandle);
        };
        let result = with_frames(|frames| {
            let Some(source) = frames.get(&frame) else {
                return Err(DataFailure::InvalidHandle);
            };
            zscore_column(
                source,
                &name,
                |value| match value {
                    #[allow(clippy::cast_precision_loss)]
                    StoredValue::Integer(value) => Some(*value as f64),
                    StoredValue::Float(value) => Some(*value),
                    _ => None,
                },
                StoredValue::Float,
                &StoredValue::NotAvailable,
            )
        });
        let result = match result {
            Ok(result) => result,
            Err(failure) => return failed("BNData.DataFrame.ZScore", &failure),
        };
        let handle = store_frame(result);
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            out_frame.write(handle);
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed("BNData.DataFrame.ZScore", &DataFailure::InvalidHandle))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_copy_integer(
    frame: BNDataFrameHandle,
    name: *const c_char,
    target: *mut i32,
    length: u32,
) -> BNDataFrameStatus {
    if target.is_null() && length > 0 {
        return failed("BNData.DataFrame.CopyInteger", &DataFailure::InvalidHandle);
    }
    let Some(name) = input_string(name) else {
        return failed("BNData.DataFrame.CopyInteger", &DataFailure::InvalidHandle);
    };
    let result = with_frames(|frames| {
        let Some(source) = frames.get(&frame) else {
            return Err(DataFailure::InvalidHandle);
        };
        copy_dataframe_column(source, &name, length as usize, |value| match value {
            StoredValue::Integer(value) => bn_core_data::copy_integer_element(i128::from(*value)),
            _ => Err(DataFailure::TypeMismatch {
                expected: "INTEGER",
                column: name.clone(),
            }),
        })
    });
    match result {
        Ok(values) => {
            // SAFETY: target points to length i32 elements allocated by caller.
            unsafe {
                std::ptr::copy_nonoverlapping(values.as_ptr(), target, values.len());
            }
            BN_DATAFRAME_OK
        }
        Err(failure) => failed("BNData.DataFrame.CopyInteger", &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_copy_float(
    frame: BNDataFrameHandle,
    name: *const c_char,
    target: *mut f64,
    length: u32,
) -> BNDataFrameStatus {
    if target.is_null() && length > 0 {
        return failed("BNData.DataFrame.CopyFloat", &DataFailure::InvalidHandle);
    }
    let Some(name) = input_string(name) else {
        return failed("BNData.DataFrame.CopyFloat", &DataFailure::InvalidHandle);
    };
    let result = with_frames(|frames| {
        let Some(source) = frames.get(&frame) else {
            return Err(DataFailure::InvalidHandle);
        };
        copy_dataframe_column(source, &name, length as usize, |value| match value {
            StoredValue::Float(value) => Ok(*value),
            _ => Err(DataFailure::TypeMismatch {
                expected: "FLOAT",
                column: name.clone(),
            }),
        })
    });
    match result {
        Ok(values) => {
            // SAFETY: target points to length f64 elements allocated by caller.
            unsafe {
                std::ptr::copy_nonoverlapping(values.as_ptr(), target, values.len());
            }
            BN_DATAFRAME_OK
        }
        Err(failure) => failed("BNData.DataFrame.CopyFloat", &failure),
    }
}
