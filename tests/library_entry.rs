// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A native member enters its library through the shared entry of
//! `bn_provider_abi`, which checks the call before the library's code runs.

use std::fs;
use std::path::{Path, PathBuf};

use bn_provider_test::{Provider, ScratchDir, bnstd_root, run_bni};

/// The library that owns the entry.
const HOME: &str = "bn_provider_abi";
/// The macros that declare a member.
const FORMS: [&str; 5] = [
    "member",
    "na_member",
    "stop_member",
    "void_member",
    "void_stop_member",
];

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read a source directory") {
        let path = entry.expect("read an entry").path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

/// The source files of every library but the home of the entry.
fn library_sources() -> Vec<PathBuf> {
    let libraries = Path::new(env!("CARGO_MANIFEST_DIR")).join("libraries");
    let mut files = Vec::new();
    for library in fs::read_dir(libraries).expect("read libraries") {
        let library = library.expect("read a library").path();
        let source = library.join("src");
        if source.is_dir() && !library.ends_with(HOME) {
            rust_files(&source, &mut files);
        }
    }
    assert!(!files.is_empty(), "no library source was read");
    files
}

#[test]
fn the_member_macros_have_one_home() {
    let copies: Vec<String> = library_sources()
        .iter()
        .flat_map(|path| {
            let text = fs::read_to_string(path).expect("read a source file");
            FORMS
                .iter()
                .filter(|form| text.contains(&format!("macro_rules! {form} ")))
                .map(|form| format!("{}: {form}", path.display()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        copies.is_empty(),
        "declare members with {HOME}: {copies:#?}"
    );
}

/// The attribute that makes a function an export.
const EXPORTED: &str = "#[unsafe(no_mangle)]";
const EXTERN_FN: &str = "extern \"C\" fn ";
/// The entries of `bn_provider_abi::host`: they check the out-slots and the
/// context, clear the report and contain panics; the member macros expand to
/// them.
const ENTRIES: [&str; 6] = [
    "export(",
    "export_with(",
    "export_status(",
    "export_void(",
    "export_or_na(",
    "export_or_na_with(",
];
/// The suffix of a destructor: the host ARC calls it with a payload, without a
/// context.
const DESTRUCTOR: &str = "_destroy";
/// The exports that read nothing the host passes.
const WITHOUT_ARGUMENTS: [&str; 1] = ["bn_std_archive_version"];

/// The text of the function that starts at `text`, to its closing brace.
fn function(text: &str) -> &str {
    let mut depth = 0_usize;
    for (at, letter) in text.char_indices() {
        match letter {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &text[..=at];
                }
            }
            _ => {}
        }
    }
    text
}

/// Each function a source exports by hand: its name, and whether it hands its
/// call to a shared entry.
fn exports(source: &str) -> Vec<(String, bool)> {
    source
        .split(EXPORTED)
        .skip(1)
        .filter_map(|item| {
            let start = item.find(EXTERN_FN)?;
            // Another item (a `static`) ends before the next function starts.
            if item[..start].contains([';', '{', '}']) {
                return None;
            }
            let body = function(&item[start + EXTERN_FN.len()..]);
            let name = body[..body.find('(')?].trim().to_owned();
            let entered = ENTRIES.iter().any(|entry| {
                body.match_indices(entry).any(|(at, _)| {
                    !body[..at].ends_with(|before: char| before.is_alphanumeric() || before == '_')
                })
            });
            Some((name, entered))
        })
        .collect()
}

/// Whether the export `name` needs the entry of a member.
fn is_member(name: &str) -> bool {
    !name.ends_with(DESTRUCTOR) && !WITHOUT_ARGUMENTS.contains(&name)
}

#[test]
fn every_exported_member_uses_the_shared_entry() {
    let mut scanned = 0;
    let mut outside = Vec::new();
    for path in library_sources() {
        let text = fs::read_to_string(&path).expect("read a source file");
        for (name, entered) in exports(&text) {
            scanned += 1;
            if is_member(&name) && !entered {
                outside.push(format!("{}: {name}", path.display()));
            }
        }
    }
    assert!(scanned > 0, "no export was read");
    assert!(
        outside.is_empty(),
        "exports outside the entry of {HOME}: {outside:#?}"
    );
}

#[test]
fn a_planted_export_outside_the_entry_is_found() {
    let planted = r#"
#[unsafe(no_mangle)]
pub static bn_x_library_info: u32 = 0;
#[unsafe(no_mangle)]
pub extern "C" fn bn_x_len(ctx: *const bn_ctx, handle: u64) -> i32 {
    resolve(ctx, handle).map_or(0, |value| { my_export(value) })
}
#[unsafe(no_mangle)]
pub extern "C" fn bn_x_size(ctx: *const bn_ctx, out: *mut i64) -> i32 {
    unsafe { export(ctx, out, body) }
}
#[unsafe(no_mangle)]
pub extern "C" fn bn_x_destroy(payload: *mut c_void) {}
"#;
    let found = exports(planted);
    let outside: Vec<&str> = found
        .iter()
        .filter(|(name, entered)| is_member(name) && !entered)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(found.len(), 3);
    assert_eq!(outside, ["bn_x_len"]);
}

/// `bni` binds every member of a library when it loads it, called or not, and
/// has a call only for the shapes of its list. So a library loads in `bni` only
/// if each member has one; a compiled program would hide a missing shape.
#[test]
fn bni_has_a_call_for_every_member_of_every_library() {
    let directory = ScratchDir::new("library-shapes");
    let mut source = String::new();
    let mut config = None;
    for entry in fs::read_dir(bnstd_root().join("modules/bn")).expect("read the modules") {
        let descriptor = entry.expect("read an entry").path();
        if descriptor.extension().is_none_or(|ext| ext != "binding") {
            continue;
        }
        let text = fs::read_to_string(&descriptor).expect("read a descriptor");
        let archive = text
            .lines()
            .find_map(|line| line.strip_prefix("archive\t"))
            .expect("the descriptor names its library");
        // One short text for each library, in a process that ends after the test.
        let provider = Provider::new(Box::leak(archive.to_owned().into_boxed_str()));
        let (_, shared) = provider.ensure_built();
        config = Some(provider.stage_dynamic_root(&directory, &shared).0);
        let module = descriptor
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("a module name");
        source.push_str(&format!("IMPORT {module} AS {module}Library\n"));
    }
    source.push_str("\nFUNCTION Start() AS VOID\n    PRINT \"loaded\"\nEND FUNCTION\n");
    let program = directory.join("main.bn");
    fs::write(&program, source).expect("write the program");
    let output = run_bni(
        &program,
        directory.path(),
        &config.expect("no descriptor was read"),
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "loaded\n",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
