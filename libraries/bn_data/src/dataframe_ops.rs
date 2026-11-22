//! Structural and transform operations for the C ABI `BNData.DataFrame`.

use bn_abi::bn_ctx;
use bn_core_data::{
    DataFailure, DataFrameJoin, DataFrameJoinConfig, StoredValue, copy_dataframe_column,
    join_dataframes, select_dataframe, transpose_dataframe, zscore_column,
};
use std::ffi::c_char;

use crate::dataframe_abi::{
    BN_DATAFRAME_OK, BNDataFrameHandle, BNDataFrameStatus, failed, input_string, render_value,
    store_frame, with_frame, with_frame_mut, with_two_frames,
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
    ctx: *const bn_ctx,
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null() {
            return failed(
                ctx,
                "BNData.DataFrame.AppendRows",
                &DataFailure::InvalidHandle,
            );
        }
        let result = with_two_frames(ctx, left, right, |left, right| {
            bn_core_data::append_rows(left, right, is_missing, same_stored_type)
        })
        .unwrap_or(Err(DataFailure::InvalidHandle));
        let frame = match result {
            Ok(frame) => frame,
            Err(failure) => return failed(ctx, "BNData.DataFrame.AppendRows", &failure),
        };
        let handle = store_frame(ctx, frame);
        if handle == 0 {
            return failed(
                ctx,
                "BNData.DataFrame.AppendRows",
                &DataFailure::InvalidHandle,
            );
        }
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_frame = handle;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| {
        failed(
            ctx,
            "BNData.DataFrame.AppendRows",
            &DataFailure::InvalidHandle,
        )
    })
}

/// Appends columns and returns a new owning frame handle.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_append_columns(
    ctx: *const bn_ctx,
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null() {
            return failed(
                ctx,
                "BNData.DataFrame.AppendColumns",
                &DataFailure::InvalidHandle,
            );
        }
        let result = with_two_frames(ctx, left, right, bn_core_data::append_columns)
            .unwrap_or(Err(DataFailure::InvalidHandle));
        let frame = match result {
            Ok(frame) => frame,
            Err(failure) => return failed(ctx, "BNData.DataFrame.AppendColumns", &failure),
        };
        let handle = store_frame(ctx, frame);
        if handle == 0 {
            return failed(
                ctx,
                "BNData.DataFrame.AppendColumns",
                &DataFailure::InvalidHandle,
            );
        }
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_frame = handle;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| {
        failed(
            ctx,
            "BNData.DataFrame.AppendColumns",
            &DataFailure::InvalidHandle,
        )
    })
}

pub fn bn_rt_dataframe_join_internal(
    ctx: *const bn_ctx,
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    left_key: *const c_char,
    right_key: *const c_char,
    kind: u32,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    if out_frame.is_null() {
        return failed(ctx, "BNData.DataFrame.Join", &DataFailure::InvalidHandle);
    }
    let (Some(left_key), Some(right_key)) = (input_string(left_key), input_string(right_key))
    else {
        return failed(ctx, "BNData.DataFrame.Join", &DataFailure::InvalidHandle);
    };
    let Some(join_kind) = [
        DataFrameJoin::Inner,
        DataFrameJoin::Left,
        DataFrameJoin::Right,
        DataFrameJoin::Full,
    ]
    .get(kind as usize)
    .copied() else {
        return failed(ctx, "BNData.DataFrame.Join", &DataFailure::InvalidHandle);
    };
    let result = with_two_frames(ctx, left, right, |left, right| {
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
    })
    .unwrap_or(Err(DataFailure::InvalidHandle));
    let result = match result {
        Ok(value) => value,
        Err(failure) => return failed(ctx, "BNData.DataFrame.Join", &failure),
    };
    let handle = store_frame(ctx, result);
    if handle == 0 {
        return failed(ctx, "BNData.DataFrame.Join", &DataFailure::InvalidHandle);
    }
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        out_frame.write(handle);
    }
    BN_DATAFRAME_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_join(
    ctx: *const bn_ctx,
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    left_key: *const c_char,
    right_key: *const c_char,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    bn_rt_dataframe_join_internal(ctx, left, right, left_key, right_key, 0, out_frame)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_left_join(
    ctx: *const bn_ctx,
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    left_key: *const c_char,
    right_key: *const c_char,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    bn_rt_dataframe_join_internal(ctx, left, right, left_key, right_key, 1, out_frame)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_right_join(
    ctx: *const bn_ctx,
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    left_key: *const c_char,
    right_key: *const c_char,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    bn_rt_dataframe_join_internal(ctx, left, right, left_key, right_key, 2, out_frame)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_full_join(
    ctx: *const bn_ctx,
    left: BNDataFrameHandle,
    right: BNDataFrameHandle,
    left_key: *const c_char,
    right_key: *const c_char,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    bn_rt_dataframe_join_internal(ctx, left, right, left_key, right_key, 3, out_frame)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_convert_integer(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
) -> BNDataFrameStatus {
    convert_text_column(ctx, frame, name, "BNData.DataFrame.ConvertToInteger", true)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_convert_float(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
) -> BNDataFrameStatus {
    convert_text_column(ctx, frame, name, "BNData.DataFrame.ConvertToFloat", false)
}

/// `ConvertToInteger` / `ConvertToFloat` with the rule `bni` uses
/// (`dataframe::convert_cell`); only the cell representation differs.
fn convert_text_column(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    operation: &'static str,
    to_integer: bool,
) -> BNDataFrameStatus {
    let Some(name) = input_string(name) else {
        return failed(ctx, operation, &DataFailure::InvalidHandle);
    };
    let not_text = || bn_core_data::conversion_failed(&name);
    with_frame_mut(ctx, frame, |resource| {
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
        converted.map_or_else(
            |failure| failed(ctx, operation, &failure),
            |()| BN_DATAFRAME_OK,
        )
    })
    .unwrap_or_else(|| failed(ctx, operation, &DataFailure::InvalidHandle))
}

/// Returns the number of rows in a frame.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_row_count(ctx: *const bn_ctx, frame: BNDataFrameHandle) -> i64 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_frame(ctx, frame, |resource| {
            resource
                .columns
                .first()
                .map_or(0, |column| column.values.len() as i64)
        })
        .unwrap_or(0)
    }))
    .unwrap_or(0)
}

