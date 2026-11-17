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

fn native_and_interpreter_print(relative_path: &str, expected: &str) {
    let path = workspace_root().join(relative_path);
    let output = bni()
        .args(["run".as_ref(), path.as_os_str()])
        .output()
        .expect("run interpreter");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    native_matches_interpreter(relative_path);
}

#[test]
fn data_errors_match_across_backends() {
    let path = "tests/host/data_errors.bn";
    let output = bni()
        .args(["run", workspace_root().join(path).to_str().expect("path")])
        .output()
        .expect("run fixture");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "TRUE BNData.DataFrame.AddIntegerColumn\n\
         TRUE BNData.DataFrame.SetLabel\n\
         TRUE BNData.DataFrame.Mean\n\
         TRUE BNData.DataFrame.GetString\n\
         TRUE BNData.WriteCSV\n\
         TRUE BNData.ReadCSV\n"
    );
    native_matches_interpreter(path);
}

#[test]
fn build_preserves_dataframe_error_values() {
    native_matches_interpreter("tests/fixtures/build-dataframe-errors.bn");
}

#[test]
fn build_lowers_bndata_empty_frame_lifecycle_matching_interpreter() {
    native_matches_interpreter("tests/fixtures/bndata-import.bn");
}

#[test]
fn data_failure_messages_carry_their_facts() {
    native_and_interpreter_print(
        "tests/host/data_messages.bn",
        "duplicate column name \"x\"\n\
         column length 3 does not match frame row count 2\n\
         column \"nope\" not found\n\
         column \"absent\" not found\n\
         column index 5 out of range for frame with 1 columns\n\
         row index 7 out of range for frame with 2 rows\n\
         destination length 5 does not match column length 2\n\
         row counts differ: left frame has 2, right frame has 3\n\
         left key column \"nokey\" not found\n\
         TRUE duplicate column name \"q\"\n\
         TRUE a column label must not be empty\n\
         FALSE\n\
         TRUE row index -5 out of range for frame with 2 rows\n\
         TRUE cannot use -3 as the slice bound\n\
         FALSE 12 7 NA\n",
    );
}

#[test]
fn bndata_operations_on_a_narrowed_receiver_build_natively() {
    native_and_interpreter_print(
        "tests/fixtures/bndata-csv.bn",
        "2 2 age\nAna\n35 31.5\n31.5\n31.5 28.0 35.0\n2 2\n1 1\n",
    );
}
