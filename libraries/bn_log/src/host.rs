// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Checked `bn_host_v1` table access, string marshalling, ARC handle lifecycle,
//! thread-local `bn_report` error reporting, and [`HostSink`] implementation
//! for `BNLog` (both `staticlib` and `cdylib`).

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::{self, Write};
use std::mem::{offset_of, size_of};
use std::path::Path;
use std::ptr;

use bn_core_log::{Imports, LogSink, catalog, time};

use crate::abi_types::{
    ABI_VERSION, BN_OK, BnAllows, BnArcRegister, BnArcRelease, BnArcResolve, BnConsoleFlush,
    BnConsoleWrite, BnFileClose, BnFileOpenAppend, BnFileWrite, BnLibraryDestructor, BnStringBytes,
    BnTimestampMs, HOST_STRING_MAX_BYTES, HOST_TRANSFER_MAX_BYTES, bn_ctx, bn_host_v1,
    host_table_has_slot, io_error_from_host_status,
};

const SLOT_ALLOWS: usize = offset_of!(bn_host_v1, allows) + size_of::<BnAllows>();
const SLOT_CONSOLE_WRITE: usize =
    offset_of!(bn_host_v1, console_write) + size_of::<BnConsoleWrite>();
const SLOT_CONSOLE_FLUSH: usize =
    offset_of!(bn_host_v1, console_flush) + size_of::<BnConsoleFlush>();
const SLOT_FILE_OPEN_APPEND: usize =
    offset_of!(bn_host_v1, file_open_append) + size_of::<BnFileOpenAppend>();
const SLOT_FILE_WRITE: usize = offset_of!(bn_host_v1, file_write) + size_of::<BnFileWrite>();
const SLOT_FILE_CLOSE: usize = offset_of!(bn_host_v1, file_close) + size_of::<BnFileClose>();
const SLOT_TIMESTAMP_MS: usize = offset_of!(bn_host_v1, timestamp_ms) + size_of::<BnTimestampMs>();
const SLOT_ARC_REGISTER: usize = offset_of!(bn_host_v1, arc_register) + size_of::<BnArcRegister>();
const SLOT_ARC_RESOLVE: usize = offset_of!(bn_host_v1, arc_resolve) + size_of::<BnArcResolve>();
const SLOT_ARC_RELEASE: usize = offset_of!(bn_host_v1, arc_release) + size_of::<BnArcRelease>();
const SLOT_STRING_BYTES: usize = offset_of!(bn_host_v1, string_bytes) + size_of::<BnStringBytes>();

/// Validated non-null raw host table pointer and opaque host context for one
/// ABI call. Keeping `host` as a raw pointer avoids materializing `&bn_host_v1`
/// past `host.size`.
#[derive(Clone, Copy)]
pub(crate) struct HostView {
    pub(crate) host: *const bn_host_v1,
    pub(crate) host_size: u32,
    pub(crate) host_context: *mut c_void,
}

/// Maximum NUL-terminated report string length readable by `bn_abi::bounded_text`
/// (4095 UTF-8 payload bytes + 1 trailing NUL byte = 4096 bytes).
const MAX_REPORT_PAYLOAD_BYTES: usize = 4095;

/// Validates `ctx` alignment, `abi_version`, and declared `size` via raw
/// header reads before forming `&bn_ctx`.
#[allow(
    unsafe_code,
    reason = "C ABI: validates bn_ctx header fields via raw pointer before dereferencing"
)]
fn validate_ctx<'a>(ctx: *const bn_ctx) -> Option<&'a bn_ctx> {
    if ctx.is_null() || !ctx.is_aligned() {
        return None;
    }
    let header_ptr = ctx.cast::<u32>();
    // SAFETY: `ctx` is non-null and aligned; `abi_version` is at offset 0.
    let abi_version = unsafe { header_ptr.read() };
    // SAFETY: `size` is at offset 4 of every `bn_ctx` header.
    let size_ptr = unsafe { header_ptr.add(1) };
    // SAFETY: `size_ptr` points to the readable `size` header field.
    let ctx_size = unsafe { size_ptr.read() };
    let min_ctx_size = u32::try_from(size_of::<bn_ctx>()).ok()?;
    if abi_version != ABI_VERSION || ctx_size < min_ctx_size {
        return None;
    }
    // SAFETY: `ctx` is non-null, aligned, and covers at least `size_of::<bn_ctx>()`.
    Some(unsafe { &*ctx })
}

