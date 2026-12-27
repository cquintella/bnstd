// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `CharAt` and `Next` never turn a failure into a value (`bnstring.md`), on
//! `bni`, static `bnc` and `bnc --dynamic-libraries`.
//!
//! No program makes the host refuse one character, so the failure comes from a
//! provider written in C: it has the interface of `bn_string`, serves the
//! module as it is, and stops where the real one stops when the host refuses.
//! That the real provider stops there, and keeps its cursor, is tested beside
//! its exports.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use harness::{
    ScratchDir, assert_three_way_parity, basicnext_root, compile_bnc_dynamic, compile_bnc_static,
    ensure_bn_string_built, run_bni, run_executable, shared_lib_name, stage_dynamic_root,
    static_lib_name,
};

/// A `String` of one character and a `Tokenizer` with a field left, whose
/// text the host refuses to hold.
const REFUSING_PROVIDER: &str = r#"#include <stddef.h>
#include <stdint.h>
#include "bn_abi.h"

#if defined(_WIN32)
#define BN_EXPORT __declspec(dllexport)
#else
#define BN_EXPORT __attribute__((visibility("default")))
#endif

#define STOP 3

static int payload;

static int32_t refuse(const bn_ctx *ctx) {
    ctx->report->code = STOP;
    ctx->report->operation = (char *)"";
    ctx->report->message = (char *)"ALLOCATION_TOO_LARGE";
    ctx->report->cause = (char *)"";
    return STOP;
}

BN_EXPORT void bn_string_string_destroy(void *value) { (void)value; }
BN_EXPORT void bn_string_tokenizer_destroy(void *value) { (void)value; }

BN_EXPORT int32_t bn_string_string_new(const bn_ctx *ctx, const char *text, uint64_t *out) {
    (void)text;
    *out = ctx->host->arc_register(
        ctx->host_context, "BNString.String", &payload, bn_string_string_destroy);
    return 0;
}

BN_EXPORT int32_t bn_string_tokenizer_new(
    const bn_ctx *ctx, const char *text, const char *sep, uint64_t *out
) {
    (void)text;
    (void)sep;
    *out = ctx->host->arc_register(
        ctx->host_context, "BNString.Tokenizer", &payload, bn_string_tokenizer_destroy);
    return 0;
}

BN_EXPORT int32_t bn_string_string_len(const bn_ctx *ctx, uint64_t handle, int64_t *out) {
    (void)ctx;
    (void)handle;
    *out = 1;
    return 0;
}

BN_EXPORT int32_t bn_string_tokenizer_native_has_next(
    const bn_ctx *ctx, uint64_t handle, int32_t *out
) {
    (void)ctx;
    (void)handle;
    *out = 1;
    return 0;
}

BN_EXPORT int32_t bn_string_string_native_char_at(const bn_ctx *ctx) { return refuse(ctx); }
BN_EXPORT int32_t bn_string_tokenizer_native_next(const bn_ctx *ctx) { return refuse(ctx); }
"#;

/// The other exports of `bn_string`: the programs of this file call none.
const UNUSED_EXPORTS: [&str; 21] = [
    "bn_string_native_to_number_kind",
    "bn_string_native_to_int32",
    "bn_string_native_to_int64",
    "bn_string_native_to_float",
    "bn_string_string_length",
    "bn_string_string_is_empty",
    "bn_string_string_to_lower",
    "bn_string_string_to_upper",
    "bn_string_to_lower",
    "bn_string_to_upper",
    "bn_string_string_concat",
    "bn_string_string_contains",
    "bn_string_string_native_index_of",
    "bn_string_string_trim",
    "bn_string_string_native_tokenizer",
    "bn_string_string_native_number_kind",
    "bn_string_string_native_number_int32",
    "bn_string_string_native_number_int64",
    "bn_string_string_native_number_float",
    "bn_string_string_to_string",
    "bn_string_tokenizer_reset",
];

