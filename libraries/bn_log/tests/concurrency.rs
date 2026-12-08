// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Concurrent logging tests for `BNLog`:
//! 1. Multiple OS threads hammering ONE shared `BNLog.Logger` handle via the
//!    exported C ABI (appending to a file + simultaneous error calls verifying
//!    per-thread `bn_report` isolation and zero deadlocks/interleaving).
//! 2. Multiple OS threads logging to console simultaneously verifying single
//!    atomic `console_write` frames (`line + "\n"` in one callback).
//! 3. Multiple compiled `bnc` processes appending concurrently to the SAME
//!    JSON Lines log file with zero lost or corrupted records.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_void};
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::mem::size_of;
use std::ptr;
use std::sync::{Arc, Barrier, Mutex, PoisonError};
use std::thread;

use bn_core_log::codes;
use bn_log::{
    bn_ctx, bn_host_v1, bn_log_logger_close, bn_log_logger_native_write, bn_log_logger_new,
    bn_log_logger_set_level, bn_report,
};

use harness::{
    ScratchDir, compile_bnc_static, ensure_bn_log_built, escape_bn_path, stage_static_home,
};

type DestructorFn = extern "C" fn(*mut c_void);

struct ArcEntry {
    payload: usize,
    destructor: Option<DestructorFn>,
}

struct SharedHostState {
    next_arc: u64,
    arc_table: HashMap<u64, ArcEntry>,
    next_file: u64,
    files: HashMap<u64, File>,
    console_writes: Vec<String>,
}

impl SharedHostState {
    fn new() -> Self {
        Self {
            next_arc: 1,
            arc_table: HashMap::new(),
            next_file: 1,
            files: HashMap::new(),
            console_writes: Vec::new(),
        }
    }
}

impl Drop for SharedHostState {
    fn drop(&mut self) {
        let entries: Vec<ArcEntry> = self.arc_table.drain().map(|(_, entry)| entry).collect();
        for entry in entries {
            if let Some(destroy) = entry.destructor {
                destroy(ptr::with_exposed_provenance_mut(entry.payload));
            }
        }
    }
}

#[allow(unsafe_code, reason = "test host callback accesses shared Mutex state")]
fn state_lock(host_ctx: *mut c_void) -> std::sync::MutexGuard<'static, SharedHostState> {
    // SAFETY: tests keep the boxed Mutex<SharedHostState> alive until all threads join.
    let mutex = unsafe { &*host_ctx.cast::<Mutex<SharedHostState>>() };
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

extern "C" fn host_allows(_: *mut c_void, _: *const c_char) -> i32 {
    0
}

