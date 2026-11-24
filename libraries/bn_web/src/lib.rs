// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb` core shared by the interpreter (`bn_lib_web`) and compiled
//! binaries (`bn_rt` `web_abi`): HTTP/1.1 and HTTP/2 transport (`hyper`),
//! TLS (`rustls`), routing, sessions, cookies, ACLs and egress policy, over
//! the `HOST.Net` core (`bn_core_net`). It holds no BN value: each adapter
//! converts at its boundary.

#![allow(
    clippy::missing_errors_doc,
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "DEC-55 tier 3"
)]

// The C ABI calls `bn_rt_*` symbols. The staticlib leaves them for the
// final link with `libbn_rt.a` / `libbn_stdlib.a`; the Rust test harness has to link the crates.
#[cfg(test)]
use bn_rt as _;

pub mod catalog;
pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/module_constants.rs"));
}
pub mod http;
#[cfg(test)]
mod test_support;
pub mod tls;
pub mod tls_roots;
pub mod web;
#[allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI out-parameters are checked non-null before dereference"
)]
pub(crate) mod web_abi;
pub mod web_error;
pub mod web_limits;
pub mod web_state;
pub use web::*;
pub use web_abi::*;
pub use web_error::{SizeLimit, WebFailure};
pub use web_limits::{WebLimits, web_limits};

/// The library name in `IMPORT BNWeb`.
pub const LIBRARY_NAME: &str = "BNWeb";
/// Path of the binding descriptor relative to `modules/bn`.
pub const BINDING_PATH: &str = "BNWeb.binding";
/// Embedded binding descriptor text.
pub const BINDING_TEXT: &str = include_str!("../../../modules/bn/BNWeb.binding");

/// Generated thunks for `BNWeb`.
#[allow(
    unsafe_code,
    reason = "generated thunks dereference marshalled pointers"
)]
#[allow(
    clippy::similar_names,
    reason = "generated thunk parameter names word0..wordN"
)]
pub mod thunks {
    include!(concat!(env!("OUT_DIR"), "/web_thunks.rs"));

    const ADD_FILTER_PARAMS: &[bn_abi::thunk::Word] =
        &[bn_abi::thunk::Word::Handle, bn_abi::thunk::Word::Callback];
    const ROUTE_PARAMS: &[bn_abi::thunk::Word] = &[
        bn_abi::thunk::Word::Handle,
        bn_abi::thunk::Word::String,
        bn_abi::thunk::Word::String,
        bn_abi::thunk::Word::Callback,
    ];

    fn add_filter_thunk(
        ctx: &bn_abi::bn_ctx,
        args: &[bn_abi::thunk::Argument],
    ) -> Result<bn_abi::thunk::Value, bn_abi::thunk::Failure> {
        let [
            bn_abi::thunk::Argument::Handle(handle),
            bn_abi::thunk::Argument::Callback(cb),
        ] = *args
        else {
            return Err(bn_abi::thunk::Failure { status: 1 });
        };
        let status = crate::web_abi::add_filter_callback(ctx, handle, cb);
        if status == 0 {
            Ok(bn_abi::thunk::Value::None)
        } else {
            Err(bn_abi::thunk::Failure { status })
        }
    }

    fn route_thunk(
        ctx: &bn_abi::bn_ctx,
        args: &[bn_abi::thunk::Argument],
    ) -> Result<bn_abi::thunk::Value, bn_abi::thunk::Failure> {
        let [
            bn_abi::thunk::Argument::Handle(handle),
            bn_abi::thunk::Argument::String(method),
            bn_abi::thunk::Argument::String(pattern),
            bn_abi::thunk::Argument::Callback(cb),
        ] = *args
        else {
            return Err(bn_abi::thunk::Failure { status: 1 });
        };
        let status = crate::web_abi::route_callback(ctx, handle, method, pattern, cb);
        if status == 0 {
            Ok(bn_abi::thunk::Value::None)
        } else {
            Err(bn_abi::thunk::Failure { status })
        }
    }

    const ADD_FILTER_ENTRY: bn_abi::thunk::Entry = bn_abi::thunk::Entry::new(
        "bn_web_server_add_filter",
        true,
        ADD_FILTER_PARAMS,
        bn_abi::thunk::ResultShape::VoidOrError,
        add_filter_thunk,
    );

    const ROUTE_ENTRY: bn_abi::thunk::Entry = bn_abi::thunk::Entry::new(
        "bn_web_server_route",
        true,
        ROUTE_PARAMS,
        bn_abi::thunk::ResultShape::VoidOrError,
        route_thunk,
    );

    /// Looks up a thunk entry for `BNWeb`, including custom callback thunks.
    #[must_use]
    pub fn library_thunk(symbol: &str) -> Option<&'static bn_abi::thunk::Entry> {
        match symbol {
            "bn_web_server_add_filter" => Some(&ADD_FILTER_ENTRY),
            "bn_web_server_route" => Some(&ROUTE_ENTRY),
            _ => generated_thunk(symbol),
        }
    }
}
