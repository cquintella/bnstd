// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNString`'s view of the shared bnstd provider harness (`bn_provider_test`),
//! which builds the library's archives once per test process.

#![allow(
    unused_imports,
    reason = "each test target uses its own part of the shared harness"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use bn_provider_test::Provider;
pub(crate) use bn_provider_test::{
    ScratchDir, basicnext_root, bn_rt_archive, bnc_bin, bni_bin, bnstd_profile_dir, bnstd_root,
    compile_bnc_dynamic, compile_bnc_static, dyn_target_dir, run_bni, run_executable,
    set_owner_only_mode,
};

const STRING: Provider = Provider::new("bn_string");

pub(crate) fn shared_lib_name() -> String {
    STRING.shared_lib_name()
}

pub(crate) fn static_lib_name() -> String {
    STRING.static_lib_name()
}

pub(crate) fn ensure_bn_string_built() -> (PathBuf, PathBuf) {
    STRING.ensure_built()
}

pub(crate) fn stage_dynamic_root(dir: &ScratchDir, shared_lib: &Path) -> (PathBuf, PathBuf) {
    STRING.stage_dynamic_root(dir, shared_lib)
}

pub(crate) fn assert_three_way_parity(label: &str, source_text: &str, expected_stdout: &str) {
    STRING.assert_three_way_parity(label, source_text, expected_stdout);
}

/// What every provider written in C begins with: `refuse` stops the call as a
/// host that refuses an allocation does.
const C_PRELUDE: &str = r#"#include <stddef.h>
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
"#;

/// The members of `bn_string`. A provider written in C refuses each one its
/// source does not write.
const MEMBER_EXPORTS: [&str; 27] = [
    "bn_string_chunker_destroy",
    "bn_string_chunker_native_has_next",
    "bn_string_chunker_native_next",
    "bn_string_chunker_new",
    "bn_string_chunker_position",
    "bn_string_native_to_number",
    "bn_string_string_new",
    "bn_string_string_len",
    "bn_string_string_length",
    "bn_string_string_is_empty",
    "bn_string_string_to_lower",
    "bn_string_string_to_upper",
    "bn_string_to_lower",
    "bn_string_to_upper",
    "bn_string_string_concat",
    "bn_string_string_contains",
    "bn_string_string_native_char_at",
    "bn_string_string_native_index_of",
    "bn_string_string_trim",
    "bn_string_string_native_tokenizer",
    "bn_string_string_native_to_number",
    "bn_string_string_to_string",
    "bn_string_tokenizer_new",
    "bn_string_tokenizer_native_has_next",
    "bn_string_tokenizer_native_next",
    "bn_string_tokenizer_reset",
    "bn_string_tokenizer_destroy",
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

/// Builds in `directory` a provider with the interface of `bn_string`, whose
/// members are the ones `members` writes in C: its archive and shared object.
pub(crate) fn build_c_provider(directory: &Path, members: &str) -> (PathBuf, PathBuf) {
    let mut source = format!("{C_PRELUDE}{members}");
    for export in MEMBER_EXPORTS {
        if !members.contains(&format!("{export}(")) {
            source = format!(
                "{source}BN_EXPORT int32_t {export}(const bn_ctx *ctx) {{ return refuse(ctx); }}\n"
            );
        }
    }
    let hash = bn_string::bn_string_library_info
        .interface_hash
        .map(|byte| byte.to_string())
        .join(", ");
    source = format!(
        "{source}BN_EXPORT const bn_library_info bn_string_library_info = {{ 0u, {{{hash}}} }};\n"
    );
    let source_path = directory.join("provider.c");
    assert!(
        fs::write(&source_path, source).is_ok(),
        "write the C source"
    );

    let compiler = std::env::var("CC").unwrap_or_else(|_| "clang".to_owned());
    let archiver = std::env::var("AR").unwrap_or_else(|_| "llvm-ar".to_owned());
    let include = basicnext_root().join("target/debug");
    let object = directory.join("provider.o");
    // Linking a DLL writes an import library with the name of the archive beside
    // it, so the archive has a folder of its own.
    let archive_dir = directory.join("archive");
    assert!(
        fs::create_dir(&archive_dir).is_ok(),
        "create the archive folder"
    );
    let archive = archive_dir.join(static_lib_name());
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
pub(crate) fn three_modes(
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