/// Validates `ctx` and invokes `body` with a call-scoped `&bn_ctx` reference
/// so no derived borrow can outlive the native call frame.
pub(crate) fn with_validated_ctx<R>(
    ctx: *const bn_ctx,
    body: impl FnOnce(Option<&bn_ctx>) -> R,
) -> R {
    body(validate_ctx(ctx))
}

/// Validates `ctx` and verifies that `ctx.host` is aligned, serves
/// [`ABI_VERSION`], and covers at least `required_slot_end` readable bytes.
#[allow(
    unsafe_code,
    reason = "C ABI: validates host table header via raw pointer without over-reading"
)]
pub(crate) fn host_view(ctx: &bn_ctx, required_slot_end: usize) -> Option<HostView> {
    let host_ptr = ctx.host;
    if host_ptr.is_null() || !host_ptr.is_aligned() {
        return None;
    }
    let header_ptr = host_ptr.cast::<u32>();
    // SAFETY: `host_ptr` is non-null and aligned; `abi_version` is at offset 0.
    let host_abi_version = unsafe { header_ptr.read() };
    // SAFETY: `size` is at offset 4 of every `bn_host_v1` header.
    let size_ptr = unsafe { header_ptr.add(1) };
    // SAFETY: `size_ptr` points to the readable `size` header field.
    let host_size = unsafe { size_ptr.read() };
    if !host_table_has_slot(host_abi_version, host_size, required_slot_end) {
        return None;
    }
    Some(HostView {
        host: host_ptr,
        host_size,
        host_context: ctx.host_context,
    })
}

/// Reads a validated function-pointer slot at `byte_offset` inside `host`
/// without forming `&bn_host_v1` past `host.size`. Returns `None` if the slot
/// holds a NULL pointer so zero-initialized tables never trigger non-null fn UB.
///
/// # Safety
///
/// `host` must be non-null, aligned for `bn_host_v1`, and cover at least
/// `byte_offset + size_of::<F>()` readable bytes, with `byte_offset` aligned
/// for `F`.
#[allow(
    unsafe_code,
    clippy::cast_ptr_alignment,
    reason = "C ABI: reads one validated nullable function-pointer slot from bn_host_v1"
)]
unsafe fn read_host_slot<F: Copy>(host: *const bn_host_v1, byte_offset: usize) -> Option<F> {
    const {
        assert!(
            size_of::<F>() == size_of::<*const c_void>(),
            "host slot must be pointer-sized"
        );
    }
    // SAFETY: caller verified `byte_offset + size_of::<F>()` is within `host`.
    let slot_bytes = unsafe { host.cast::<u8>().add(byte_offset) };
    // SAFETY: reading as `*const c_void` checks NULL before interpreting as `F`.
    let raw = unsafe { slot_bytes.cast::<*const c_void>().read() };
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` is non-null and `slot_bytes` is aligned and readable for `F`.
    Some(unsafe { slot_bytes.cast::<F>().read() })
}

/// Borrows the exact UTF-8 slice of a host `STRING` argument via
/// `bn_host_v1::string_bytes`, enforcing [`HOST_STRING_MAX_BYTES`] before
/// creating any slice.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated string_bytes slot and constructs a bounded UTF-8 slice"
)]
pub(crate) fn read_host_string(ctx: &bn_ctx, text: *const c_char) -> Option<&str> {
    let view = host_view(ctx, SLOT_STRING_BYTES)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_STRING_BYTES`.
    let string_bytes: BnStringBytes =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, string_bytes)) }?;
    let mut bytes: *const u8 = ptr::null();
    let mut byte_len: u64 = 0;
    let status = string_bytes(view.host_context, text, &raw mut bytes, &raw mut byte_len);
    if status != BN_OK {
        return None;
    }
    let count = usize::try_from(byte_len).ok()?;
    if count > HOST_STRING_MAX_BYTES {
        return None;
    }
    if count == 0 {
        return Some("");
    }
    if bytes.is_null() {
        return None;
    }
    // SAFETY: `string_bytes` returned `BN_OK`, `bytes` is non-null, and
    // `count <= HOST_STRING_MAX_BYTES <= isize::MAX` valid UTF-8 bytes are
    // borrowed for this call.
    let slice = unsafe { std::slice::from_raw_parts(bytes, count) };
    std::str::from_utf8(slice).ok()
}

