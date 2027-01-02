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
    DataFrameResource, DataProvider, FillCells, ScalarType, StandardDataProvider, VectorCell,
    add_dataframe_column, add_embedded_columns, add_vector_column, append_columns, append_rows,
    check_call_texts, check_texts, chunk_text, column_name, column_type, conversion_failed,
    convert_cell, convert_dataframe_column, copy_dataframe_column, copy_integer_element,
    count_not_available, dataframe_reduce_column, drop_not_available, embedded_cells,
    embedded_columns, extend_embedding, fill_not_available, first_duplicate_column,
    frame_from_csv_rows, get_dataframe_cell, join_dataframes, nearest_rows, parse_csv,
    require_single_values, select_dataframe, set_column_label, set_not_available, slice_dataframe,
    start_embedding, transpose_dataframe, vector_at, vector_size, zscore_column,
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
    /// A row of a vector column.
    Vector(VectorCell),
    Handle(u64),
}

/// Key view used by indexed `DataFrame` joins without cloning string cells.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum StoredJoinKey<'a> {
    Boolean(bool),
    Integer(i64),
    Float(u64),
    String(&'a [u8]),
    Bytes(&'a [u8]),
    Null,
    EndOfFile,
    Handle(u64),
}

/// Extracts a hashable join key from a cell value (`None` for non-matching
/// values such as `NA` or floating-point `NaN`).
pub trait JoinKeySource {
    type Key<'a>: Eq + std::hash::Hash
    where
        Self: 'a;

    fn join_key(&self) -> Option<Self::Key<'_>>;
}

impl JoinKeySource for StoredValue {
    type Key<'a> = StoredJoinKey<'a>;

    fn join_key(&self) -> Option<Self::Key<'_>> {
        match self {
            Self::Boolean(value) => Some(StoredJoinKey::Boolean(*value)),
            Self::Integer(value) => Some(StoredJoinKey::Integer(*value)),
            Self::Float(value) => {
                if value.is_nan() {
                    None
                } else if *value == 0.0 {
                    Some(StoredJoinKey::Float(0.0_f64.to_bits()))
                } else {
                    Some(StoredJoinKey::Float(value.to_bits()))
                }
            }
            Self::String(bytes) => Some(StoredJoinKey::String(bytes.as_slice())),
            Self::Bytes(bytes) => Some(StoredJoinKey::Bytes(bytes.as_slice())),
            Self::Null => Some(StoredJoinKey::Null),
            // A vector is no key; a join refuses its column.
            Self::NotAvailable | Self::Vector(_) => None,
            Self::EndOfFile => Some(StoredJoinKey::EndOfFile),
            Self::Handle(handle) => Some(StoredJoinKey::Handle(*handle)),
        }
    }
}

impl JoinKeySource for i32 {
    type Key<'a> = Self;

    fn join_key(&self) -> Option<Self::Key<'_>> {
        Some(*self)
    }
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
