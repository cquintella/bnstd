// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Generates this library's catalog (`catalog/`) with the generator the
//! core uses for its own.

#![expect(clippy::expect_used, reason = "a build script fails the build")]

/// Each kernel is empty on a processor of another family.
const KERNELS: [&str; 6] = [
    "distance-cpu.c",
    "distance-neon.c",
    "distance-sse2.c",
    "distance-avx2.c",
    "distance-avx512.c",
    "distance-rvv.c",
];

fn main() {
    let manifest =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    bn_catalog_build::generate(&manifest.join("catalog"));
    bn_catalog_build::generate_module_constants(&manifest.join("../../modules/bn/BNSqlite.bn"));
    build_sqlite_vector(&manifest);
}

/// Compiles the sources kept in `vendor/sqlite-vector` with the header of the
/// SQLite that `rusqlite` builds. On x86 only the SSE2 kernels are built, which
/// every 64-bit processor has: the AVX ones need a flag of the compiler, and
/// one code path gives one result on every machine.
fn build_sqlite_vector(manifest: &std::path::Path) {
    let vendor = manifest.join("vendor");
    let kept = vendor.join("sqlite-vector");
    println!("cargo:rerun-if-changed={}", vendor.display());
    let sqlite = std::env::var_os("DEP_SQLITE3_INCLUDE").expect("the header of SQLite");
    let mut build = cc::Build::new();
    build
        .define("SQLITE_CORE", None)
        .include(sqlite)
        .include(&kept)
        .opt_level(3)
        .warnings(false);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
    {
        // Glibc declares strcasestr only with its GNU extensions enabled.
        build.define("_GNU_SOURCE", None);
    }
    let source = kept.join("src");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("out dir"));
    let patched = patch_vector_entry(&source, &out);
    build.include(&source).include(&vendor).include(&out);
    if build.get_compiler().is_like_msvc() {
        let adapted = vendor.join("msvc");
        build
            .file(adapted.join("sqlite-vector.c"))
            .include(adapted)
            .define("strncasecmp", "_strnicmp")
            .define("strcasecmp", "_stricmp");
    } else {
        build.file(patched);
    }
    for kernel in KERNELS {
        build.file(source.join(kernel));
    }
    build.compile("bn_sqlite_vector");
}

/// Keeps the release sources byte-for-byte and applies the process-wide
/// initialization in the translation unit that declares the extension state.
fn patch_vector_entry(source: &std::path::Path, out: &std::path::Path) -> std::path::PathBuf {
    let original =
        std::fs::read_to_string(source.join("sqlite-vector.c")).expect("kept sqlite-vector source");
    let entry = "SQLITE_VECTOR_API int sqlite3_vector_init (";
    let init = "    // get an app global static mutex\n    qmutex = sqlite3_mutex_alloc(SQLITE_MUTEX_STATIC_APP1);\n    \n    // init internal distance functions (do not force CPU)\n    init_distance_functions(false);";
    assert_eq!(
        original.matches(entry).count(),
        1,
        "one registration entry point"
    );
    assert_eq!(original.matches(init).count(), 1, "one process initializer");
    let existing = "if (sqlite3_exec(db, \"SELECT vector_version();\", NULL, NULL, NULL) == SQLITE_OK) return SQLITE_OK;";
    assert_eq!(
        original.matches(existing).count(),
        1,
        "one registration shortcut"
    );
    let patched = original
        .replace(entry, &format!("#include \"process_init.h\"\n\n{entry}"))
        .replace(
            init,
            "    rc = bn_vector_initialize_process();\n    if (rc != SQLITE_OK) return rc;",
        )
        .replace(existing, "if (sqlite3_exec(db, \"SELECT vector_version();\", NULL, NULL, NULL) == SQLITE_OK) return sqlite3_exec(db, VECTOR_INTERNAL_TABLE, NULL, NULL, NULL);");
    let target = out.join("bn-sqlite-vector.c");
    std::fs::write(&target, patched).expect("write sqlite-vector translation unit");
    target
}
