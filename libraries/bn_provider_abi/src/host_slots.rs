// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Where each slot of `bn_host_v1` that this crate reads ends: a table whose
//! `size` covers the end has the slot.

use std::mem::{offset_of, size_of};

use crate::abi_types::{
    BnAllows, BnArcRegister, BnArcRelease, BnArcResolve, BnArcRetain, BnBorrowedRegionId,
    BnCopyAtEnd, BnFfiPath, BnProgramDirectory, BnSocketRelease, BnStringBytes, BnStringNew,
    BnStringRelease, bn_host_v1,
};

pub(crate) const SLOT_ALLOWS: usize = offset_of!(bn_host_v1, allows) + size_of::<BnAllows>();
pub(crate) const SLOT_ARC_REGISTER: usize =
    offset_of!(bn_host_v1, arc_register) + size_of::<BnArcRegister>();
pub(crate) const SLOT_ARC_RESOLVE: usize =
    offset_of!(bn_host_v1, arc_resolve) + size_of::<BnArcResolve>();
pub(crate) const SLOT_ARC_RETAIN: usize =
    offset_of!(bn_host_v1, arc_retain) + size_of::<BnArcRetain>();
pub(crate) const SLOT_ARC_RELEASE: usize =
    offset_of!(bn_host_v1, arc_release) + size_of::<BnArcRelease>();
pub(crate) const SLOT_STRING_BYTES: usize =
    offset_of!(bn_host_v1, string_bytes) + size_of::<BnStringBytes>();
pub(crate) const SLOT_STRING_NEW: usize =
    offset_of!(bn_host_v1, string_new) + size_of::<BnStringNew>();
pub(crate) const SLOT_STRING_RELEASE: usize =
    offset_of!(bn_host_v1, string_release) + size_of::<BnStringRelease>();
pub(crate) const SLOT_COPY_AT_END: usize =
    offset_of!(bn_host_v1, copy_at_end) + size_of::<BnCopyAtEnd>();
pub(crate) const SLOT_FFI_PATH: usize = offset_of!(bn_host_v1, ffi_path) + size_of::<BnFfiPath>();
pub(crate) const SLOT_PROGRAM_DIRECTORY: usize =
    offset_of!(bn_host_v1, program_directory) + size_of::<BnProgramDirectory>();
pub(crate) const SLOT_SOCKET_RELEASE: usize =
    offset_of!(bn_host_v1, socket_release) + size_of::<BnSocketRelease>();
pub(crate) const SLOT_BORROWED_REGION_ID: usize =
    offset_of!(bn_host_v1, borrowed_region_id) + size_of::<BnBorrowedRegionId>();
