// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What a task takes and gives across the callback ABI. A task owns a copy of
//! its `STRING` arguments; its outcome owns the `STRING` it returned, and every
//! `AWAIT` replays a copy of it. A `STRING` may hold `CHAR(0)`, so its length
//! always comes from the host.

use bn_core_dispatch::catalog::generated::dispatch as txt;
use std::ffi::{CStr, c_char};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bn_core_dispatch::DispatchFailure;
use bn_core_dispatch::codes::{STOPPED, TASK_FAILED};
use bn_provider_abi::abi_types::{
    BnCallbackBytes, BnCallbackError, BnCallbackPayload, BnCallbackValue, BnCallbackValueKind,
    bn_ctx,
};
use bn_provider_abi::host::{StringRelease, alloc_host_text, read_host_text};

/// The `Error` a worker returned, whole.
#[derive(Clone, Debug)]
pub(crate) struct WorkerError {
    pub(crate) domain: String,
    pub(crate) code: i32,
    pub(crate) operation: String,
    pub(crate) message: String,
    pub(crate) cause: String,
}

/// A host `STRING` this library owns.
#[derive(Debug)]
struct HostText {
    text: *mut c_char,
    strings: Option<StringRelease>,
}

#[allow(unsafe_code, reason = "the owned STRING moves with its owner")]
// SAFETY: a `STRING` may be read and released on any thread
// (`value-memory-abi.md`, "Library strings"), and only this value releases
// the reference it holds.
unsafe impl Send for HostText {}

impl HostText {
    /// A copy of `text`; `None` when the host cannot make one.
    fn copy_of(ctx: &bn_ctx, text: *const c_char) -> Option<Self> {
        let bytes = read_host_text(ctx, text, usize::MAX).ok()?;
        Some(Self {
            text: alloc_host_text(ctx, bytes, usize::MAX)?,
            strings: StringRelease::of(ctx),
        })
    }

    fn as_value(&self) -> BnCallbackValue {
        BnCallbackValue {
            kind: BnCallbackValueKind::String,
            flags: 0,
            payload: BnCallbackPayload {
                bytes: BnCallbackBytes {
                    data: self.text.cast_const().cast(),
                    length: 0,
                },
            },
        }
    }

    /// The value, whose receiver releases the `STRING`.
    fn into_value(mut self) -> BnCallbackValue {
        let value = self.as_value();
        self.text = std::ptr::null_mut();
        value
    }
}

impl Drop for HostText {
    fn drop(&mut self) {
        if let Some(strings) = self.strings {
            strings.release(self.text);
        }
    }
}

/// A result of the scalar set of `0.7.md`, "Typed `AWAIT`".
#[derive(Debug)]
enum TaskValue {
    /// The kind and the payload bits of a value that is no `STRING`.
    Scalar(BnCallbackValueKind, i64),
    Text(HostText),
}

#[derive(Debug)]
enum End {
    Value(TaskValue),
    Failed(WorkerError),
    Stopped(String),
    /// A run-time diagnostic, which it names, ended the worker.
    Interrupted(String),
}

/// How a task ended; empty until it does.
#[derive(Debug, Default)]
pub(crate) struct Outcome(Mutex<Record>);

#[derive(Debug, Default)]
struct Record {
    end: Option<End>,
    /// The ticket was closed: nobody can `AWAIT` a result any more.
    closed: bool,
}

impl Record {
    /// Takes out a result nobody can `AWAIT`; a failure stays for
    /// `ticket.Error()` and `ticket.Status()`. The caller drops it after the
    /// lock, for a release runs host code.
    fn unreachable_value(&mut self) -> Option<End> {
        self.end
            .take_if(|end| self.closed && matches!(end, End::Value(_)))
    }
}

impl Outcome {
    /// Stores what the worker wrote, taking over the references it gave.
    pub(crate) fn store(
        &self,
        status: u32,
        result: &BnCallbackValue,
        error: &BnCallbackError,
        strings: Option<StringRelease>,
    ) {
        let texts = [error.domain, error.operation, error.message, error.cause];
        let [domain, operation, message, cause] = texts.map(|text| take_text(text, strings));
        let end = if status == STOPPED.cast_unsigned() {
            End::Stopped(message)
        } else if status == TASK_FAILED.cast_unsigned() {
            // The trampoline gives this status only when the worker returned
            // nothing; an `Error` it returns has status 1.
            End::Interrupted(cause)
        } else if status != 0 || error.code != 0 {
            let code = if error.code == 0 { status } else { error.code };
            End::Failed(WorkerError {
                domain,
                code: code.cast_signed(),
                operation,
                message,
                cause,
            })
        } else {
            End::Value(take_value(result, strings))
        };
        let mut record = self.lock();
        record.end = Some(end);
        let unreachable = record.unreachable_value();
        drop(record);
        drop(unreachable);
    }

