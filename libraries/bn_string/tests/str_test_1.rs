// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#[allow(dead_code, reason = "shared integration harness")]
mod harness;

#[cfg(unix)]
#[test]
fn str_test_1_scratch_directory_is_private() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = harness::ScratchDir::new("private-permissions");
    let permissions = std::fs::metadata(dir.path())
        .unwrap_or_else(|error| unreachable!("scratch directory metadata: {error}"))
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(permissions, 0o700, "scratch directory must be private");
}