fn run_tool(command: &mut Command) {
    let output = command
        .output()
        .unwrap_or_else(|error| unreachable!("run {command:?}: {error}"));
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Builds the refusing provider in `directory`: its archive and shared object.
fn build_refusing_provider(directory: &Path) -> (PathBuf, PathBuf) {
    let mut source = REFUSING_PROVIDER.to_owned();
    for export in UNUSED_EXPORTS {
        assert!(
            writeln!(
                source,
                "BN_EXPORT int32_t {export}(const bn_ctx *ctx) {{ return refuse(ctx); }}"
            )
            .is_ok(),
            "write the C source"
        );
    }
    let hash = bn_string::bn_string_library_info
        .interface_hash
        .map(|byte| byte.to_string())
        .join(", ");
    assert!(
        writeln!(
            source,
            "BN_EXPORT const bn_library_info bn_string_library_info = {{ 0u, {{{hash}}} }};"
        )
        .is_ok(),
        "write the C source"
    );
    let source_path = directory.join("refusing.c");
    assert!(
        fs::write(&source_path, source).is_ok(),
        "write the C source"
    );

    let compiler = std::env::var("CC").unwrap_or_else(|_| "clang".to_owned());
    let archiver = std::env::var("AR").unwrap_or_else(|_| "llvm-ar".to_owned());
    let include = basicnext_root().join("target/debug");
    let object = directory.join("refusing.o");
    let archive = directory.join(static_lib_name());
    let shared = directory.join(shared_lib_name());
    let compile = |mode: &str, output: &Path| {
        let mut command = Command::new(&compiler);
        command.args(["-Wall", "-Werror", mode]);
        if !cfg!(windows) {
            command.arg("-fPIC");
        }
        command.arg("-I").arg(&include).arg(&source_path);
        run_tool(command.arg("-o").arg(output));
    };
    compile("-c", &object);
    compile("-shared", &shared);
    run_tool(Command::new(archiver).arg("crs").arg(&archive).arg(&object));
    (archive, shared)
}

/// Runs `program` in the three modes with the given provider.
fn three_modes(
    directory: &ScratchDir,
    program: &str,
    (archive, shared): &(PathBuf, PathBuf),
) -> [(&'static str, Output); 3] {
    let source = directory.join("main.bn");
    assert!(fs::write(&source, program).is_ok(), "write the program");
    let (config, _) = stage_dynamic_root(directory, shared);
    let static_dir = archive.parent().unwrap_or_else(|| Path::new("."));
    let static_exe = directory.join(format!("static{}", std::env::consts::EXE_SUFFIX));
    let dynamic_exe = directory.join(format!("dynamic{}", std::env::consts::EXE_SUFFIX));
    for built in [
        compile_bnc_static(&source, &static_exe, static_dir),
        compile_bnc_dynamic(&source, &dynamic_exe),
    ] {
        assert!(
            built.status.success(),
            "bnc: {}",
            String::from_utf8_lossy(&built.stderr)
        );
    }
    [
        ("bni", run_bni(&source, directory.path(), &config)),
        (
            "bnc static",
            run_executable(&static_exe, directory.path(), None),
        ),
        (
            "bnc dynamic",
            run_executable(&dynamic_exe, directory.path(), Some(&config)),
        ),
    ]
}

/// Every mode prints `before`, then stops with `diagnostic` at the call of the
/// program, naming each of `facts`.
fn assert_stops(outputs: &[(&str, Output)], case: &str, diagnostic: &str, facts: &[&str]) {
    for (mode, output) in outputs {
        let report = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{case}, {mode}: {report}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            "before\n",
            "{case}, {mode}"
        );
        assert!(
            report.starts_with(&format!("error[{diagnostic}]")),
            "{case}, {mode}: {report}"
        );
        for fact in facts.iter().chain(&["main.bn:6:"]) {
            assert!(
                report.contains(fact),
                "{case}, {mode}, no {fact:?}: {report}"
            );
        }
    }
}

fn program(object: &str, call: &str) -> String {
    format!(
        "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET value AS {object}
    PRINT \"before\"
    PRINT {call}
    PRINT \"after\"
END FUNCTION
"
    )
}

#[test]
fn native_failure_stops_char_at_and_next() {
    for (object, call, member) in [
        (
            "S.String = NEW S.String(\"a\")",
            "value.CharAt(0)",
            "BNString.String.CharAt",
        ),
        (
            "S.Tokenizer = NEW S.Tokenizer(\"a\", \",\")",
            "value.Next()",
            "BNString.Tokenizer.Next",
        ),
    ] {
        let directory = ScratchDir::new("native-failure");
        let provider = build_refusing_provider(directory.path());
        let outputs = three_modes(&directory, &program(object, call), &provider);
        assert_stops(&outputs, call, "ALLOCATION_TOO_LARGE", &[member]);
    }
}

#[test]
fn native_failure_char_at_outside_the_text_names_the_index_and_the_length() {
    let provider = ensure_bn_string_built();
    for (text, index, length) in [
        ("ação", "-1", 4),
        ("ação", "4", 4),
        ("ação", "2147483647", 4),
        ("ação", "-2147483647", 4),
        ("", "0", 0),
        ("", "-1", 0),
    ] {
        let directory = ScratchDir::new("char-at-outside");
        let call = format!("value.CharAt({index})");
        let program = program(&format!("S.String = NEW S.String(\"{text}\")"), &call);
        let outputs = three_modes(&directory, &program, &provider);
        assert_stops(
            &outputs,
            &format!("{text:?}, {call}"),
            "INDEX_OUT_OF_BOUNDS",
            &[&format!("Index {index} "), &format!("bound: {length})")],
        );
    }
}

/// The end is `EOF`, an empty field is `""`, and `CharAt` is a `STRING`.
#[test]
fn native_failure_leaves_the_end_and_the_empty_field_apart() {
    let program = "\
IMPORT BNString AS S

FUNCTION Fields(tokens AS S.Tokenizer) AS VOID
    LET open AS BOOLEAN = TRUE
    WHILE open
        LET field AS STRING OR EOF = tokens.Next()
        IF field IS STRING THEN
            PRINT \"[\" + field + \"]\"
        ELSE
            open = FALSE
        END IF
    END WHILE
    PRINT \"end\", tokens.Next() IS EOF
END FUNCTION

FUNCTION Start() AS VOID
    LET tokens AS S.Tokenizer = NEW S.Tokenizer(\",a,,ç,\", \",\")
    Fields(tokens)
    tokens.Reset()
    Fields(tokens)
    Fields(NEW S.Tokenizer(\"\", \",\"))
    Fields(NEW S.Tokenizer(\"a\", \"\"))
    LET text AS S.String = NEW S.String(\"ação\")
    LET second AS STRING = text.CharAt(1)
    PRINT text.CharAt(0) + second + text.CharAt(3)
END FUNCTION
";
    let fields = "[]\n[a]\n[]\n[ç]\n[]\nend TRUE\n";
    assert_three_way_parity(
        "end-and-empty-field",
        program,
        &format!("{fields}{fields}[]\nend TRUE\nend TRUE\naço\n"),
    );
}