/// Registers a boxed payload in the host's core ARC table. Drops the payload
/// immediately if registration fails, preventing leaks.
#[allow(
    unsafe_code,
    reason = "C ABI: transfers a heap payload to host ARC with its matching destructor"
)]
pub(crate) fn register_arc_payload<T>(
    ctx: &bn_ctx,
    class: &'static CStr,
    payload: T,
    destructor: BnLibraryDestructor,
) -> Option<u64> {
    let view = host_view(ctx, SLOT_ARC_REGISTER)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_REGISTER`.
    let arc_register: BnArcRegister =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_register)) }?;
    let raw = Box::into_raw(Box::new(payload));
    let handle = arc_register(
        view.host_context,
        class.as_ptr(),
        raw.cast::<c_void>(),
        Some(destructor),
    );
    if handle == 0 {
        // SAFETY: `arc_register` failed and did not take ownership of `raw`.
        drop(unsafe { Box::from_raw(raw) });
        return None;
    }
    Some(handle)
}

/// Releases an ARC handle registered via [`register_arc_payload`] on cleanup
/// paths so no handle or boxed payload can leak.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated arc_release slot to reclaim a registered handle"
)]
pub(crate) fn release_arc_handle(ctx: &bn_ctx, handle: u64) {
    if handle == 0 {
        return;
    }
    let Some(view) = host_view(ctx, SLOT_ARC_RELEASE) else {
        return;
    };
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_RELEASE`.
    let Some(arc_release): Option<BnArcRelease> =
        (unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_release)) })
    else {
        return;
    };
    let _ = arc_release(view.host_context, handle);
}

