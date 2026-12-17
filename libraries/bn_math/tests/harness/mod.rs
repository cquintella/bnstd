// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNMath`'s view of the shared bnstd provider harness (`bn_provider_test`).

#![allow(
    unused_imports,
    reason = "each test target uses its own part of the shared harness"
)]

use std::path::{Path, PathBuf};
use std::process::Output;

use bn_provider_test::Provider;
pub(crate) use bn_provider_test::{ScratchDir, bnc_bin, bni_bin, bnstd_root};

const MATH: Provider = Provider::new("bn_math");

pub(crate) fn ensure_bn_math_built() -> (PathBuf, PathBuf) {
    MATH.ensure_built()
}

pub(crate) fn stage_dynamic_root(dir: &ScratchDir, shared_lib: &Path) -> (PathBuf, PathBuf) {
    MATH.stage_dynamic_root(dir, shared_lib)
}

pub(crate) fn run_three_modes(label: &str, source_path: &Path) -> (Output, Output, Output) {
    MATH.run_three_modes(label, source_path)
}

pub(crate) fn assert_three_way_parity(label: &str, source_text: &str, expected_stdout: &str) {
    MATH.assert_three_way_parity(label, source_text, expected_stdout);
}

pub(crate) fn assert_three_way_stop(label: &str, source_text: &str, diagnostic: &str) {
    MATH.assert_three_way_stop(label, source_text, diagnostic);
}
