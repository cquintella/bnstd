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

use std::path::{Path, PathBuf};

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
