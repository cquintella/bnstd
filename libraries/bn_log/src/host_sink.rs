// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! BNLog host sink built on the shared ABI-0 boundary.

use std::ffi::{CString, c_char};
use std::io::{self, Write};
use std::mem::{offset_of, size_of};
use std::path::Path;

use bn_core_log::{Imports, LogSink, catalog, time};

use crate::abi_types::{
    ABI_VERSION, BN_OK, BnAllows, BnConsoleFlush, BnConsoleWrite, BnFileClose, BnFileOpenAppend,
    BnFileWrite, BnTimestampMs, HOST_TRANSFER_MAX_BYTES, bn_ctx, bn_host_v1, host_table_has_slot,
    io_error_from_host_status,
};

use bn_provider_abi::host::{HostView, host_view, read_host_slot};
pub(crate) use bn_provider_abi::host::{
    clear_report, destroy_arc_payload, read_host_string, record_error, register_arc_payload,
    release_arc_handle, resolve_arc_ref, with_validated_ctx,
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
