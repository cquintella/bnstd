//! CSV reading and writing for the C ABI `BNData.DataFrame`.

use bn_abi::bn_ctx;
use bn_core_data::{DataFailure, StoredValue};
use bn_rt::file_abi::{read_handle, write_handle};
use std::ffi::c_char;

use crate::dataframe_abi::{
    BN_DATAFRAME_OK, BNDataFrameHandle, BNDataFrameStatus, failed, input_string, render_value,
    store_frame, with_frame,
};

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_read_csv(
    ctx: *const bn_ctx,
    file: u64,
    has_header: i32,
    separator: *const c_char,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    if out_frame.is_null() {
        return failed(ctx, "BNData.ReadCSV", &DataFailure::InvalidHandle);
    }
    let Some(separator_str) = input_string(separator) else {
        return failed(
            ctx,
            "BNData.ReadCSV",
            &DataFailure::InvalidSeparator(String::new()),
        );
    };
    let mut chars = separator_str.chars();
    let Some(separator) = chars.next() else {
        return failed(
            ctx,
            "BNData.ReadCSV",
            &DataFailure::InvalidSeparator(separator_str),
        );
    };
    if chars.next().is_some() || matches!(separator, '"' | '\n' | '\r') {
        return failed(
            ctx,
            "BNData.ReadCSV",
            &DataFailure::InvalidSeparator(separator_str),
        );
    }
    let text = match read_handle(file) {
        Ok(text) => text,
        Err(status) => {
            return failed(
                ctx,
                "BNData.ReadCSV",
                &DataFailure::IoFailed(format!("file error status {status}")),
            );
        }
    };
    // The parser's and the builder's own failure is the report (a duplicate
    // header, a ragged row, an open quote), as `bni` reported it.
    let rows = match bn_core_data::parse_csv(&text, separator) {
        Ok(rows) => rows,
        Err(failure) => return failed(ctx, "BNData.ReadCSV", &failure),
    };
    let frame = match bn_core_data::frame_from_csv_rows(rows, has_header != 0, |value| {
        StoredValue::String(value.into_bytes())
    }) {
        Ok(frame) => frame,
        Err(failure) => return failed(ctx, "BNData.ReadCSV", &failure),
    };
    let handle = store_frame(ctx, frame);
    if handle == 0 {
        return failed(ctx, "BNData.ReadCSV", &DataFailure::InvalidHandle);
    }
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        out_frame.write(handle);
    }
    BN_DATAFRAME_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_write_csv(
    ctx: *const bn_ctx,
    file: u64,
    frame: BNDataFrameHandle,
    write_header: i32,
    separator: *const c_char,
) -> BNDataFrameStatus {
    let Some(separator_str) = input_string(separator) else {
        return failed(
            ctx,
            "BNData.WriteCSV",
            &DataFailure::InvalidSeparator(String::new()),
        );
    };
    let mut chars = separator_str.chars();
    let Some(separator) = chars.next() else {
        return failed(
            ctx,
            "BNData.WriteCSV",
            &DataFailure::InvalidSeparator(separator_str),
        );
    };
    if chars.next().is_some() || matches!(separator, '"' | '\n' | '\r') {
        return failed(
            ctx,
            "BNData.WriteCSV",
            &DataFailure::InvalidSeparator(separator_str),
        );
    }
    let Some(source) = with_frame(ctx, frame, Clone::clone) else {
        return failed(ctx, "BNData.WriteCSV", &DataFailure::InvalidHandle);
    };
    let mut output = String::new();
    if write_header != 0 {
        output.push_str(
            &source
                .columns
                .iter()
                .map(|column| column.name.clone())
                .collect::<Vec<_>>()
                .join(&separator.to_string()),
        );
        output.push('\n');
    }
    let rows = source
        .columns
        .first()
        .map_or(0, |column| column.values.len());
    for row in 0..rows {
        for (index, column) in source.columns.iter().enumerate() {
            if index > 0 {
                output.push(separator);
            }
            output.push_str(&render_value(&column.values[row]));
        }
        output.push('\n');
    }
    match write_handle(file, &output) {
        Ok(()) => BN_DATAFRAME_OK,
        Err(status) => failed(
            ctx,
            "BNData.WriteCSV",
            &DataFailure::IoFailed(format!("file error status {status}")),
        ),
    }
}
