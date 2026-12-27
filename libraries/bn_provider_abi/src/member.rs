// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The one declaration of a native member: `member!` and its forms export a
//! symbol that checks its out-slots, validates the context, clears the report
//! and contains panics before the library's own code runs
//! (`host::export_with` and the others), and turns a failure into the call's
//! `Error` or into a stop. A failure is never answered with a value.
//!
//! The module that uses a form has in scope the library's `Done<T>`, what a
//! body yields, and its `Fail`, a [`MemberFailure`] that converts from the
//! error of `Done`.

use crate::abi_types::bn_ctx;
use crate::host::Outcome;

/// How a library's failure crosses the boundary.
pub trait MemberFailure: Sized {
    /// The failure of a call without a valid context.
    fn no_context() -> Self;

    /// Records the `Error` of `operation` and returns its status.
    fn report(self, ctx: Option<&bn_ctx>, operation: &str) -> i32;

    /// The status of a member with a `stop` record.
    fn stop(self, ctx: Option<&bn_ctx>) -> i32;
}

/// A failure that names its own operation.
pub trait NamedFailure: MemberFailure {
    /// Records the `Error` and returns its status.
    fn report_named(self, ctx: Option<&bn_ctx>) -> i32;
}

/// Runs `body` on the validated context and gives its failure to `failed`.
///
/// # Errors
///
/// The status `failed` returns, for a failure of `body` or a call without a
/// valid context.
pub fn answer<T, E, F: MemberFailure + From<E>>(
    ctx: Option<&bn_ctx>,
    body: impl FnOnce(&bn_ctx) -> Result<T, E>,
    failed: impl FnOnce(F, Option<&bn_ctx>) -> i32,
) -> Outcome<T> {
    let done = ctx.map_or_else(|| Err(F::no_context()), |ctx| body(ctx).map_err(F::from));
    done.map_err(|failure| failed(failure, ctx))
}

/// An export whose value travels through `out`; `$failed` turns its failure
/// into a status. The other forms expand to it.
#[doc(hidden)]
#[macro_export]
macro_rules! value_export {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr, $failed:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const $crate::abi_types::bn_ctx,
            $($arg: $ty,)*
            out: *mut $out,
        ) -> i32 {
            let body = move |ctx: Option<&$crate::abi_types::bn_ctx>| {
                let run = |$ctx: &$crate::abi_types::bn_ctx| -> Done<$out> { $body };
                $crate::member::answer(ctx, run, $failed)
            };
            let initial = <$out as $crate::arc::InitialOut>::INITIAL;
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { $crate::host::export_with(ctx, out, initial, body) }
        }
    };
}

/// An export that yields only a status; as [`value_export`].
#[doc(hidden)]
#[macro_export]
macro_rules! status_export {
    ($export:ident($($arg:ident: $ty:ty),*), |$ctx:ident| $body:expr, $failed:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const $crate::abi_types::bn_ctx,
            $($arg: $ty),*
        ) -> i32 {
            let body = move |ctx: Option<&$crate::abi_types::bn_ctx>| {
                let run = |$ctx: &$crate::abi_types::bn_ctx| -> Done<()> { $body };
                $crate::member::answer(ctx, run, $failed)
            };
            // SAFETY: the host passes a readable context for this call.
            unsafe { $crate::host::export_status(ctx, body) }
        }
    };
}

/// One `T OR Error` member: its failure is the `Error` of `$operation`, or of
/// the operation the failure names.
#[macro_export]
macro_rules! member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr) => {
        $crate::value_export!($export($($arg: $ty),*) -> $out, |$ctx| $body, |failure: Fail, ctx| {
            $crate::member::NamedFailure::report_named(failure, ctx)
        });
    };
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, $operation:expr, |$ctx:ident| $body:expr) => {
        $crate::value_export!($export($($arg: $ty),*) -> $out, |$ctx| $body, |failure: Fail, ctx| {
            $crate::member::MemberFailure::report(failure, ctx, $operation)
        });
    };
}

/// One `T` member with a `stop` record.
#[macro_export]
macro_rules! stop_member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr) => {
        $crate::value_export!($export($($arg: $ty),*) -> $out, |$ctx| $body, |failure: Fail, ctx| {
            $crate::member::MemberFailure::stop(failure, ctx)
        });
    };
}

/// One `VOID OR Error` member; its failure as in [`member`].
#[macro_export]
macro_rules! void_member {
    ($export:ident($($arg:ident: $ty:ty),*), |$ctx:ident| $body:expr) => {
        $crate::status_export!($export($($arg: $ty),*), |$ctx| $body, |failure: Fail, ctx| {
            $crate::member::NamedFailure::report_named(failure, ctx)
        });
    };
    ($export:ident($($arg:ident: $ty:ty),*), $operation:expr, |$ctx:ident| $body:expr) => {
        $crate::status_export!($export($($arg: $ty),*), |$ctx| $body, |failure: Fail, ctx| {
            $crate::member::MemberFailure::report(failure, ctx, $operation)
        });
    };
}

/// One `VOID` member with a `stop` record.
#[macro_export]
macro_rules! void_stop_member {
    ($export:ident($($arg:ident: $ty:ty),*), |$ctx:ident| $body:expr) => {
        $crate::status_export!($export($($arg: $ty),*), |$ctx| $body, |failure: Fail, ctx| {
            $crate::member::MemberFailure::stop(failure, ctx)
        });
    };
}

/// One `T OR NA OR Error` member: `$body` yields `Some(value)`, or `None` for
/// `NA`.
#[macro_export]
macro_rules! na_member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, $operation:expr, |$ctx:ident| $body:expr) => {
        $crate::na_export!($export($($arg: $ty),*) -> $out, |$ctx| $body, |failure: Fail, ctx| {
            $crate::member::MemberFailure::report(failure, ctx, $operation)
        });
    };
}

/// One `FLOAT OR NA` member with a `stop` record; `$body` as in [`na_member`].
#[macro_export]
macro_rules! na_stop_member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr) => {
        $crate::na_export!($export($($arg: $ty),*) -> $out, |$ctx| $body, |failure: Fail, ctx| {
            $crate::member::MemberFailure::stop(failure, ctx)
        });
    };
}

/// The export of a member that may answer `NA`; `$fail` records its failure.
#[macro_export]
macro_rules! na_export {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr, $fail:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const $crate::abi_types::bn_ctx,
            $($arg: $ty,)*
            out: *mut $out,
            na: *mut u8,
        ) -> i32 {
            let body = move |ctx: Option<&$crate::abi_types::bn_ctx>| {
                let run = |$ctx: &$crate::abi_types::bn_ctx| -> Done<Option<$out>> { $body };
                $crate::member::answer(ctx, run, $fail)
            };
            let initial = <$out as $crate::arc::InitialOut>::INITIAL;
            // SAFETY: the host passes a readable context, an out-slot and an
            // NA flag for this call.
            unsafe { $crate::host::export_or_na_with(ctx, out, na, initial, body) }
        }
    };
}