    /// Whether a task that ended gave a result, or why it did not.
    pub(crate) fn completion(&self) -> Result<(), DispatchFailure> {
        completed(self.lock().end.as_ref()).map(|_| ())
    }

    /// The result for one `AWAIT`, which owns the `STRING` it receives.
    pub(crate) fn value_for(&self, ctx: &bn_ctx) -> Result<BnCallbackValue, DispatchFailure> {
        match completed(self.lock().end.as_ref())? {
            TaskValue::Scalar(kind, integer) => Ok(BnCallbackValue {
                kind: *kind,
                flags: 0,
                payload: BnCallbackPayload { integer: *integer },
            }),
            TaskValue::Text(text) => HostText::copy_of(ctx, text.text)
                .map(HostText::into_value)
                .ok_or(DispatchFailure::Unavailable(
                    txt::MSG_THE_RESULT_CANNOT_BE_COPIED,
                )),
        }
    }

    /// The `Error` the worker returned, if it returned one.
    pub(crate) fn worker_error(&self) -> Option<WorkerError> {
        match &self.lock().end {
            Some(End::Failed(error)) => Some(error.clone()),
            _ => None,
        }
    }

    pub(crate) fn has_failed(&self) -> bool {
        matches!(
            self.lock().end,
            Some(End::Failed(_) | End::Stopped(_) | End::Interrupted(_))
        )
    }

    /// Releases the result, now or when the task ends.
    pub(crate) fn close(&self) {
        let mut record = self.lock();
        record.closed = true;
        let unreachable = record.unreachable_value();
        drop(record);
        drop(unreachable);
    }

    fn lock(&self) -> MutexGuard<'_, Record> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn completed(end: Option<&End>) -> Result<&TaskValue, DispatchFailure> {
    match end {
        Some(End::Value(value)) => Ok(value),
        Some(End::Failed(error)) => Err(DispatchFailure::TaskFailed {
            code: i64::from(error.code),
            message: error.message.clone(),
        }),
        Some(End::Stopped(message)) => Err(DispatchFailure::Stopped {
            message: message.clone(),
        }),
        // No text: the worker panicked inside the runtime.
        Some(End::Interrupted(cause)) if cause.is_empty() => Err(DispatchFailure::panicked()),
        Some(End::Interrupted(cause)) => Err(DispatchFailure::Interrupted {
            cause: cause.clone(),
        }),
        // `Close` released the result after the wait saw the task complete.
        None => Err(DispatchFailure::Closed("ticket")),
    }
}

#[allow(
    unsafe_code,
    reason = "C ABI: copies a NUL-terminated string the worker handed over"
)]
fn take_text(text: *mut c_char, strings: Option<StringRelease>) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the task trampoline writes a live, NUL-terminated `STRING` or
    // null, and its reference is released only below.
    let copy = unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned();
    if let Some(strings) = strings {
        strings.release(text);
    }
    copy
}

#[allow(
    unsafe_code,
    reason = "C ABI: reads the union field the value kind names"
)]
fn take_value(value: &BnCallbackValue, strings: Option<StringRelease>) -> TaskValue {
    if value.kind == BnCallbackValueKind::String {
        // SAFETY: a `String` value holds its text in `bytes`.
        let text = unsafe { value.payload.bytes }.data;
        return TaskValue::Text(HostText {
            text: text.cast_mut().cast(),
            strings,
        });
    }
    // SAFETY: every other kind fills the 8 bytes of `integer`, or left them zero.
    TaskValue::Scalar(value.kind, unsafe { value.payload.integer })
}

/// The arguments of a task, which owns a copy of each `STRING`: the caller may
/// release its own before the task starts.
pub(crate) struct Arguments {
    values: Vec<BnCallbackValue>,
    /// Owns the strings `values` points to.
    _texts: Vec<HostText>,
}

#[allow(
    unsafe_code,
    reason = "the task owns its strings; its callback context owns its handles"
)]
// SAFETY: every pointer in `values` is a `STRING` of `_texts`, which is `Send`.
unsafe impl Send for Arguments {}

impl Arguments {
    /// Copies the arguments; `None` when the host cannot copy a `STRING`.
    #[allow(
        unsafe_code,
        reason = "C ABI: reads the union field the value kind names"
    )]
    pub(crate) fn copy_of(ctx: &bn_ctx, arguments: &[BnCallbackValue]) -> Option<Self> {
        let mut values = Vec::with_capacity(arguments.len());
        let mut texts = Vec::new();
        for argument in arguments {
            if argument.kind == BnCallbackValueKind::String {
                // SAFETY: a `String` value holds its text in `bytes`.
                let text = unsafe { argument.payload.bytes }.data;
                let text = HostText::copy_of(ctx, text.cast())?;
                values.push(text.as_value());
                texts.push(text);
            } else {
                values.push(*argument);
            }
        }
        Some(Self {
            values,
            _texts: texts,
        })
    }

    pub(crate) fn as_slice(&self) -> &[BnCallbackValue] {
        &self.values
    }
}
