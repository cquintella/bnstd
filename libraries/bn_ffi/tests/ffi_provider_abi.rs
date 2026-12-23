// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNFfi` as an isolated `binding 2` provider: every class and member of
//! `bnffi.md` against a real C library, in `bni`, static `bnc` and
//! `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test compiles a C library and runs the toolchain"
)]

use std::ffi::c_void;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use bn_provider_test::{
    Provider, ScratchDir, assert_outputs, bni_bin, bnstd_root, compile_bnc_static,
};

const FFI: Provider = Provider::new("bn_ffi");

/// Marker in the test programs replaced by the absolute path of the C library.
const LIBRARY_MARKER: &str = "@LIBRARY@";

fn build_c_library(dir: &ScratchDir) -> PathBuf {
    let (name, flags): (&str, &[&str]) = if cfg!(windows) {
        ("bnffi_test.dll", &["-shared"])
    } else if cfg!(target_os = "macos") {
        ("libbnffi_test.dylib", &["-dynamiclib"])
    } else {
        ("libbnffi_test.so", &["-shared", "-fPIC"])
    };
    let library = dir.join(name);
    let compiler = std::env::var("CC").unwrap_or_else(|_| "clang".to_owned());
    let status = Command::new(compiler)
        .args(flags)
        .arg("-o")
        .arg(&library)
        .arg(bnstd_root().join("tests/ffi/bnffi_test.c"))
        .status()
        .expect("run the C compiler");
    assert!(status.success(), "the C test library builds");
    library
}

fn staged_program(dir: &ScratchDir, program: &str) -> PathBuf {
    let library = build_c_library(dir);
    let path = library.display().to_string().replace('\\', "/");
    let source = dir.join("main.bn");
    fs::write(&source, program.replace(LIBRARY_MARKER, &path)).expect("write main.bn");
    source
}

fn assert_program(label: &str, program: &str, expected: &str) {
    let dir = ScratchDir::new(label);
    let source = staged_program(&dir, program);
    assert_outputs(
        label,
        FFI.run_three_modes_in(&dir, label, &source),
        expected,
    );
}

