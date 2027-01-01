// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Every library's state lives in one archive. A compiled program links one
//! static archive per imported library; when one archive carries its own
//! copy of another library's crate, the two copies keep separate handle
//! tables, and a handle made by one is unknown to the other (a frame from
//! `BNSqlite.Connection.Query` read by `BNData`). A library reaches another
//! only through its exported C ABI symbols.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ARCHIVE_FIELD: &str = "archive";
const DESCRIPTOR_EXTENSION: &str = "binding";
const NM_TOOLS: [&str; 2] = ["llvm-nm", "nm"];
/// `nm` type letters of a symbol the archive only references.
const UNDEFINED_TYPES: [&str; 3] = ["U", "w", "v"];
/// The runtime of a program: one copy, in the host.
const RUNTIME_CRATE: &str = "bn_rt";
const RUNTIME_SYMBOL_PREFIX: &str = "bn_rt_";

fn library_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The archive of every library a module descriptor names.
fn library_archives() -> Vec<String> {
    let modules = library_root().join("modules/bn");
    let mut archives: Vec<String> = fs::read_dir(&modules)
        .expect("read the module descriptors")
        .map(|entry| entry.expect("descriptor entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == DESCRIPTOR_EXTENSION)
        })
        .flat_map(|path| {
            fs::read_to_string(&path)
                .expect("read a module descriptor")
                .lines()
                .filter_map(|line| {
                    let mut fields = line.split('\t');
                    (fields.next() == Some(ARCHIVE_FIELD))
                        .then(|| fields.next().map(str::to_owned))
                        .flatten()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    archives.sort();
    archives.dedup();
    archives
}

fn archive_path(archive: &str) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| library_root().join("target"), PathBuf::from);
    let file_name = if cfg!(windows) {
        format!("{archive}.lib")
    } else {
        format!("lib{archive}.a")
    };
    target.join("debug").join(file_name)
}

fn nm_tool() -> PathBuf {
    NM_TOOLS
        .into_iter()
        .find_map(|name| {
            std::env::var_os("PATH").and_then(|paths| {
                std::env::split_paths(&paths)
                    .map(|directory| {
                        directory.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
                    })
                    .find(|path| path.is_file())
            })
        })
        .expect("llvm-nm or nm is required for the archive isolation gate")
}

/// The symbols `archive` defines (not the ones it only references).
fn defined_symbols(nm: &Path, archive: &Path) -> Vec<String> {
    symbols_of(nm, archive, |kind| !UNDEFINED_TYPES.contains(&kind))
}

/// The symbols `archive` defines and the ones it references.
fn all_symbols(nm: &Path, archive: &Path) -> Vec<String> {
    symbols_of(nm, archive, |_| true)
}

fn symbols_of(nm: &Path, archive: &Path, accepts: impl Fn(&str) -> bool) -> Vec<String> {
    let output = Command::new(nm).arg(archive).output().expect("run nm");
    assert!(
        output.status.success(),
        "nm {}: {}",
        archive.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace().rev();
            let symbol = fields.next()?;
            let kind = fields.next()?;
            accepts(kind).then(|| symbol.to_owned())
        })
        .collect()
}

/// Whether a mangled `symbol` belongs to crate `name`: both Rust manglings
/// write the crate as `<length><name>` after `_` (v0) or `N` (legacy).
fn belongs_to(symbol: &str, name: &str) -> bool {
    let needle = format!("{}{name}", name.len());
    symbol.match_indices(&needle).any(|(start, _)| {
        let before = symbol[..start].chars().next_back();
        let after = symbol[start + needle.len()..].chars().next();
        matches!(before, Some('_' | 'N'))
            && !after.is_some_and(|c| c.is_ascii_lowercase() || c == '_')
    })
}

#[test]
fn crate_ownership_reads_both_rust_manglings() {
    assert!(belongs_to(
        "__RNvNtCsXljlapHrSO_7bn_data13dataframe_abi8registry",
        "bn_data"
    ));
    assert!(belongs_to(
        "__ZN7bn_data13dataframe_abi8registry17h0E",
        "bn_data"
    ));
    assert!(!belongs_to(
        "__RNvCs9rFRcbbWDtV_12bn_core_data4text",
        "bn_data"
    ));
    assert!(!belongs_to("__RNvCsA_10bn_data_ext4text", "bn_data"));
    assert!(belongs_to(
        "__RNvNtCsev6BNrf0GFk_5bn_rt6policy9open_path",
        RUNTIME_CRATE
    ));
    assert!(!belongs_to(
        "__RNvNtCsev6BNrf0GFk_10bn_runtime4heap",
        RUNTIME_CRATE
    ));
}

#[test]
fn no_library_archive_carries_another_librarys_code() {
    let nm = nm_tool();
    let archives = library_archives();
    assert!(
        !archives.is_empty(),
        "no module descriptor names an archive"
    );
    let mut embedded: BTreeMap<String, usize> = BTreeMap::new();
    for archive in &archives {
        let path = archive_path(archive);
        assert!(
            path.is_file(),
            "{} is missing; build the libraries first",
            path.display()
        );
        let symbols = defined_symbols(&nm, &path);
        for other in archives.iter().filter(|other| *other != archive) {
            let count = symbols.iter().filter(|s| belongs_to(s, other)).count();
            if count > 0 {
                embedded.insert(format!("{archive} carries {other}"), count);
            }
        }
    }
    assert!(
        embedded.is_empty(),
        "a library archive defines another library's symbols (separate handle tables): {embedded:#?}"
    );
}

#[test]
fn no_library_keeps_a_handle_table() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let libraries_dir = manifest_dir.join("libraries");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(&libraries_dir).expect("read libraries dir") {
        let entry = entry.expect("dir entry");
        if !entry.path().is_dir() {
            continue;
        }
        let src_dir = entry.path().join("src");
        if src_dir.is_dir() {
            let mut stack = vec![src_dir];
            while let Some(dir) = stack.pop() {
                for item in std::fs::read_dir(&dir).expect("read src dir") {
                    let item = item.expect("src item");
                    let path = item.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if path.extension().is_some_and(|e| e == "rs") {
                        let text = std::fs::read_to_string(&path).expect("read rust source");
                        if text.contains("bn_copy_abi::table") {
                            offenders.push(format!("{} calls bn_copy_abi::table", path.display()));
                        }
                    }
                }
            }
        }
    }
    let bindings_dir = manifest_dir.join("modules/bn");
    for entry in std::fs::read_dir(&bindings_dir).expect("read modules/bn dir") {
        let path = entry.expect("binding entry").path();
        if path.extension().is_some_and(|e| e == "binding") {
            let text = std::fs::read_to_string(&path).expect("read binding");
            for (idx, line) in text.lines().enumerate() {
                let fields: Vec<&str> = line.split('\t').collect();
                if fields.first() == Some(&"handle") && fields.len() != 3 {
                    offenders.push(format!(
                        "{}:{} uses non-ARC handle record ({} fields)",
                        path.display(),
                        idx + 1,
                        fields.len()
                    ));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "library crates must not keep handle tables: {offenders:#?}"
    );
}

/// A library reaches the host only through the host table, which applies the
/// capability ceiling and the file policy of the program. A runtime of its own
/// would hold another policy, that no configuration reaches.
#[test]
fn no_library_carries_or_calls_the_runtime() {
    let nm = nm_tool();
    let mut found = Vec::new();
    for archive in library_archives() {
        let path = archive_path(&archive);
        assert!(path.is_file(), "{} is missing", path.display());
        let symbols = all_symbols(&nm, &path);
        assert!(!symbols.is_empty(), "{archive}: no symbol was read");
        found.extend(
            symbols
                .iter()
                .filter(|symbol| {
                    belongs_to(symbol, RUNTIME_CRATE)
                        || symbol
                            .trim_start_matches('_')
                            .starts_with(RUNTIME_SYMBOL_PREFIX)
                })
                .map(|symbol| format!("{archive}: {symbol}")),
        );
    }
    assert!(
        found.is_empty(),
        "a library defines or references the runtime instead of the host table: {found:#?}"
    );
}
