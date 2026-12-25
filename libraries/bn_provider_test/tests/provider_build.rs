// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The libraries a test runs programs with are built apart from the folder of
//! the `cargo test` that runs it: a build there would replace the files the
//! rest of the run still needs.

#![allow(clippy::expect_used, reason = "integration test")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bn_provider_test::{Provider, bnstd_profile_dir};

const PACKAGES: [&str; 3] = ["bn_crypto", "bn_dispatch", "bn_web"];

/// When each file of [`PACKAGES`] directly in `folder` was written. The other
/// files there say nothing: the check an editor runs on save writes them too.
fn libraries(folder: &Path) -> BTreeMap<PathBuf, SystemTime> {
    std::fs::read_dir(folder)
        .expect("read the build folder")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| {
            path.file_stem().is_some_and(|stem| {
                let stem = stem.to_string_lossy();
                PACKAGES.contains(&stem.trim_start_matches("lib"))
            })
        })
        .map(|path| {
            let written = path.metadata().and_then(|data| data.modified());
            (path, written.expect("when it was written"))
        })
        .collect()
}

#[test]
fn a_provider_is_built_outside_the_folder_of_the_running_tests() {
    let running = bnstd_profile_dir();
    let before = libraries(&running);
    for package in PACKAGES.into_iter().chain([PACKAGES[0]]) {
        let (archive, shared) = Provider::new(package).ensure_built();
        for file in [archive, shared] {
            assert_ne!(
                file.parent(),
                Some(running.as_path()),
                "{} is in the folder of the running tests",
                file.display()
            );
        }
    }
    assert_eq!(
        libraries(&running),
        before,
        "the build replaced files of the running tests"
    );
}

const FROM_ANOTHER_PACKAGE: &str = "BN_TEST_FROM_ANOTHER_PACKAGE";

/// `cargo test` gives each package its own `CARGO_MANIFEST_DIR` and `OUT_DIR`, and a
/// build script in the tree of `bn_web` runs again when one changes.
#[test]
fn the_tests_of_another_package_find_the_libraries_built() {
    let web = Provider::new("bn_web");
    let (_, shared) = web.ensure_built();
    if std::env::var_os(FROM_ANOTHER_PACKAGE).is_some() {
        return;
    }
    let written = || {
        let data = shared.metadata().expect("the library");
        data.modified().expect("when it was written")
    };
    let before = written();
    let other = std::process::Command::new(std::env::current_exe().expect("this program"))
        .args([
            "--exact",
            "the_tests_of_another_package_find_the_libraries_built",
        ])
        .env(FROM_ANOTHER_PACKAGE, "1")
        .env("CARGO_MANIFEST_DIR", "/another/package")
        .env("OUT_DIR", "/another/package/out")
        .output()
        .expect("run this test as another package");
    assert!(
        other.status.success(),
        "{}",
        String::from_utf8_lossy(&other.stdout)
    );
    assert_eq!(written(), before, "bn_web was built again");
}
