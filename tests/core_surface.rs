// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What this repository uses of the Basic Next core is the list of
//! `inventory/core-surface.tsv` and nothing else: the crates its manifests
//! name and the core paths its tests and scripts read. A library that speaks
//! through the library ABI uses no core crate at run time; the pure
//! `bn_core_*` crates use the ones listed as `pure`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const SURFACE: &str = "inventory/core-surface.tsv";
const HEADER: &str = "use\tname\treason";
/// The directory of the core beside this repository.
const CORE: &str = "basicnext";
/// A crate with this prefix has no library ABI.
const PURE_PREFIX: &str = "bn_core_";
const LIBRARIES: &str = "libraries";
/// Where tests and scripts read the core.
const READERS: [&str; 3] = ["tests", "scripts", LIBRARIES];
/// How the readers name a path below the core.
const CORE_ROOTS: [&str; 7] = [
    "../basicnext/",
    "core.join(\"",
    "core_root.join(\"",
    "core_root().join(\"",
    "basicnext_root().join(\"",
    "$core_root/",
    "$CORE_ROOT/",
];
/// The one crate of the core that a library with the ABI uses: the records of the
/// ABI, without an import, through the library that owns the calls.
const ABI_RECORDS: (&str, &str) = ("libraries/bn_provider_abi/Cargo.toml", "bn_abi_layout");
/// This test plants the names it refuses.
const SELF: &str = "tests/core_surface.rs";

/// One use of the core: how, and the crate or path.
type Use = (&'static str, String);

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The use the dependency `name` of `manifest` in `section` is, or why none is allowed.
fn dependency_use(manifest: &str, section: &str, name: &str) -> Result<&'static str, &'static str> {
    if section.contains("dev-dependencies") {
        return Ok("test");
    }
    if section.contains("build-dependencies") {
        return Ok("build");
    }
    let Some(library) = manifest.strip_prefix("libraries/") else {
        return Ok("distribution");
    };
    if library.starts_with(PURE_PREFIX) {
        Ok("pure")
    } else if (manifest, name) == ABI_RECORDS {
        Ok("abi")
    } else {
        Err("a library with the ABI uses the ABI only")
    }
}

/// The core crates `text`, the manifest at `path`, names.
fn manifest_uses(path: &str, text: &str, uses: &mut BTreeSet<Use>, problems: &mut Vec<String>) {
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
            continue;
        }
        let Some((_, rest)) = line.split_once(&format!("{CORE}/")) else {
            continue;
        };
        if line.starts_with('#') {
            continue;
        }
        let target = rest.split('"').next().unwrap_or(rest);
        let name = target.rsplit('/').next().unwrap_or(target);
        match dependency_use(path, section, name) {
            Ok(kind) => {
                uses.insert((kind, name.to_owned()));
            }
            Err(reason) => problems.push(format!("{path}: {name}: {reason}")),
        }
    }
}

/// The core paths `text`, a test or a script, names.
fn path_uses(text: &str, uses: &mut BTreeSet<Use>) {
    let code = text.lines().map(str::trim).filter(|line| {
        !line.starts_with("//") && (!line.starts_with('#') || line.starts_with("#[path"))
    });
    for line in code {
        for marker in CORE_ROOTS {
            for (at, _) in line.match_indices(marker) {
                let path: String = line[at + marker.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || "/._-".contains(*c))
                    .collect();
                let path = path.trim_end_matches(['/', '.']);
                if !path.is_empty() {
                    uses.insert(("path", path.to_owned()));
                }
            }
        }
    }
}

fn files(directory: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(directory).expect("read a source directory") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            if path.file_name().is_none_or(|name| name != "target") {
                files(&path, found);
            }
        } else {
            found.push(path);
        }
    }
}

fn relative(path: &Path) -> String {
    path.strip_prefix(root())
        .expect("a path of this repository")
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every use of the core in this repository, and every forbidden one.
fn repository_uses() -> (BTreeSet<Use>, Vec<String>) {
    let (mut uses, mut problems) = (BTreeSet::new(), Vec::new());
    let mut found = vec![root().join("Cargo.toml")];
    for directory in READERS {
        files(&root().join(directory), &mut found);
    }
    for path in found {
        let name = relative(&path);
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if name == SELF || !matches!(extension, "toml" | "rs" | "sh" | "ps1") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read a source file");
        if name.ends_with("Cargo.toml") {
            manifest_uses(&name, &text, &mut uses, &mut problems);
        } else {
            path_uses(&text, &mut uses);
        }
    }
    (uses, problems)
}

/// The uses the list allows; a row without a reason is refused.
fn listed(text: &str) -> BTreeSet<(String, String)> {
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some(HEADER), "{SURFACE}");
    lines
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            let [kind, name, reason] = fields[..] else {
                panic!("{SURFACE}: three fields in {line:?}");
            };
            assert!(!reason.trim().is_empty(), "{SURFACE}: no reason: {line}");
            (kind.to_owned(), name.to_owned())
        })
        .collect()
}