/// Returns the number of columns in a frame.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_column_count(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
) -> i64 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_frame(ctx, frame, |resource| resource.columns.len() as i64).unwrap_or(0)
    }))
    .unwrap_or(0)
}

/// Selects rows and columns and returns a new owning frame handle.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_select(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    rows_ptr: *const u8,
    rows_len: i32,
    rows_elem: i32,
    cols_ptr: *const u8,
    cols_len: i32,
    cols_elem: i32,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null()
            || (rows_len > 0 && rows_ptr.is_null())
            || (cols_len > 0 && cols_ptr.is_null())
        {
            return failed(ctx, "BNData.DataFrame.Select", &DataFailure::InvalidHandle);
        }
        let row_indices =
            unsafe { crate::dataframe_abi::read_integer_vector(rows_ptr, rows_len, rows_elem) };
        let column_indices =
            unsafe { crate::dataframe_abi::read_integer_vector(cols_ptr, cols_len, cols_elem) };
        let result = with_frame(ctx, frame, |source| {
            select_dataframe(source, &row_indices, &column_indices)
        })
        .unwrap_or(Err(DataFailure::InvalidHandle));
        let result = match result {
            Ok(result) => result,
            Err(failure) => return failed(ctx, "BNData.DataFrame.Select", &failure),
        };
        let handle = store_frame(ctx, result);
        if handle == 0 {
            return failed(ctx, "BNData.DataFrame.Select", &DataFailure::InvalidHandle);
        }
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            *out_frame = handle;
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed(ctx, "BNData.DataFrame.Select", &DataFailure::InvalidHandle))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_slice(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    start_row: i64,
    row_count: i64,
    start_column: i64,
    column_count: i64,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    if out_frame.is_null() {
        return failed(ctx, "BNData.DataFrame.Slice", &DataFailure::InvalidHandle);
    }
    let result = with_frame(ctx, frame, |source| {
        bn_core_data::slice_dataframe(source, start_row, row_count, start_column, column_count)
    })
    .unwrap_or(Err(DataFailure::InvalidHandle));
    let result = match result {
        Ok(value) => value,
        Err(failure) => return failed(ctx, "BNData.DataFrame.Slice", &failure),
    };
    let handle = store_frame(ctx, result);
    if handle == 0 {
        return failed(ctx, "BNData.DataFrame.Slice", &DataFailure::InvalidHandle);
    }
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        out_frame.write(handle);
    }
    BN_DATAFRAME_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_transpose(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    if out_frame.is_null() {
        return failed(
            ctx,
            "BNData.DataFrame.Transpose",
            &DataFailure::InvalidHandle,
        );
    }
    let result = with_frame(ctx, frame, |source| {
        transpose_dataframe(source, render_value, |value| {
            StoredValue::String(value.into_bytes())
        })
    });
    let Some(result) = result else {
        return failed(
            ctx,
            "BNData.DataFrame.Transpose",
            &DataFailure::InvalidHandle,
        );
    };
    let handle = store_frame(ctx, result);
    if handle == 0 {
        return failed(
            ctx,
            "BNData.DataFrame.Transpose",
            &DataFailure::InvalidHandle,
        );
    }
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        out_frame.write(handle);
    }
    BN_DATAFRAME_OK
}