/// Every symbol name `nm` lists for `artifact`.
#[cfg(unix)]
fn symbols(artifact: &Path) -> String {
    let output = Command::new("nm").arg(artifact).output().expect("run nm");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
#[cfg(unix)]
fn provider_neither_defines_nor_imports_the_runtime() {
    let (archive, shared) = FFI.ensure_built();
    for artifact in [archive, shared] {
        let listed = symbols(&artifact);
        assert!(
            listed.contains("bn_ffi_library_info"),
            "{} lists its symbols",
            artifact.display()
        );
        let runtime: Vec<&str> = listed
            .lines()
            .filter(|line| line.contains("bn_rt_"))
            .collect();
        assert!(runtime.is_empty(), "{}: {runtime:?}", artifact.display());
    }
}

#[test]
fn destructors_reject_null_and_misaligned_pointers_without_panicking() {
    let misaligned = std::ptr::without_provenance_mut::<c_void>(1);
    for destroy in [
        bn_ffi::bn_ffi_int8_destroy,
        bn_ffi::bn_ffi_string_destroy,
        bn_ffi::bn_ffi_handle_destroy,
        bn_ffi::bn_ffi_double_array_destroy,
        bn_ffi::bn_ffi_args_destroy,
    ] {
        destroy(std::ptr::null_mut());
        destroy(misaligned);
    }
}

/// One `C.Call` of a two-argument C function per scalar class, with values
/// at the edge of the type.
#[test]
fn every_scalar_class_crosses_with_its_exact_value() {
    let cases = [
        ("Int8", "test_int8", "-128", "1", "0", "-127"),
        ("UInt8", "test_uint8", "254", "1", "0", "255"),
        ("Int16", "test_int16", "-32768", "1", "0", "-32767"),
        ("UInt16", "test_uint16", "65534", "1", "0", "65535"),
        (
            "Int32",
            "test_int32",
            "-2147483647",
            "1",
            "0",
            "-2147483646",
        ),
        (
            "UInt32",
            "test_uint32",
            "4294967294",
            "1",
            "0",
            "4294967295",
        ),
        (
            "Int64",
            "test_int64",
            "-9223372036854775807",
            "1",
            "0",
            "-9223372036854775806",
        ),
        (
            "UInt64",
            "test_uint64",
            "18446744073709551614",
            "1",
            "0",
            "18446744073709551615",
        ),
        ("Int", "test_int", "2147483646", "1", "0", "2147483647"),
        ("UInt", "test_uint", "4294967294", "1", "0", "4294967295"),
        ("Long", "test_long", "-5", "2", "0", "-3"),
        ("ULong", "test_ulong", "7", "2", "0", "9"),
        ("SizeT", "test_sizet", "7", "2", "0", "9"),
        ("Float", "test_float", "1.5", "0.25", "0.0", "1.75"),
        ("Double", "test_double", "2.5", "4.0", "0.0", "10.0"),
        ("Bool", "test_bool", "TRUE", "TRUE", "FALSE", "TRUE"),
    ];
    let mut program = String::from("IMPORT BNFfi AS C\n\nFUNCTION Start() AS VOID\n");
    let mut expected = String::new();
    for (index, (class, symbol, left, right, zero, result)) in cases.iter().enumerate() {
        writeln!(
            program,
            "    LET a{index} AS C.Args = NEW C.Args()\n\
             \x20   a{index}.Add(NEW C.{class}({left}))\n\
             \x20   a{index}.Add(NEW C.{class}({right}))\n\
             \x20   LET r{index} AS C.{class} = NEW C.{class}({zero})\n\
             \x20   LET e{index} AS VOID OR Error = C.Call(\"{LIBRARY_MARKER}\", \"{symbol}\", a{index}, r{index})\n\
             \x20   IF e{index} IS Error THEN\n\
             \x20       PRINT e{index}.Message\n\
             \x20   END IF\n\
             \x20   PRINT \"{class}\", r{index}.Value()"
        )
        .expect("format the program");
        writeln!(expected, "{class} {result}").expect("format the output");
    }
    program.push_str("END FUNCTION\n");
    assert_program("ffi-scalars", &program, &expected);
}

/// Every array class passes its region to C, which sees and changes the
/// program's elements; `WriteTo` and `ReadFrom` copy through a C buffer.
#[test]
fn every_array_class_borrows_and_copies_its_region() {
    let classes = [
        ("ByteArray", "BYTE", "1", "200"),
        ("Int8Array", "INT8", "-1", "-100"),
        ("Int16Array", "INT16", "-1", "-30000"),
        ("Int32Array", "INTEGER", "-1", "-2000000000"),
        ("Int64Array", "INT64", "-1", "-9000000000"),
        ("UInt16Array", "UINT16", "1", "65000"),
        ("UInt32Array", "UINT32", "1", "4000000000"),
        ("UInt64Array", "UINT64", "1", "18000000000000000000"),
        ("FloatArray", "FLOAT32", "0.5", "1.5"),
        ("DoubleArray", "FLOAT", "0.5", "2.25"),
    ];
    let mut program = String::from(
        "IMPORT BNFfi AS C\n\nFUNCTION Start() AS VOID\n\
         \x20   LET size AS C.Args = NEW C.Args()\n\
         \x20   size.Add(NEW C.SizeT(64))\n\
         \x20   LET buffer AS C.HandleResult = NEW C.HandleResult()\n\
         \x20   LET made AS VOID OR Error = C.Call(\"@LIBRARY@\", \"test_alloc_bytes\", size, buffer)\n\
         \x20   LET h AS C.Handle OR NULL = buffer.Value()\n\
         \x20   IF made IS Error OR h IS NULL THEN\n\
         \x20       PRINT \"no buffer\"\n\
         \x20       RETURN\n\
         \x20   END IF\n",
    );
    let mut expected = String::new();
    for (index, (class, element, first, second)) in classes.iter().enumerate() {
        writeln!(
            program,
            "    LET s{index} AS POINTER TO {element}[] = NEW {element}[2]\n\
             \x20   s{index}[0] = {first}\n\
             \x20   s{index}[1] = {second}\n\
             \x20   LET t{index} AS POINTER TO {element}[] = NEW {element}[2]\n\
             \x20   LET from{index} AS C.{class} = NEW C.{class}(s{index})\n\
             \x20   LET into{index} AS C.{class} = NEW C.{class}(t{index})\n\
             \x20   LET w{index} AS VOID OR Error = from{index}.WriteTo(h)\n\
             \x20   LET r{index} AS VOID OR Error = into{index}.ReadFrom(h)\n\
             \x20   PRINT \"{class}\", w{index} IS Error, r{index} IS Error, t{index}[0], t{index}[1]\n\
             \x20   RELEASE s{index}\n\
             \x20   RELEASE t{index}"
        )
        .expect("format the program");
        writeln!(expected, "{class} FALSE FALSE {first} {second}").expect("format the output");
    }
    program.push_str(
        "    LET values AS POINTER TO FLOAT[] = NEW FLOAT[2]\n\
         \x20   values[0] = 1.5\n\
         \x20   values[1] = 2.5\n\
         \x20   LET scale AS C.Args = NEW C.Args()\n\
         \x20   scale.Add(NEW C.DoubleArray(values))\n\
         \x20   values[1] = 4.0\n\
         \x20   scale.Add(NEW C.Int32(2))\n\
         \x20   scale.Add(NEW C.Double(2.0))\n\
         \x20   PRINT scale.Count()\n\
         \x20   LET none AS C.Void = NEW C.Void()\n\
         \x20   LET scaled AS VOID OR Error = C.Call(\"@LIBRARY@\", \"test_double_array_scale\", scale, none)\n\
         \x20   PRINT scaled IS Error, values[0], values[1]\n\
         \x20   RELEASE values\n\
         \x20   LET freed AS C.Args = NEW C.Args()\n\
         \x20   freed.Add(h)\n\
         \x20   LET gone AS VOID OR Error = C.Call(\"@LIBRARY@\", \"test_free_bytes\", freed, none)\n\
         \x20   PRINT gone IS Error\n\
         END FUNCTION\n",
    );
    expected.push_str("3\nFALSE 3.0 8.0\nFALSE\n");
    assert_program("ffi-arrays", &program, &expected);
}

#[test]
fn handles_strings_and_null_results() {
    let program = r#"IMPORT BNFfi AS C

FUNCTION Start() AS VOID
    LET none AS C.Args = NEW C.Args()
    LET out AS C.HandleResult = NEW C.HandleResult()
    PRINT out.Value() IS NULL
    LET text AS VOID OR Error = C.Call("@LIBRARY@", "test_static_string", none, out)
    LET h AS C.Handle OR NULL = out.Value()
    IF text IS Error OR h IS NULL THEN
        PRINT "no handle"
        RETURN
    END IF
    LET first AS STRING OR Error = h.ReadString()
    RELEASE first
    LET second AS STRING OR Error = h.ReadString()
    IF second IS STRING THEN
        PRINT second
    END IF
    LET empty AS VOID OR Error = C.Call("@LIBRARY@", "test_return_null", none, out)
    PRINT empty IS Error, out.Value() IS NULL
    LET words AS C.Args = NEW C.Args()
    words.Add(NEW C.String("olá"))
    LET size AS C.Int32 = NEW C.Int32(0)
    LET counted AS VOID OR Error = C.Call("@LIBRARY@", "test_strlen", words, size)
    PRINT counted IS Error, size.Value()
END FUNCTION
"#;
    assert_program(
        "ffi-handles",
        program,
        "TRUE\nhello from C\nFALSE TRUE\nFALSE 4\n",
    );
}

#[test]
fn every_error_code_of_a_call() {
    let program = r#"IMPORT BNFfi AS C

FUNCTION Report(name AS STRING, outcome AS VOID OR Error) AS VOID
    IF outcome IS Error THEN
        PRINT name, outcome.Code
    ELSE
        PRINT name, "ok"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET none AS C.Args = NEW C.Args()
    LET nothing AS C.Void = NEW C.Void()
    LET library AS STRING = "@LIBRARY@"
    Report("empty library", C.Call("", "f", none, nothing))
    Report("empty symbol", C.Call(library, "", none, nothing))
    Report("no library", C.Call("bn_no_such_library", "f", none, nothing))
    Report("not a library", C.Call("./main.bn", "f", none, nothing))
    Report("no symbol", C.Call(library, "bn_no_such_symbol", none, nothing))
    LET voids AS C.Args = NEW C.Args()
    voids.Add(NEW C.Void())
    Report("void argument", C.Call(library, "test_strlen", voids, nothing))
    LET results AS C.Args = NEW C.Args()
    results.Add(NEW C.HandleResult())
    Report("result argument", C.Call(library, "test_strlen", results, nothing))
    Report("string result", C.Call(library, "test_static_string", none, NEW C.String("")))
END FUNCTION
"#;
    assert_program(
        "ffi-errors",
        program,
        "empty library 1\nempty symbol 1\nno library 2\nnot a library 3\nno symbol 4\n\
         void argument 5\nresult argument 5\nstring result 5\n",
    );
}

#[test]
fn a_handle_has_no_public_constructor() {
    let dir = ScratchDir::new("ffi-private");
    let source = dir.join("main.bn");
    fs::write(
        &source,
        "IMPORT BNFfi AS C\n\nFUNCTION Start() AS VOID\n    LET h AS C.Handle = NEW C.Handle()\nEND FUNCTION\n",
    )
    .expect("write main.bn");
    let checked = Command::new(bn_provider_test::bni_bin())
        .args(["check", "--module-path"])
        .arg(bnstd_root().join("modules/bn"))
        .arg(&source)
        .output()
        .expect("run bni check");
    let stderr = String::from_utf8_lossy(&checked.stderr);
    assert!(!checked.status.success(), "NEW C.Handle() is refused");
    assert!(stderr.contains("PRIVATE_ACCESS"), "{stderr}");
}

/// Builds the C library `bnwhich` in `directory`; its `which` returns `answer`.
fn build_which(directory: &Path, answer: i32) -> PathBuf {
    fs::create_dir_all(directory).expect("create the library directory");
    let source = directory.join("which.c");
    let export = if cfg!(windows) {
        "__declspec(dllexport) "
    } else {
        ""
    };
    fs::write(
        &source,
        format!("{export}int which(void) {{ return {answer}; }}\n"),
    )
    .expect("write which.c");
    let (name, flags): (&str, &[&str]) = if cfg!(windows) {
        ("bnwhich.dll", &["-shared"])
    } else if cfg!(target_os = "macos") {
        ("libbnwhich.dylib", &["-dynamiclib"])
    } else {
        ("libbnwhich.so", &["-shared", "-fPIC"])
    };
    let library = directory.join(name);
    let compiler = std::env::var("CC").unwrap_or_else(|_| "clang".to_owned());
    let status = Command::new(compiler)
        .args(flags)
        .arg("-o")
        .arg(&library)
        .arg(&source)
        .status()
        .expect("run the C compiler");
    assert!(status.success(), "the C library builds");
    library
}

/// Calls `which` of the library named `bnwhich`, without a path.
const WHICH: &str = r#"IMPORT BNFfi AS C

FUNCTION Start() AS VOID
    LET args AS C.Args = NEW C.Args()
    LET answer AS C.Int32 = NEW C.Int32(0)
    LET done AS VOID OR Error = C.Call("bnwhich", "which", args, answer)
    IF done IS Error THEN
        PRINT "error", done.Code
    ELSE
        PRINT answer.Value()
    END IF
END FUNCTION
"#;

fn which_program(dir: &ScratchDir) -> PathBuf {
    let source = dir.join("main.bn");
    fs::write(&source, WHICH).expect("write main.bn");
    source
}

/// `host.libraries.ffi_paths` is searched in order by the three modes, and a
/// library in it may be a symbolic link, as C libraries usually are.
#[test]
fn a_library_name_is_searched_in_the_configured_directories() {
    let dir = ScratchDir::new("ffi-paths");
    let source = which_program(&dir);
    let library = build_which(&dir.join("versioned"), 1);
    build_which(&dir.join("second"), 2);
    let first = dir.join("first");
    fs::create_dir_all(&first).expect("create the first directory");
    let entry = first.join(library.file_name().expect("library file name"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&library, &entry).expect("link the library");
    #[cfg(not(unix))]
    fs::copy(&library, &entry).expect("copy the library");
    assert_outputs(
        "ffi-paths",
        FFI.run_three_modes_with_config(
            &dir,
            "ffi-paths",
            &source,
            "ffi_paths = [\"first\", \"second\"]",
        ),
        "1\n",
    );
}

/// The directories of native providers are never searched for a C library.
#[test]
fn a_native_root_is_not_searched_for_c_libraries() {
    let dir = ScratchDir::new("ffi-separate");
    let source = which_program(&dir);
    build_which(&dir.join("providers"), 1);
    assert_outputs(
        "ffi-separate",
        FFI.run_three_modes_with_config(&dir, "ffi-separate", &source, ""),
        "error 2\n",
    );
}

/// `--ffi-path` comes before the configured directories.
#[test]
fn the_ffi_path_option_comes_before_the_configuration() {
    let dir = ScratchDir::new("ffi-option");
    let source = which_program(&dir);
    build_which(&dir.join("configured"), 1);
    build_which(&dir.join("option"), 2);
    let (_, shared) = FFI.ensure_built();
    let (config, _) = FFI.stage_dynamic_root(&dir, &shared);
    let staged = fs::read_to_string(&config).expect("read bnconfig.toml");
    fs::write(&config, format!("{staged}ffi_paths = [\"configured\"]\n"))
        .expect("write bnconfig.toml");
    let output = Command::new(bni_bin())
        .current_dir(dir.path())
        .env("BN_HOST_CONFIG", &config)
        .args(["run", "--ffi-path", "option", "--module-path"])
        .arg(bnstd_root().join("modules/bn"))
        .arg(&source)
        .output()
        .expect("run bni");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "2\n",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `BN_LIBRARY_PATH` selects no C library, in a static executable included.
#[test]
fn the_environment_selects_no_library() {
    let dir = ScratchDir::new("ffi-environment");
    let source = which_program(&dir);
    let library = build_which(&dir.join("environment"), 1);
    let (archive, _) = FFI.ensure_built();
    let artifact = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let build = compile_bnc_static(
        &source,
        &artifact,
        archive.parent().expect("archive directory"),
    );
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let output = Command::new(&artifact)
        .current_dir(dir.path())
        .env_remove("BN_HOST_CONFIG")
        .env(
            "BN_LIBRARY_PATH",
            library.parent().expect("library directory"),
        )
        .output()
        .expect("run the executable");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "error 2\n");
}
