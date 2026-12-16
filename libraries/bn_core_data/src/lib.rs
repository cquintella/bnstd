// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Basic Next `BNData` domain core: `DataFrame` memory layout, operations,
//! missing values, CSV parsing/emission, and statistics.

#![allow(unsafe_code)]
#![allow(clippy::must_use_candidate)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::missing_panics_doc)]
#![allow(clippy::borrow_as_ptr)]
#![allow(clippy::needless_continue)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::cast_possible_wrap)]
#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "DEC-55 tier 3"
)]

pub mod abi;
pub mod catalog;
pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/module_constants.rs"));
}
pub mod data_error;
mod dataframe;

pub use data_error::DataFailure;
pub use dataframe::{
    CellKind, ConvertedCell, DataFrameColumn, DataFrameJoin, DataFrameJoinConfig,
    DataFrameResource, DataProvider, FillCells, StandardDataProvider, add_dataframe_column,
    append_columns, append_rows, column_name, conversion_failed, convert_cell,
    convert_dataframe_column, copy_dataframe_column, copy_integer_element, count_not_available,
    dataframe_reduce_column, drop_not_available, fill_not_available, first_duplicate_column,
    frame_from_csv_rows, get_dataframe_cell, integer_cell_from_u64, join_dataframes, parse_csv,
    select_dataframe, set_column_label, slice_dataframe, transpose_dataframe, zscore_column,
};

/// A typed cell value stored in a native or runtime `DataFrame`.
#[derive(Clone, Debug, PartialEq)]
pub enum StoredValue {
    Boolean(bool),
    Integer(i64),
    Float(f64),
    String(Vec<u8>),
    Bytes(Vec<u8>),
    Null,
    NotAvailable,
    EndOfFile,
    Handle(u64),
}

/// The ARC class name for `BNData.DataFrame` payloads.
pub const DATAFRAME_ARC_CLASS: &std::ffi::CStr = c"BNData.DataFrame";

/// The ARC payload type for `BNData.DataFrame` objects.
pub type DataFramePayload = std::sync::Mutex<DataFrameResource<StoredValue>>;

/// Destructor for `BNData.DataFrame` ARC payloads.
pub extern "C" fn destroy_dataframe(payload: *mut std::ffi::c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::new(frame)))`.
        drop(unsafe { Box::from_raw(payload.cast::<DataFramePayload>()) });
    }
}