#[allow(unsafe_code, reason = "test host callback reads console_write slice")]
extern "C" fn host_console_write(host_ctx: *mut c_void, bytes: *const u8, length: i64) -> i32 {
    let Ok(len) = usize::try_from(length) else {
        return -3;
    };
    if bytes.is_null() && len > 0 {
        return -3;
    }
    let slice = if len == 0 {
        &[]
    } else {
        // SAFETY: bn_log passed a valid byte slice of `len` bytes.
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    let text = String::from_utf8_lossy(slice).into_owned();
    state_lock(host_ctx).console_writes.push(text);
    0
}

extern "C" fn host_console_flush(_: *mut c_void) -> i32 {
    0
}

#[allow(unsafe_code, reason = "test host callback reads path C string")]
extern "C" fn host_file_open_append(
    host_ctx: *mut c_void,
    path: *const c_char,
    out: *mut u64,
) -> i32 {
    if path.is_null() || out.is_null() {
        return -3;
    }
    // SAFETY: bn_log passed a valid NUL-terminated path string.
    let Ok(path_str) = unsafe { CStr::from_ptr(path) }.to_str() else {
        return -3;
    };
    let Ok(file) = OpenOptions::new().create(true).append(true).open(path_str) else {
        return -2;
    };
    let mut state = state_lock(host_ctx);
    let id = state.next_file;
    state.next_file += 1;
    state.files.insert(id, file);
    // SAFETY: `out` was checked non-null.
    unsafe {
        *out = id;
    }
    0
}

#[allow(unsafe_code, reason = "test host callback reads file_write slice")]
extern "C" fn host_file_write(
    host_ctx: *mut c_void,
    file_id: u64,
    bytes: *const u8,
    length: i64,
) -> i32 {
    let Ok(len) = usize::try_from(length) else {
        return -3;
    };
    if bytes.is_null() && len > 0 {
        return -3;
    }
    let slice = if len == 0 {
        &[]
    } else {
        // SAFETY: bn_log passed a valid byte slice of `len` bytes.
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    let mut state = state_lock(host_ctx);
    let Some(file) = state.files.get_mut(&file_id) else {
        return -6;
    };
    if file.write_all(slice).is_ok() { 0 } else { -6 }
}

extern "C" fn host_file_close(host_ctx: *mut c_void, file_id: u64) -> i32 {
    let mut state = state_lock(host_ctx);
    state.files.remove(&file_id);
    0
}

extern "C" fn host_timestamp_ms(_: *mut c_void) -> i64 {
    1_791_450_303_250
}

extern "C" fn host_invoke(_: *mut c_void, _: u64, _: *const u64, _: i64) -> i32 {
    -3
}

extern "C" fn host_arc_register(
    host_ctx: *mut c_void,
    _: *const c_char,
    payload: *mut c_void,
    destructor: Option<DestructorFn>,
) -> u64 {
    let mut state = state_lock(host_ctx);
    let id = state.next_arc;
    state.next_arc += 1;
    state.arc_table.insert(
        id,
        ArcEntry {
            payload: payload.expose_provenance(),
            destructor,
        },
    );
    id
}

extern "C" fn host_arc_resolve(host_ctx: *mut c_void, id: u64, _: *const c_char) -> *mut c_void {
    let state = state_lock(host_ctx);
    state.arc_table.get(&id).map_or(ptr::null_mut(), |entry| {
        ptr::with_exposed_provenance_mut(entry.payload)
    })
}

extern "C" fn host_arc_retain(_: *mut c_void, _: u64) -> i32 {
    0
}

extern "C" fn host_arc_release(_: *mut c_void, _: u64) -> i32 {
    0
}

#[allow(unsafe_code, reason = "test host callback reads NUL-terminated CStr")]
extern "C" fn host_string_bytes(
    _: *mut c_void,
    text: *const c_char,
    out_bytes: *mut *const u8,
    out_len: *mut u64,
) -> i32 {
    if text.is_null() {
        if !out_bytes.is_null() {
            // SAFETY: out_bytes checked non-null.
            unsafe {
                *out_bytes = ptr::null();
            }
        }
        if !out_len.is_null() {
            // SAFETY: out_len checked non-null.
            unsafe {
                *out_len = 0;
            }
        }
        return 0;
    }
    // SAFETY: test passes valid CString pointers.
    let bytes = unsafe { CStr::from_ptr(text) }.to_bytes();
    if !out_bytes.is_null() {
        // SAFETY: out_bytes checked non-null.
        unsafe {
            *out_bytes = bytes.as_ptr();
        }
    }
    if !out_len.is_null() {
        // SAFETY: out_len checked non-null.
        unsafe {
            *out_len = u64::try_from(bytes.len()).unwrap_or(0);
        }
    }
    0
}

extern "C" fn host_string_new(_: *mut c_void, _: *const u8, _: i64, _: *mut *mut c_char) -> i32 {
    -3
}
extern "C" fn host_string_release(_: *mut c_void, _: *mut c_char) -> i32 {
    0
}
extern "C" fn host_file_open(_: *mut c_void, _: *const c_char, _: i32, _: *mut u64) -> i32 {
    -3
}
extern "C" fn host_file_read(_: *mut c_void, _: u64, _: *mut u8, _: i64, _: *mut i64) -> i32 {
    -3
}

fn build_host_table() -> bn_host_v1 {
    bn_host_v1 {
        abi_version: 0,
        size: u32::try_from(size_of::<bn_host_v1>()).unwrap_or(0),
        allows: host_allows,
        console_write: host_console_write,
        console_flush: host_console_flush,
        file_open_append: host_file_open_append,
        file_write: host_file_write,
        file_close: host_file_close,
        timestamp_ms: host_timestamp_ms,
        invoke: host_invoke,
        arc_register: host_arc_register,
        arc_resolve: host_arc_resolve,
        arc_retain: host_arc_retain,
        arc_release: host_arc_release,
        string_bytes: host_string_bytes,
        string_new: host_string_new,
        string_release: host_string_release,
        file_open: host_file_open,
        file_read: host_file_read,
    }
}

fn pack_event(user: &str, detail: &str, code: i32) -> CString {
    let code_s = code.to_string();
    let wire = format!(
        "0:0:0:{}:{}{}:{}{}:{}",
        user.len(),
        user,
        detail.len(),
        detail,
        code_s.len(),
        code_s
    );
    CString::new(wire).unwrap_or_else(|error| unreachable!("wire CString: {error}"))
}

fn empty_report() -> bn_report {
    bn_report {
        code: 0,
        operation: ptr::null_mut(),
        message: ptr::null_mut(),
        cause: ptr::null_mut(),
    }
}

fn make_ctx(host_addr: usize, state_addr: usize, report: *mut bn_report) -> bn_ctx {
    bn_ctx {
        abi_version: 0,
        size: u32::try_from(size_of::<bn_ctx>()).unwrap_or(0),
        host: ptr::with_exposed_provenance(host_addr),
        host_context: ptr::with_exposed_provenance_mut(state_addr),
        copy: ptr::null_mut(),
        report,
    }
}

fn extract_unique_messages(contents: &str, expected: usize) {
    let lines: Vec<&str> = contents.lines().collect();
    assert_eq!(
        lines.len(),
        expected,
        "expected exactly {expected} lines, got {}",
        lines.len()
    );
    let mut seen: HashSet<String> = HashSet::with_capacity(expected);
    for line in &lines {
        assert!(
            line.starts_with("{\"fields\":{") && line.ends_with('}'),
            "corrupted or interleaved JSON line: {line}"
        );
        let marker = "\"message\":\"";
        let msg = line.find(marker).and_then(|pos| {
            let rest = line.get(pos + marker.len()..)?;
            rest.get(..rest.find('"')?)
        });
        assert!(msg.is_some(), "missing message field in line: {line}");
        if let Some(msg) = msg {
            assert!(seen.insert(msg.to_owned()), "duplicate record: {msg}");
        }
    }
    assert_eq!(seen.len(), expected, "unique message count matches");
}

#[allow(unsafe_code, reason = "reads NUL-terminated report text")]
fn cstr_text(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: bn_log writes valid NUL-terminated CStrings into bn_report.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

#[test]
fn concurrent_threads_sharing_one_logger_write_exact_jsonl_and_isolate_errors() {
    const WRITERS: usize = 8;
    const PER_THREAD: usize = 200;
    const ERROR_THREADS: usize = 2;

    let scratch = ScratchDir::new("conc-ffi");
    let log_path = scratch.join("shared.jsonl");
    let dest_c = CString::new(log_path.to_string_lossy().as_ref())
        .unwrap_or_else(|error| unreachable!("dest CString: {error}"));

    let host_table = Box::new(build_host_table());
    let host_ptr_addr = (&raw const *host_table).expose_provenance();
    let host_state = Box::new(Mutex::new(SharedHostState::new()));
    let state_ptr_addr = (&raw const *host_state).expose_provenance();

    let mut report = empty_report();
    let ctx = make_ctx(host_ptr_addr, state_ptr_addr, &raw mut report);

    let mut handle: u64 = 0;
    let status = bn_log_logger_new(
        &raw const ctx,
        c"conc".as_ptr(),
        c"JSON".as_ptr(),
        dest_c.as_ptr(),
        &raw mut handle,
    );
    assert_eq!(status, 0, "open shared logger");
    assert_ne!(handle, 0, "handle must be non-zero");

    let barrier = Arc::new(Barrier::new(WRITERS + ERROR_THREADS));
    let mut threads = Vec::new();
    for tid in 0..WRITERS {
        let barrier = Arc::clone(&barrier);
        threads.push(thread::spawn(move || {
            let mut local_report = empty_report();
            let local_ctx = make_ctx(host_ptr_addr, state_ptr_addr, &raw mut local_report);
            let user = format!("t{tid}");
            barrier.wait();
            for seq in 0..PER_THREAD {
                let msg = CString::new(format!("msg-{tid}-{seq}"))
                    .unwrap_or_else(|error| unreachable!("msg CString: {error}"));
                let fields = pack_event(
                    &user,
                    &format!("seq-{seq}"),
                    i32::try_from(seq).unwrap_or(0),
                );
                let rc = bn_log_logger_native_write(
                    &raw const local_ctx,
                    handle,
                    2,
                    msg.as_ptr(),
                    fields.as_ptr(),
                );
                assert_eq!(rc, 0, "writer {tid} seq {seq} failed with {rc}");
                assert_eq!(local_report.code, 0, "writer {tid} report must stay clear");
            }
        }));
    }

    for etid in 0..ERROR_THREADS {
        let barrier = Arc::clone(&barrier);
        threads.push(thread::spawn(move || {
            let mut local_report = empty_report();
            let local_ctx = make_ctx(host_ptr_addr, state_ptr_addr, &raw mut local_report);
            barrier.wait();
            for seq in 0..100 {
                let bad_level = 100 + i32::try_from(etid * 1000 + seq).unwrap_or(0);
                let rc = bn_log_logger_set_level(&raw const local_ctx, handle, bad_level);
                assert_eq!(rc, codes::INVALID_ARGUMENT, "invalid level code");
                assert_eq!(local_report.code, codes::INVALID_ARGUMENT, "report code");
                assert_eq!(
                    cstr_text(local_report.operation),
                    "BNLog.Logger.SetLevel",
                    "report operation"
                );
                assert!(
                    cstr_text(local_report.message).contains(&bad_level.to_string()),
                    "thread-local error message must match this thread's level {bad_level}"
                );
            }
        }));
    }

    for thread_handle in threads {
        assert!(thread_handle.join().is_ok(), "worker thread panicked");
    }
    assert_eq!(
        bn_log_logger_close(&raw const ctx, handle, 1000),
        0,
        "close shared logger"
    );

    let contents = fs::read_to_string(&log_path)
        .unwrap_or_else(|error| unreachable!("read log file: {error}"));
    extract_unique_messages(&contents, WRITERS * PER_THREAD);

    drop(host_state);
    drop(host_table);
}

#[test]
fn concurrent_console_writes_emit_one_atomic_newline_terminated_frame_per_record() {
    const WRITERS: usize = 8;
    const PER_THREAD: usize = 150;

    let host_table = Box::new(build_host_table());
    let host_ptr_addr = (&raw const *host_table).expose_provenance();
    let host_state = Box::new(Mutex::new(SharedHostState::new()));
    let state_ptr_addr = (&raw const *host_state).expose_provenance();

    let mut report = empty_report();
    let ctx = make_ctx(host_ptr_addr, state_ptr_addr, &raw mut report);

    let mut handle: u64 = 0;
    assert_eq!(
        bn_log_logger_new(
            &raw const ctx,
            c"stdout-conc".as_ptr(),
            c"JSON".as_ptr(),
            c"CONSOLE".as_ptr(),
            &raw mut handle
        ),
        0,
        "open console logger"
    );

    let barrier = Arc::new(Barrier::new(WRITERS));
    let mut threads = Vec::new();
    for tid in 0..WRITERS {
        let barrier = Arc::clone(&barrier);
        threads.push(thread::spawn(move || {
            let mut local_report = empty_report();
            let local_ctx = make_ctx(host_ptr_addr, state_ptr_addr, &raw mut local_report);
            let fields = pack_event(&format!("c{tid}"), "atomic", 1);
            barrier.wait();
            for seq in 0..PER_THREAD {
                let msg = CString::new(format!("con-{tid}-{seq}"))
                    .unwrap_or_else(|error| unreachable!("msg CString: {error}"));
                assert_eq!(
                    bn_log_logger_native_write(
                        &raw const local_ctx,
                        handle,
                        2,
                        msg.as_ptr(),
                        fields.as_ptr()
                    ),
                    0,
                    "console write failed"
                );
            }
        }));
    }
    for thread_handle in threads {
        assert!(thread_handle.join().is_ok(), "console worker panicked");
    }
    assert_eq!(
        bn_log_logger_close(&raw const ctx, handle, 1000),
        0,
        "close console logger"
    );

    let writes = host_state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .console_writes
        .clone();
    assert_eq!(
        writes.len(),
        WRITERS * PER_THREAD,
        "every record must issue exactly ONE atomic console_write call (line + LF)"
    );
    for frame in &writes {
        assert!(
            frame.starts_with("{\"fields\":{") && frame.ends_with("}\n"),
            "non-atomic console frame: {frame:?}"
        );
        assert_eq!(
            frame.bytes().filter(|&b| b == b'\n').count(),
            1,
            "exactly one LF per frame: {frame:?}"
        );
    }

    drop(host_state);
    drop(host_table);
}

#[test]
fn concurrent_compiled_processes_append_without_interleaving_to_shared_file() {
    const PROCS: usize = 6;
    const PER_PROC: usize = 100;

    let (static_lib, _) = ensure_bn_log_built();
    let scratch = ScratchDir::new("conc-procs");
    let static_home = stage_static_home(&scratch, &static_lib);
    let log_file = scratch.join("multi-proc.jsonl");

    let source_path = scratch.join("worker.bn");
    let program = format!(
        r#"IMPORT BNLog AS Log
IMPORT HOST.FileSystem AS FS

FUNCTION Start() AS VOID
    LET worker AS STRING = HOST.Args[1]
    LET logger AS Log.Logger OR Error = Log.Logger.New("proc", "JSON", "{}")
    IF logger IS Error THEN
        STOP 1
    END IF
    LET ev AS Log.Event
    ev.service = "multi-proc"
    ev.user = worker
    FOR i AS INTEGER = 0 TO 99
        ev.code = i + 1
        LET res AS VOID OR Error = logger.Info("p-" + worker + "-" + STR(i), ev)
        IF res IS Error THEN
            STOP 2
        END IF
    END FOR
    LET closed AS VOID OR Error = logger.Close(1000)
    IF closed IS Error THEN
        STOP 3
    END IF
END FUNCTION
"#,
        escape_bn_path(&log_file)
    );
    assert!(fs::write(&source_path, program).is_ok(), "write worker.bn");

    let exe = scratch.join(format!("worker{}", std::env::consts::EXE_SUFFIX));
    let built = compile_bnc_static(&source_path, &static_home, &exe);
    assert!(
        built.status.success(),
        "compile worker failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );

    let mut children = Vec::with_capacity(PROCS);
    for worker_id in 0..PROCS {
        let child = std::process::Command::new(&exe)
            .arg(format!("w{worker_id}"))
            .env_remove("BN_LIBRARY_PATH")
            .env_remove("BN_HOST_CONFIG")
            .spawn()
            .unwrap_or_else(|error| unreachable!("spawn worker {worker_id}: {error}"));
        children.push((worker_id, child));
    }

    for (worker_id, mut child) in children {
        let status = child
            .wait()
            .unwrap_or_else(|error| unreachable!("wait worker {worker_id}: {error}"));
        assert!(
            status.success(),
            "worker {worker_id} exited with {status:?}"
        );
    }

    let contents = fs::read_to_string(&log_file)
        .unwrap_or_else(|error| unreachable!("read log file: {error}"));
    extract_unique_messages(&contents, PROCS * PER_PROC);
}
