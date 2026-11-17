//! CSV reading and writing for the C ABI `BNData.DataFrame`.

use bn_core_data::{DataFailure, StoredValue};
use bn_rt::file_abi::{read_handle, write_handle};
use std::ffi::c_char;

use crate::dataframe_abi::{
    BN_DATAFRAME_OK, BNDataFrameHandle, BNDataFrameStatus, failed, input_string, render_value,
    store_frame, with_frames,
};

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_read_csv(
    file: u64,
    has_header: u8,
    separator: *const c_char,
    out_frame: *mut BNDataFrameHandle,
) -> BNDataFrameStatus {
    if out_frame.is_null() {
        return failed("BNData.ReadCSV", &DataFailure::InvalidHandle);
    }
    let Some(separator_str) = input_string(separator) else {
        return failed(
            "BNData.ReadCSV",
            &DataFailure::InvalidSeparator(String::new()),
        );
    };
    let mut chars = separator_str.chars();
    let Some(separator) = chars.next() else {
        return failed(
            "BNData.ReadCSV",
            &DataFailure::InvalidSeparator(separator_str),
        );
    };
    if chars.next().is_some() || matches!(separator, '"' | '\n' | '\r') {
        return failed(
            "BNData.ReadCSV",
            &DataFailure::InvalidSeparator(separator_str),
        );
    }
    let text = match read_handle(file) {
        Ok(text) => text,
        Err(status) => {
            return failed(
                "BNData.ReadCSV",
                &DataFailure::IoFailed(format!("file error status {status}")),
            );
        }
    };
    let Ok(rows) = bn_core_data::parse_csv(&text, separator) else {
        return failed("BNData.ReadCSV", &DataFailure::UnterminatedQuotedField);
    };
    let Ok(frame) = bn_core_data::frame_from_csv_rows(rows, has_header != 0, |value| {
        StoredValue::String(value.into_bytes())
    }) else {
        return failed(
            "BNData.ReadCSV",
            &DataFailure::RaggedRow {
                expected: 0,
                got: 0,
            },
        );
    };
    let handle = store_frame(frame);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        out_frame.write(handle);
    }
    BN_DATAFRAME_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_write_csv(
    file: u64,
    frame: BNDataFrameHandle,
    write_header: u8,
    separator: *const c_char,
) -> BNDataFrameStatus {
    let Some(separator_str) = input_string(separator) else {
        return failed(
            "BNData.WriteCSV",
            &DataFailure::InvalidSeparator(String::new()),
        );
    };
    let mut chars = separator_str.chars();
    let Some(separator) = chars.next() else {
        return failed(
            "BNData.WriteCSV",
            &DataFailure::InvalidSeparator(separator_str),
        );
    };
    if chars.next().is_some() || matches!(separator, '"' | '\n' | '\r') {
        return failed(
            "BNData.WriteCSV",
            &DataFailure::InvalidSeparator(separator_str),
        );
    }
    let Some(source) = with_frames(|frames| frames.get(&frame).cloned()) else {
        return failed("BNData.WriteCSV", &DataFailure::InvalidHandle);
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
            "BNData.WriteCSV",
            &DataFailure::IoFailed(format!("file error status {status}")),
        ),
    }
}
