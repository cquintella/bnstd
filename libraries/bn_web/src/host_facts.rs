// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What only the host knows and this image needs for the whole process: where
//! the program lives and the process's socket quota. `Web.Client` and
//! `Web.Server` learn it when they are made, before either opens a socket.

use std::sync::OnceLock;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::host::{SocketQuota, program_directory};

use bn_core_web::tls_roots::{ProgramDirectory, set_program_directory};

static SOCKETS: OnceLock<SocketQuota> = OnceLock::new();

pub(crate) fn learn(ctx: &bn_ctx) {
    set_program_directory(match program_directory(ctx) {
        Some(Some(directory)) => ProgramDirectory::Known(directory),
        Some(None) => ProgramDirectory::None,
        None => ProgramDirectory::Unknown,
    });
    if let Some(quota) = SocketQuota::of(ctx)
        && SOCKETS.set(quota).is_ok()
    {
        bn_core_web::set_socket_quota(reserve, release);
    }
}

fn reserve() -> bool {
    SOCKETS.get().is_some_and(|quota| quota.reserve())
}

fn release() {
    if let Some(quota) = SOCKETS.get() {
        quota.release();
    }
}