/// Computes a numeric z-score column and returns a new owning frame.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_zscore(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if out_frame.is_null() {
            return failed(ctx, "BNData.DataFrame.ZScore", &DataFailure::InvalidHandle);
        }
        let Some(name) = input_string(name) else {
            return failed(ctx, "BNData.DataFrame.ZScore", &DataFailure::InvalidHandle);
        };
        let result = with_frame(ctx, frame, |source| {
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
        })
        .unwrap_or(Err(DataFailure::InvalidHandle));
        let result = match result {
            Ok(result) => result,
            Err(failure) => return failed(ctx, "BNData.DataFrame.ZScore", &failure),
        };
        let handle = store_frame(ctx, result);
        if handle == 0 {
            return failed(ctx, "BNData.DataFrame.ZScore", &DataFailure::InvalidHandle);
        }
        // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
        unsafe {
            out_frame.write(handle);
        }
        BN_DATAFRAME_OK
    }))
    .unwrap_or_else(|_| failed(ctx, "BNData.DataFrame.ZScore", &DataFailure::InvalidHandle))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_copy_integer(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    ptr: *mut u8,
    len: i32,
    elem_code: i32,
) -> BNDataFrameStatus {
    if ptr.is_null() && len > 0 {
        return failed(
            ctx,
            "BNData.DataFrame.CopyInteger",
            &DataFailure::InvalidHandle,
        );
    }
    let Some(name) = input_string(name) else {
        return failed(
            ctx,
            "BNData.DataFrame.CopyInteger",
            &DataFailure::InvalidHandle,
        );
    };
    let target_len = usize::try_from(len).unwrap_or(0);
    let result = with_frame(ctx, frame, |source| {
        copy_dataframe_column(source, &name, target_len, |value| match value {
            StoredValue::Integer(val) => bn_core_data::copy_integer_element(i128::from(*val)),
            _ => Err(DataFailure::TypeMismatch {
                expected: "INTEGER",
                column: name.clone(),
            }),
        })
    })
    .unwrap_or(Err(DataFailure::InvalidHandle));
    match result {
        Ok(values) => {
            if values.len() > target_len {
                return failed(
                    ctx,
                    "BNData.DataFrame.CopyInteger",
                    &DataFailure::DestinationLengthMismatch {
                        expected: values.len(),
                        got: target_len,
                    },
                );
            }
            for (i, val) in values.into_iter().enumerate() {
                unsafe {
                    match elem_code {
                        0 => ptr.add(i).cast::<u8>().write_unaligned(val as u8),
                        1 => ptr.add(i).cast::<i8>().write_unaligned(val as i8),
                        2 => ptr.add(i * 2).cast::<i16>().write_unaligned(val as i16),
                        3 => ptr.add(i * 4).cast::<i32>().write_unaligned(val as i32),
                        4 => ptr.add(i * 8).cast::<i64>().write_unaligned(val as i64),
                        5 => ptr.add(i * 2).cast::<u16>().write_unaligned(val as u16),
                        6 => ptr.add(i * 4).cast::<u32>().write_unaligned(val as u32),
                        7 => ptr.add(i * 8).cast::<u64>().write_unaligned(val as u64),
                        _ => ptr.add(i * 8).cast::<i64>().write_unaligned(val as i64),
                    }
                }
            }
            BN_DATAFRAME_OK
        }
        Err(failure) => failed(ctx, "BNData.DataFrame.CopyInteger", &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_copy_float(
    ctx: *const bn_ctx,
    frame: BNDataFrameHandle,
    name: *const c_char,
    ptr: *mut u8,
    len: i32,
    elem_code: i32,
) -> BNDataFrameStatus {
    if ptr.is_null() && len > 0 {
        return failed(
            ctx,
            "BNData.DataFrame.CopyFloat",
            &DataFailure::InvalidHandle,
        );
    }
    let Some(name) = input_string(name) else {
        return failed(
            ctx,
            "BNData.DataFrame.CopyFloat",
            &DataFailure::InvalidHandle,
        );
    };
    let target_len = usize::try_from(len).unwrap_or(0);
    let result = with_frame(ctx, frame, |source| {
        copy_dataframe_column(source, &name, target_len, |value| match value {
            StoredValue::Float(val) => Ok(*val),
            _ => Err(DataFailure::TypeMismatch {
                expected: "FLOAT",
                column: name.clone(),
            }),
        })
    })
    .unwrap_or(Err(DataFailure::InvalidHandle));
    match result {
        Ok(values) => {
            if values.len() > target_len {
                return failed(
                    ctx,
                    "BNData.DataFrame.CopyFloat",
                    &DataFailure::DestinationLengthMismatch {
                        expected: values.len(),
                        got: target_len,
                    },
                );
            }
            for (i, val) in values.into_iter().enumerate() {
                unsafe {
                    if elem_code == 8 {
                        ptr.add(i * 4).cast::<f32>().write_unaligned(val as f32);
                    } else {
                        ptr.add(i * 8).cast::<f64>().write_unaligned(val);
                    }
                }
            }
            BN_DATAFRAME_OK
        }
        Err(failure) => failed(ctx, "BNData.DataFrame.CopyFloat", &failure),
    }
}