fn unlisted(uses: &BTreeSet<Use>, allowed: &BTreeSet<(String, String)>) -> Vec<String> {
    uses.iter()
        .filter(|(kind, name)| !allowed.contains(&((*kind).to_owned(), name.clone())))
        .map(|(kind, name)| format!("{kind} {name}"))
        .collect()
}

fn surface() -> BTreeSet<(String, String)> {
    listed(&fs::read_to_string(root().join(SURFACE)).expect("the list of the core surface"))
}

#[test]
fn the_repository_uses_only_the_listed_core() {
    let (uses, problems) = repository_uses();
    assert_eq!(problems, Vec::<String>::new());
    let allowed = surface();
    assert_eq!(unlisted(&uses, &allowed), Vec::<String>::new(), "unlisted");
    let used: BTreeSet<_> = uses
        .into_iter()
        .map(|(kind, name)| (kind.to_owned(), name))
        .collect();
    let stale: Vec<_> = allowed.difference(&used).collect();
    assert!(stale.is_empty(), "listed and not used: {stale:?}");
}

#[test]
fn a_planted_dependency_is_reported() {
    let planted = "[dependencies]\nbn_llvm = { path = \"../../../basicnext/crates/bn_llvm\" }\n";
    let (mut uses, mut problems) = (BTreeSet::new(), Vec::new());
    let pure = "libraries/bn_core_math/Cargo.toml";
    manifest_uses(pure, planted, &mut uses, &mut problems);
    assert_eq!(unlisted(&uses, &surface()), ["pure bn_llvm"]);
    assert!(problems.is_empty());
}

#[test]
fn a_core_crate_in_a_library_with_the_abi_is_reported() {
    for section in ["[dependencies]", "[target.'cfg(unix)'.dependencies]"] {
        let planted = format!(
            "{section}\nbn_catalog = {{ path = \"../../../basicnext/crates/bn_catalog\" }}\n"
        );
        let (mut uses, mut problems) = (BTreeSet::new(), Vec::new());
        let provider = "libraries/bn_web/Cargo.toml";
        manifest_uses(provider, &planted, &mut uses, &mut problems);
        assert_eq!(
            problems,
            ["libraries/bn_web/Cargo.toml: bn_catalog: a library with the ABI uses the ABI only"]
        );
    }
}

#[test]
fn the_records_of_the_abi_have_one_user() {
    for (manifest, name, allowed) in [
        ("bn_provider_abi", "bn_abi_layout", true),
        ("bn_provider_abi", "bn_abi", false),
        ("bn_web", "bn_abi_layout", false),
    ] {
        let planted =
            format!("[dependencies]\n{name} = {{ path = \"../../../basicnext/crates/{name}\" }}\n");
        let (mut uses, mut problems) = (BTreeSet::new(), Vec::new());
        let path = format!("libraries/{manifest}/Cargo.toml");
        manifest_uses(&path, &planted, &mut uses, &mut problems);
        assert_eq!(problems.is_empty(), allowed, "{manifest} {name}");
        assert_eq!(unlisted(&uses, &surface()), Vec::<String>::new());
    }
}

#[test]
fn a_planted_core_path_is_reported() {
    for planted in [
        "let text = root.join(\"../basicnext/crates/bn_rt/src/lib.rs\");",
        "let text = core.join(\"crates/bn_rt/src/lib.rs\");",
        "cat \"$core_root/crates/bn_rt/src/lib.rs\"",
        "#[path = \"../../basicnext/crates/bn_rt/src/lib.rs\"]",
    ] {
        let mut uses = BTreeSet::new();
        path_uses(planted, &mut uses);
        assert_eq!(
            unlisted(&uses, &surface()),
            ["path crates/bn_rt/src/lib.rs"],
            "{planted}"
        );
    }
}
