// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{bni, dual_parity, workspace_root};

fn native_matches_interpreter(relative_path: &str) {
    dual_parity(relative_path, None);
}

/// BNJson errors retain their codes and operation names across execution modes.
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
        "TRUE BNJson.Json.Parse Invalid JSON input\n\
         pardal\n\
         TRUE BNJson.Json.GetString JSON key not found\n\
         TRUE JSON value type mismatch GetString\n\
         TRUE BNJson.Json.GetIntegerAt GetIntegerAt\n\
         1\n\
         TRUE BNJson.Json.Length JSON value type mismatch\n\
         TRUE BNJson.Json.SetString SetString\n\
         TRUE JSON value type mismatch\n\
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
