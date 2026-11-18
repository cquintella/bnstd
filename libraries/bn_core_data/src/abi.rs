// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The C ABI shapes of `BNData`: what crosses the archive boundary when
//! another library hands a frame to `BNData` (`bn_rt_dataframe_create`).
//! Plain data with no state, so every archive may carry its own copy.

use std::ffi::c_char;

/// A frame handle, as `BNData`'s exported functions take and return it.
pub type BNDataFrameHandle = u64;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BNValueKind {
    Null = 0,
    Boolean = 1,
    Integer = 2,
    Float = 3,
    String = 4,
    Bytes = 5,
    Handle = 6,
    NotAvailable = 7,
    EndOfFile = 8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BNValueBytes {
    pub data: *const u8,
    pub length: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union BNValuePayload {
    pub integer: i64,
    pub floating: f64,
    pub boolean: u8,
    pub bytes: BNValueBytes,
    pub handle: u64,
}

impl std::fmt::Debug for BNValuePayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BNValuePayload").finish_non_exhaustive()
    }
}

#[repr(C)]
#[derive(Debug)]
pub struct BNValue {
    pub kind: BNValueKind,
    pub flags: u32,
    pub payload: BNValuePayload,
}

/// Borrowed input view. Names and values are copied during `create`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BNDataFrameColumnView {
    pub name: *const c_char,
    pub values: *const BNValue,
    pub length: u32,
}
