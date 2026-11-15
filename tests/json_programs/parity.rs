// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{bnc, bni, workspace_root};
use std::fs;
use std::process::Command;

fn native_matches_interpreter(relative_path: &str) {
    let path = workspace_root().join(relative_path);
    let output_path = std::env::temp_dir().join(format!(
        "basicnext-parity-{}-{}",
        std::process::id(),
        relative_path.replace(['/', '.'], "_")
    ));
    let _ = fs::remove_file(&output_path);
    let built = bnc()
        .args([path.as_os_str(), "-o".as_ref(), output_path.as_os_str()])
        .output()
        .expect("run bnc");
    assert_eq!(
        built.status.code(),
        Some(0),
        "build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let compiled = Command::new(&output_path)
        .output()
        .expect("run compiled artifact");
    let interpreted = bni()
        .args(["run".as_ref(), path.as_os_str()])
        .output()
        .expect("run interpreter");
    let _ = fs::remove_file(&output_path);
    assert_eq!(
        compiled.status.code(),
        interpreted.status.code(),
        "status code"
    );
    assert_eq!(compiled.stdout, interpreted.stdout, "stdout");
}

/// `BNJson` failures carry the shared `bn_core_json` report on both
/// backends (bnjson.md "Errors"); `Parse` of invalid text is an `Error`,
/// not a stop, and reads that succeed keep their value.
#[test]
fn json_errors_match_across_backends() {
    let path = "tests/host/json_errors.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run fixture");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "TRUE BNJson.Json.Parse cannot parse the text as JSON\n\
         pardal\n\
         TRUE BNJson.Json.GetString no member \"age\"\n\
         TRUE member \"n\" is not of type STRING the value there is a number\n\
         TRUE BNJson.Json.GetIntegerAt the index must be at least 0 and less than the array length 1\n\
         1\n\
         TRUE BNJson.Json.Length the document is a number, not an object or array\n\
         TRUE BNJson.Json.SetString only an object accepts this operation\n\
         TRUE the document is an object, not an array\n\
         [1]\n"
    );
    native_matches_interpreter(path);
}

#[test]
fn build_lowers_bnjson_parse_stringify_matching_interpreter() {
    native_matches_interpreter("tests/grammar/valid/bnjson-parse-stringify.bn");
}

#[test]
fn build_lowers_bnjson_dom_object_matching_interpreter() {
    native_matches_interpreter("tests/grammar/valid/bnjson-dom-object.bn");
}

#[test]
fn build_lowers_bnjson_companion_matching_interpreter() {
    native_matches_interpreter("tests/modules/bnjson-companion/main.bn");
}
