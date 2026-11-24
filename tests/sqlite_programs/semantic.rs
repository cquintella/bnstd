// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{bni, workspace_root};

#[test]
fn bnsqlite_companion_fixtures_validate_semantic_rules() {
    let missing_path = workspace_root().join("tests/modules/bnsqlite-missing-companion/main.bn");
    let missing_out = bni()
        .args(["run", missing_path.to_str().expect("path")])
        .output()
        .expect("run bni");
    assert!(!missing_out.status.success());
    let stderr = String::from_utf8_lossy(&missing_out.stderr);
    assert!(
        stderr.contains("TYPE_MISMATCH"),
        "expected TYPE_MISMATCH, got: {stderr}"
    );

    let ok_path = workspace_root().join("tests/modules/bnsqlite-companion/main.bn");
    let ok_out = bni()
        .args(["run", ok_path.to_str().expect("path")])
        .output()
        .expect("run bni");
    assert!(
        ok_out.status.success(),
        "expected success, got: {}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&ok_out.stdout).trim(),
        "sqlite-companion-ok"
    );
}
