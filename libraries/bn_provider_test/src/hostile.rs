// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The native members of every binding as values a test can call with
//! arguments of its choice (`every_native_member!`, written by `build.rs`).

use std::ffi::{c_char, c_void};

use bn_provider_abi::abi_types::{BnCallbackDropFn, BnCallbackFn, BnCallbackValue, bn_ctx};

include!(concat!(env!("OUT_DIR"), "/every_native_member.rs"));

/// What a C argument of a member is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// A handle of this class.
    Handle(&'static str),
    Text,
    /// A text that may be null: the parameter is declared `OR NULL`.
    OptionalText,
    /// The text of a `HOST.Net` address.
    Address,
    Int32,
    Int64,
    Float,
    /// The elements of a vector or region of this type.
    Elements(&'static str),
    Length,
    ElementCode,
    Callback,
    CallbackDrop,
    /// The environment or the captured values of a callback.
    Pointer,
    Count,
    /// The out-slot of a new handle of this class, which the caller owns.
    OutHandle(&'static str),
    /// The out-slot of a new host text, which the caller owns.
    OutText,
    /// The out-slot of a number or a truth value.
    OutValue,
    /// The one-byte out-slot that says the result is `NA`.
    OutFlag,
}

/// One C argument of a call.
#[derive(Clone, Copy, Debug)]
pub enum Argument {
    Handle(u64),
    Text(*const c_char),
    Integer(i64),
    Float(f64),
    Pointer(*mut c_void),
    Callback(BnCallbackFn),
    CallbackDrop(BnCallbackDropFn),
}

/// A type an [`Argument`] becomes in the C call.
pub trait Parameter {
    fn of(argument: Argument) -> Self;
}

fn mismatch(argument: Argument) -> ! {
    unreachable!("the binding and the signature disagree on {argument:?}")
}

impl Parameter for u64 {
    fn of(argument: Argument) -> Self {
        match argument {
            Argument::Handle(handle) => handle,
            other => mismatch(other),
        }
    }
}

impl Parameter for i64 {
    fn of(argument: Argument) -> Self {
        match argument {
            Argument::Integer(value) => value,
            other => mismatch(other),
        }
    }
}

impl Parameter for i32 {
    fn of(argument: Argument) -> Self {
        Self::try_from(i64::of(argument)).unwrap_or_else(|_| mismatch(argument))
    }
}

impl Parameter for u32 {
    fn of(argument: Argument) -> Self {
        Self::try_from(i64::of(argument)).unwrap_or_else(|_| mismatch(argument))
    }
}

impl Parameter for f64 {
    fn of(argument: Argument) -> Self {
        match argument {
            Argument::Float(value) => value,
            other => mismatch(other),
        }
    }
}

// `c_char` is `u8` on some systems and `i8` on others, and a list of elements is
// `*const u8`: there one type takes both arguments.
macro_rules! byte_parameters {
    ($($byte:ty),*) => {$(
        impl Parameter for *const $byte {
            fn of(argument: Argument) -> Self {
                match argument {
                    Argument::Text(text) => text.cast(),
                    Argument::Pointer(pointer) => pointer.cast_const().cast(),
                    other => mismatch(other),
                }
            }
        }
    )*};
}
byte_parameters!(u8, i8);

impl Parameter for Option<BnCallbackFn> {
    fn of(argument: Argument) -> Self {
        match argument {
            Argument::Callback(callback) => Some(callback),
            Argument::Pointer(pointer) if pointer.is_null() => None,
            other => mismatch(other),
        }
    }
}

impl Parameter for BnCallbackDropFn {
    fn of(argument: Argument) -> Self {
        match argument {
            Argument::CallbackDrop(callback) => callback,
            other => mismatch(other),
        }
    }
}

macro_rules! pointer_parameters {
    ($($pointer:ty),*) => {$(
        impl Parameter for $pointer {
            fn of(argument: Argument) -> Self {
                match argument {
                    Argument::Pointer(pointer) => pointer.cast(),
                    other => mismatch(other),
                }
            }
        }
    )*};
}
pointer_parameters!(
    *mut c_void,
    *const BnCallbackValue,
    *mut u8,
    *mut i32,
    *mut i64,
    *mut u64,
    *mut f64,
    *mut *mut c_char
);

/// What a member returns: its status, or nothing.
pub trait Status {
    fn status(self) -> Option<i32>;
}

impl Status for i32 {
    fn status(self) -> Option<i32> {
        Some(self)
    }
}

impl Status for () {
    fn status(self) -> Option<i32> {
        None
    }
}

type Call = Box<dyn Fn(*const bn_ctx, &[Argument]) -> Option<i32> + Send>;

/// A C function of a member, whatever its parameters.
pub trait Callable {
    fn boxed(self) -> Call;
}

macro_rules! callable {
    ($($parameter:ident $at:tt),*) => {
        impl<R: Status + 'static, $($parameter: Parameter + 'static),*> Callable
            for unsafe extern "C" fn(*const bn_ctx, $($parameter),*) -> R
        {
            #[allow(unsafe_code, reason = "calls the C entry of a member")]
            fn boxed(self) -> Call {
                Box::new(move |ctx, arguments| {
                    let _ = arguments;
                    // SAFETY: the types are the function's own; `Member::call`
                    // leaves to its caller that each pointer is null or points
                    // to what the argument says.
                    unsafe { self(ctx, $($parameter::of(arguments[$at])),*) }.status()
                })
            }
        }
    };
}
callable!();
callable!(A 0);
callable!(A 0, B 1);
callable!(A 0, B 1, C 2);
callable!(A 0, B 1, C 2, D 3);
callable!(A 0, B 1, C 2, D 3, E 4);
callable!(A 0, B 1, C 2, D 3, E 4, F 5);
callable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
callable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
callable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
callable!(
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12, N 13, O 14, P 15, Q 16,
    S 17, T 18
);

/// One native member of one binding.
pub struct Member {
    pub library: &'static str,
    /// `Class.Member`, or the name of a function.
    pub name: &'static str,
    pub kinds: &'static [Kind],
    call: Call,
}

impl std::fmt::Debug for Member {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}{:?}", self.library, self.name, self.kinds)
    }
}

impl Member {
    #[must_use]
    pub fn new(
        library: &'static str,
        name: &'static str,
        kinds: &'static [Kind],
        call: impl Callable,
    ) -> Self {
        Self {
            library,
            name,
            kinds,
            call: call.boxed(),
        }
    }

    /// Calls the member; `None` when it returns no status.
    ///
    /// # Safety
    ///
    /// `ctx` is null or the host's context. Each pointer in `arguments` is
    /// null or valid for what `kinds` says at its place, and a `Length` counts
    /// no more elements than its `Elements` hold.
    #[must_use]
    #[allow(unsafe_code, reason = "the pointers are the caller's")]
    pub unsafe fn call(&self, ctx: *const bn_ctx, arguments: &[Argument]) -> Option<i32> {
        assert_eq!(arguments.len(), self.kinds.len(), "{self:?}");
        (self.call)(ctx, arguments)
    }
}
