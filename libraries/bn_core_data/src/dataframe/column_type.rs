// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::{DataFrameResource, find_column};
use crate::{DataFailure, StoredValue};

/// The declared type of a single-valued column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarType {
    Boolean,
    Integer,
    Int64,
    Float,
    String,
}

impl ScalarType {
    const fn name(self) -> &'static str {
        match self {
            Self::Boolean => "BOOLEAN",
            Self::Integer => "INTEGER",
            Self::Int64 => "INT64",
            Self::Float => "FLOAT",
            Self::String => "STRING",
        }
    }
}

/// The declared or inferred type of column `name`, including an empty column.
///
/// # Errors
/// A missing column, incompatible scalar types, or a value with no column type.
pub fn column_type(
    frame: &DataFrameResource<StoredValue>,
    name: &str,
) -> Result<&'static str, DataFailure> {
    let column = find_column(frame, name)?;
    if column.vector_size.is_some() {
        return Ok("VECTOR");
    }
    let incompatible = || DataFailure::TypeMismatch {
        expected: crate::catalog::text("column_type.homogeneous"),
        column: name.to_owned(),
    };
    let mut actual = None;
    let mut fits_integer = true;
    for value in &column.values {
        let kind = match value {
            StoredValue::Boolean(_) => ScalarType::Boolean,
            StoredValue::Integer(number) => {
                fits_integer &= i32::try_from(*number).is_ok();
                ScalarType::Int64
            }
            StoredValue::Float(_) => ScalarType::Float,
            StoredValue::String(_) => ScalarType::String,
            StoredValue::NotAvailable | StoredValue::Null => continue,
            _ => return Err(incompatible()),
        };
        if actual.is_some_and(|previous| previous != kind) {
            return Err(incompatible());
        }
        actual = Some(kind);
    }
    let declared = column.scalar_type;
    let kind = match actual {
        Some(ScalarType::Int64) if declared == Some(ScalarType::Integer) && fits_integer => {
            ScalarType::Integer
        }
        Some(kind) => kind,
        None => declared.unwrap_or(ScalarType::String),
    };
    Ok(kind.name())
}
