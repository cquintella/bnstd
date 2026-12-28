// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The failure of a library whose members answer either with the library's own
//! error or with a broken call contract, and what those members share: the
//! `Fail` and `Done` that `member!` expects in scope, and the conversions of
//! text, counts and handles that break the contract when they fail.

use std::ffi::CStr;

use crate::abi_types::{HOST_STRING_MAX_BYTES, bn_ctx};
use crate::catalog::generated::provider as txt;
use crate::host::{
    DIAG_ALLOCATION_TOO_LARGE, DIAG_LIBRARY_CONTRACT_BROKEN, record_error, record_stop,
};

/// Why a call did not finish for a reason that is not the library's own. A
/// member with `OR Error` reports it with a code of its library; a member with a
/// `stop` record stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallFailure {
    /// A dead handle, or a string the host did not pass.
    Contract,
    /// A text result of this many bytes that the host does not hold: it is above
    /// the limit of a `STRING`, or there is no memory for it.
    Text(usize),
}

/// The codes a library gives to a [`CallFailure`].
#[derive(Clone, Copy, Debug)]
pub struct CallCodes {
    /// A text result above the limit of a `STRING`.
    pub text_limit: i32,
    /// Any other.
    pub internal: i32,
}

impl CallFailure {
    const fn diagnostic(self) -> &'static CStr {
        match self {
            Self::Contract => DIAG_LIBRARY_CONTRACT_BROKEN,
            Self::Text(_) => DIAG_ALLOCATION_TOO_LARGE,
        }
    }

    /// Records the `Error` of `operation` and returns its status.
    #[must_use]
    pub fn report(self, ctx: Option<&bn_ctx>, codes: CallCodes, operation: &str) -> i32 {
        let limit = HOST_STRING_MAX_BYTES.to_string();
        match self {
            Self::Text(bytes) if bytes > HOST_STRING_MAX_BYTES => record_error(
                ctx,
                codes.text_limit,
                operation,
                &txt::ERROR_TEXT_LIMIT_MESSAGE
                    .replace("{bytes}", &bytes.to_string())
                    .replace("{limit}", &limit),
                &txt::ERROR_TEXT_LIMIT_CAUSE.replace("{limit}", &limit),
            ),
            Self::Contract | Self::Text(_) => record_error(
                ctx,
                codes.internal,
                operation,
                txt::ERROR_INTERNAL_MESSAGE,
                &self.diagnostic().to_string_lossy(),
            ),
        }
    }

    /// Records the stop of a member with a `stop` record.
    #[must_use]
    pub fn stop(self, ctx: Option<&bn_ctx>) -> i32 {
        record_stop(ctx, self.diagnostic())
    }
}

/// Declares `Fail` for the domain error `$error`, `Done`, and the conversions.
/// `$codes` are the library's codes for a [`CallFailure`]; `$report` records a
/// domain error as the `Error` of an operation and returns its status. The
/// module that uses it re-exports what its members need.
#[macro_export]
macro_rules! define_member_failure {
    ($error:ty, $codes:expr, |$failure:ident, $ctx:ident, $operation:ident| $report:expr) => {
        /// Why a native member did not finish.
        #[derive(Debug)]
        pub(crate) enum Fail {
            /// The library's own failure, reported as the call's `Error`.
            Domain($error),
            /// Any other reason ([`CallFailure`]($crate::failure::CallFailure)).
            Call($crate::failure::CallFailure),
        }

        impl From<$error> for Fail {
            fn from(failure: $error) -> Self {
                Self::Domain(failure)
            }
        }

        impl Fail {
            /// A broken call contract.
            pub(crate) const fn contract() -> Self {
                Self::Call($crate::failure::CallFailure::Contract)
            }
        }

        impl $crate::member::MemberFailure for Fail {
            fn no_context() -> Self {
                Self::contract()
            }

            fn report(self, $ctx: Option<&$crate::abi_types::bn_ctx>, $operation: &str) -> i32 {
                match self {
                    Self::Domain($failure) => $report,
                    Self::Call(failure) => failure.report($ctx, $codes, $operation),
                }
            }

            /// Every failure of a member with a `stop` record stops, a domain
            /// failure with `LIBRARY_CONTRACT_BROKEN`.
            fn stop(self, ctx: Option<&$crate::abi_types::bn_ctx>) -> i32 {
                match self {
                    Self::Domain(_) => $crate::abi_types::BN_NULL_ARGUMENT,
                    Self::Call(failure) => failure.stop(ctx),
                }
            }
        }

        /// What the body of a member yields.
        pub(crate) type Done<T> = Result<T, Fail>;

        /// The text of a `STRING` argument.
        pub(crate) fn text(
            ctx: &$crate::abi_types::bn_ctx,
            value: *const ::std::ffi::c_char,
        ) -> Done<&str> {
            $crate::host::read_host_text(ctx, value, $crate::abi_types::HOST_STRING_MAX_BYTES)
                .map_err(|_| Fail::contract())
        }

        /// A `STRING` result, allocated by the host.
        pub(crate) fn host_text(
            ctx: &$crate::abi_types::bn_ctx,
            value: &str,
        ) -> Done<*mut ::std::ffi::c_char> {
            $crate::host::alloc_host_text(ctx, value, $crate::abi_types::HOST_STRING_MAX_BYTES)
                .ok_or(Fail::Call($crate::failure::CallFailure::Text(value.len())))
        }

        /// A count as an `INT64` result.
        pub(crate) fn count(value: usize) -> Done<i64> {
            i64::try_from(value).map_err(|_| Fail::contract())
        }
    };
}

/// Declares `publish` and `with`, the access of a library with a `Fail` of
/// [`define_member_failure`] to its handles: a handle that is dead or of
/// another class breaks the contract.
#[macro_export]
macro_rules! define_handle_access {
    () => {
        /// Registers `value` with the host ARC and returns its handle.
        pub(crate) fn publish<T: $crate::arc::ArcClass>(
            ctx: &$crate::abi_types::bn_ctx,
            value: T,
        ) -> Done<u64> {
            $crate::arc::publish_arc(ctx, value).ok_or_else(Fail::contract)
        }

        /// Runs `operation` on the value of `handle`.
        pub(crate) fn with<T: $crate::arc::ArcClass, R>(
            ctx: &$crate::abi_types::bn_ctx,
            handle: u64,
            operation: impl FnOnce(&mut T) -> Done<R>,
        ) -> Done<R> {
            $crate::arc::with_arc(ctx, handle, Fail::contract, operation)
        }
    };
}