/// Resolves an ARC handle of `class` to a call-scoped shared reference to its
/// payload, verifying both non-null and alignment.
#[allow(
    unsafe_code,
    reason = "C ABI: host ARC guarantees payload type and liveness for the call"
)]
pub(crate) fn resolve_arc_ref<'a, T>(
    ctx: &'a bn_ctx,
    handle: u64,
    class: &'static CStr,
) -> Option<&'a T> {
    if handle == 0 {
        return None;
    }
    let view = host_view(ctx, SLOT_ARC_RESOLVE)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_RESOLVE`.
    let arc_resolve: BnArcResolve =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_resolve)) }?;
    let raw = arc_resolve(view.host_context, handle, class.as_ptr());
    let typed = raw.cast::<T>();
    if typed.is_null() || !typed.is_aligned() {
        return None;
    }
    // SAFETY: `arc_resolve` verified `handle` belongs to `class`, `typed` is
    // non-null and aligned, and stays alive for the duration of `ctx`.
    Some(unsafe { &*typed })
}

/// Reclaims a boxed payload passed back by the host ARC destructor.
#[allow(
    unsafe_code,
    reason = "C ABI: reclaims the Box allocated by register_arc_payload"
)]
pub(crate) fn destroy_arc_payload<T>(payload: *mut c_void) {
    let typed = payload.cast::<T>();
    if typed.is_null() || !typed.is_aligned() {
        return;
    }
    // SAFETY: `payload` came from `Box::into_raw` in `register_arc_payload`,
    // is non-null and aligned, and the host ARC invokes the destructor at most once.
    drop(unsafe { Box::from_raw(typed) });
}

// ---------------------------------------------------------------------------
// Thread-local bn_report storage (works identically in staticlib and cdylib)
// ---------------------------------------------------------------------------

struct OwnedReport {
    operation: CString,
    message: CString,
    cause: CString,
}

thread_local! {
    /// Holds owned NUL-terminated strings referenced by `(*ctx).report` on this
    /// thread until the next call on the same thread. Both `bni` (`report_texts`)
    /// and `bnc` (`bn_abi_adopt_report`) copy the report strings immediately upon
    /// return before calling `bn_report_clear`.
    static LAST_REPORT: RefCell<Option<OwnedReport>> = const { RefCell::new(None) };
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or("")
}

fn to_cstring_sanitized(text: &str) -> CString {
    let bounded = truncate_utf8(text, MAX_REPORT_PAYLOAD_BYTES);
    if !bounded.as_bytes().contains(&0)
        && let Ok(cstr) = CString::new(bounded)
    {
        return cstr;
    }
    let clean: Vec<u8> = bounded
        .bytes()
        .map(|byte| if byte == 0 { b' ' } else { byte })
        .collect();
    CString::new(clean).unwrap_or_default()
}

/// Clears `(*ctx).report` and releases any previous thread-local report
/// allocation so neither stale errors nor large strings persist across calls.
#[allow(
    unsafe_code,
    reason = "C ABI: clears validated host-owned bn_report at call entry"
)]
pub(crate) fn clear_report(ctx: Option<&bn_ctx>) {
    if let Some(ctx_ref) = ctx {
        let report = ctx_ref.report;
        if !report.is_null() && report.is_aligned() {
            // SAFETY: `report` is non-null, aligned, and owned by the caller frame.
            let slot = unsafe { &mut *report };
            slot.code = BN_OK;
            slot.operation = ptr::null_mut();
            slot.message = ptr::null_mut();
            slot.cause = ptr::null_mut();
        }
    }
    if LAST_REPORT
        .try_with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                *guard = None;
            }
        })
        .is_err()
    {
        // Thread-local storage is already tearing down; nothing left to clear.
    }
}

/// Records an error code and its three texts into `(*ctx).report` backed by
/// this thread's [`LAST_REPORT`] storage. Never panics, even during TLS
/// teardown or reentrant borrow.
#[allow(
    unsafe_code,
    reason = "C ABI: writes thread-local CString pointers into validated host bn_report"
)]
pub(crate) fn record_error(
    ctx: Option<&bn_ctx>,
    code: i32,
    operation: &str,
    message: &str,
    cause: &str,
) -> i32 {
    if let Some(ctx_ref) = ctx {
        let report = ctx_ref.report;
        if !report.is_null() && report.is_aligned() {
            let owned = OwnedReport {
                operation: to_cstring_sanitized(operation),
                message: to_cstring_sanitized(message),
                cause: to_cstring_sanitized(cause),
            };
            if LAST_REPORT
                .try_with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        let stored = guard.insert(owned);
                        // SAFETY: `report` is non-null, aligned, and owned by the caller frame.
                        let slot = unsafe { &mut *report };
                        slot.code = code;
                        slot.operation = stored.operation.as_ptr().cast_mut();
                        slot.message = stored.message.as_ptr().cast_mut();
                        slot.cause = stored.cause.as_ptr().cast_mut();
                    }
                })
                .is_err()
            {
                // Thread-local storage is unavailable during thread teardown.
            }
        }
    }
    code
}

// ---------------------------------------------------------------------------
// HostSink: LogSink backed by validated bn_host_v1 slots
// ---------------------------------------------------------------------------

/// Maximum hostname buffer size for POSIX `gethostname`: RFC 5424 caps
/// `HOSTNAME` at 255 octets, plus 1 byte for a guaranteed NUL terminator.
#[cfg(all(unix, not(target_os = "wasi")))]
const HOSTNAME_BUFFER_BYTES: usize = 256;

/// Machine host name for RFC 5424 SYSLOG `HOSTNAME`, queried via POSIX
/// `gethostname` (Unix) or `COMPUTERNAME` (Windows).
#[cfg(all(unix, not(target_os = "wasi")))]
#[allow(
    unsafe_code,
    reason = "POSIX C ABI: queries machine hostname into a fixed stack buffer"
)]
fn machine_hostname() -> String {
    use std::ffi::c_int;

    unsafe extern "C" {
        fn gethostname(name: *mut c_char, len: usize) -> c_int;
    }

    let mut buffer = [0_u8; HOSTNAME_BUFFER_BYTES];
    // SAFETY: `buffer` is writable for `HOSTNAME_BUFFER_BYTES` bytes.
    let status = unsafe { gethostname(buffer.as_mut_ptr().cast::<c_char>(), buffer.len()) };
    if status != 0 {
        return String::new();
    }
    // POSIX does not guarantee NUL-termination when the hostname is truncated.
    if let Some(last) = buffer.last_mut() {
        *last = 0;
    }
    let end = buffer
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(buffer.len());
    let Some(bytes) = buffer.get(..end) else {
        return String::new();
    };
    std::str::from_utf8(bytes)
        .ok()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_default()
}

/// Machine host name for RFC 5424 SYSLOG `HOSTNAME`, queried via
/// `COMPUTERNAME` (Windows).
#[cfg(windows)]
fn machine_hostname() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_default()
}

/// Machine host name fallback on platforms without POSIX `gethostname` or
/// Windows `COMPUTERNAME`.
#[cfg(not(any(windows, all(unix, not(target_os = "wasi")))))]
fn machine_hostname() -> String {
    String::new()
}

/// Validated `bn_host_v1` sink for one ABI call.
pub(crate) struct HostSink {
    view: HostView,
}

impl HostSink {
    /// Builds a [`HostSink`] covering all `bn_host_v1` slots up to
    /// `timestamp_ms` (allows, console, file append/write/close, timestamp).
    pub(crate) fn from_ctx(ctx: &bn_ctx) -> Option<Self> {
        let view = host_view(ctx, SLOT_TIMESTAMP_MS)?;
        Some(Self { view })
    }

    #[allow(
        unsafe_code,
        reason = "C ABI: reads validated allows slot from bn_host_v1"
    )]
    fn allows(&self, capability: &str) -> bool {
        if !host_table_has_slot(ABI_VERSION, self.view.host_size, SLOT_ALLOWS) {
            return false;
        }
        let Ok(c_name) = CString::new(capability) else {
            return false;
        };
        // SAFETY: `host_size` covers `SLOT_ALLOWS` and `host` is aligned.
        let Some(allows_fn): Option<BnAllows> =
            (unsafe { read_host_slot(self.view.host, offset_of!(bn_host_v1, allows)) })
        else {
            return false;
        };
        allows_fn(self.view.host_context, c_name.as_ptr()) == BN_OK
    }

    /// Queries the host's granted capabilities for `BNLog` destinations.
    pub(crate) fn imports(&self) -> Imports {
        Imports {
            console: self.allows(catalog::text("allows.console")),
            filesystem: self.allows(catalog::text("allows.filesystem")),
        }
    }

    #[allow(
        unsafe_code,
        reason = "C ABI: reads validated console_write slot from bn_host_v1"
    )]
    fn write_console_atomic(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > HOST_TRANSFER_MAX_BYTES {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        if !host_table_has_slot(ABI_VERSION, self.view.host_size, SLOT_CONSOLE_WRITE) {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        }
        let Ok(length) = i64::try_from(bytes.len()) else {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        };
        // SAFETY: `host_size` covers `SLOT_CONSOLE_WRITE` and `host` is aligned.
        let Some(console_write): Option<BnConsoleWrite> =
            (unsafe { read_host_slot(self.view.host, offset_of!(bn_host_v1, console_write)) })
        else {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        };
        let status = console_write(self.view.host_context, bytes.as_ptr(), length);
        if status == BN_OK {
            Ok(())
        } else {
            Err(io_error_from_host_status(status, io::ErrorKind::BrokenPipe))
        }
    }
}

struct HostFile {
    view: HostView,
    file: u64,
}

impl Write for HostFile {
    #[allow(
        unsafe_code,
        reason = "C ABI: reads validated file_write slot from bn_host_v1"
    )]
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.len() > HOST_TRANSFER_MAX_BYTES {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        if !host_table_has_slot(ABI_VERSION, self.view.host_size, SLOT_FILE_WRITE) {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        }
        let Ok(length) = i64::try_from(buffer.len()) else {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        };
        // SAFETY: `host_size` covers `SLOT_FILE_WRITE` and `host` is aligned.
        let Some(file_write): Option<BnFileWrite> =
            (unsafe { read_host_slot(self.view.host, offset_of!(bn_host_v1, file_write)) })
        else {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        };
        let status = file_write(self.view.host_context, self.file, buffer.as_ptr(), length);
        if status == BN_OK {
            Ok(buffer.len())
        } else {
            Err(io_error_from_host_status(status, io::ErrorKind::BrokenPipe))
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for HostFile {
    #[allow(
        unsafe_code,
        reason = "C ABI: reads validated file_close slot from bn_host_v1"
    )]
    fn drop(&mut self) {
        if host_table_has_slot(ABI_VERSION, self.view.host_size, SLOT_FILE_CLOSE) {
            // SAFETY: `host_size` covers `SLOT_FILE_CLOSE` and `host` is aligned.
            let file_close: Option<BnFileClose> =
                unsafe { read_host_slot(self.view.host, offset_of!(bn_host_v1, file_close)) };
            if let Some(file_close) = file_close {
                let _ = file_close(self.view.host_context, self.file);
            }
        }
    }
}

impl LogSink for HostSink {
    #[allow(
        unsafe_code,
        reason = "C ABI: reads validated timestamp_ms slot from bn_host_v1"
    )]
    fn timestamp(&self) -> String {
        // SAFETY: `HostSink::from_ctx` verified `host_size` covers `SLOT_TIMESTAMP_MS`.
        let Some(timestamp_ms): Option<BnTimestampMs> =
            (unsafe { read_host_slot(self.view.host, offset_of!(bn_host_v1, timestamp_ms)) })
        else {
            return time::format_rfc3339(0);
        };
        time::format_rfc3339(timestamp_ms(self.view.host_context))
    }

    fn hostname(&self) -> String {
        machine_hostname()
    }

    fn console(&self, line: &str) -> io::Result<()> {
        // Single atomic write including the trailing LF so concurrent console
        // writers never interleave between line text and newline.
        let mut framed = String::with_capacity(line.len().saturating_add(1));
        framed.push_str(line);
        framed.push('\n');
        self.write_console_atomic(framed.as_bytes())
    }

    #[allow(
        unsafe_code,
        reason = "C ABI: reads validated console_flush slot from bn_host_v1"
    )]
    fn flush_console(&self) -> io::Result<()> {
        if !host_table_has_slot(ABI_VERSION, self.view.host_size, SLOT_CONSOLE_FLUSH) {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        }
        // SAFETY: `host_size` covers `SLOT_CONSOLE_FLUSH` and `host` is aligned.
        let Some(console_flush): Option<BnConsoleFlush> =
            (unsafe { read_host_slot(self.view.host, offset_of!(bn_host_v1, console_flush)) })
        else {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        };
        let status = console_flush(self.view.host_context);
        if status == BN_OK {
            Ok(())
        } else {
            Err(io_error_from_host_status(status, io::ErrorKind::BrokenPipe))
        }
    }

    #[allow(
        unsafe_code,
        reason = "C ABI: reads validated file_open_append slot from bn_host_v1"
    )]
    fn open_append(&self, path: &Path) -> io::Result<Box<dyn Write>> {
        if !host_table_has_slot(ABI_VERSION, self.view.host_size, SLOT_FILE_OPEN_APPEND) {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        }
        let Some(text) = path.to_str() else {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        };
        let Ok(c_path) = CString::new(text) else {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        };
        // SAFETY: `host_size` covers `SLOT_FILE_OPEN_APPEND` and `host` is aligned.
        let Some(file_open_append): Option<BnFileOpenAppend> =
            (unsafe { read_host_slot(self.view.host, offset_of!(bn_host_v1, file_open_append)) })
        else {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        };
        let mut file: u64 = 0;
        let status = file_open_append(self.view.host_context, c_path.as_ptr(), &raw mut file);
        if status != BN_OK {
            return Err(io_error_from_host_status(
                status,
                io::ErrorKind::PermissionDenied,
            ));
        }
        Ok(Box::new(HostFile {
            view: self.view,
            file,
        }))
    }
}
