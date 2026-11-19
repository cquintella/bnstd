// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Thunks generated from the log descriptor by the core's shared generator.
//! Each one calls the export the descriptor names. A `STRUCT` arrives as one
//! pointer. The generated text also holds `struct_layout`, the fields of a
//! struct the descriptor names, in declaration order.

#![allow(
    unsafe_code,
    reason = "a thunk reads the STRUCT pointer the caller passed for this call"
)]

include!(concat!(env!("OUT_DIR"), "/log_thunks.rs"));
