// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Server.Static` of a directory the file policy refuses fails at the mount
//! with `Web.UNAVAILABLE`, and its text names the directory and the policy.

#![allow(clippy::expect_used, reason = "integration test")]

use std::fs;
use std::path::PathBuf;

use bn_provider_test::{Provider, ScratchDir};

/// The directories are the lines `{allowed}`, `{refused}` and `{missing}`.
const PROGRAM: &str = r#"IMPORT BNWeb AS Web

FUNCTION Report(name AS STRING, mounted AS VOID OR Error) AS VOID
    IF mounted IS Error THEN
        PRINT name, mounted.Code = Web.UNAVAILABLE, mounted.Code = Web.INVALID_ARGUMENT, mounted.Message
    ELSE
        PRINT name, "mounted"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
    Report("allowed", server.Static("/allowed", "{allowed}"))
    Report("refused", server.Static("/refused", "{refused}"))
    Report("missing", server.Static("/missing", "{missing}"))
END FUNCTION
"#;

/// How the program loses the right to read a directory.
enum Policy {
    /// Only the first directory is a read root.
    ReadRoot,
    /// The host configuration denies the whole file system.
    Denied,
}

/// Runs the program under `policy` in the three modes; each must print
/// `expected`.
fn check(label: &str, policy: &Policy, expected: &str) {
    let web = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);
    let dir = ScratchDir::new(label);
    let place = |name: &str| {
        let path = dir.join(name);
        fs::create_dir_all(&path).expect("create a directory");
        fs::canonicalize(path).expect("canonical directory")
    };
    let quoted = |path: PathBuf| path.to_str().expect("a UTF-8 path").replace('\\', "\\\\");
    let missing = quoted(place("allowed").join("none"));
    let (allowed, refused) = (quoted(place("allowed")), quoted(place("refused")));
    let fill = |text: &str| {
        text.replace("{allowed}", &allowed)
            .replace("{refused}", &refused)
            .replace("{missing}", &missing)
    };
    let source = dir.join("main.bn");
    fs::write(&source, fill(PROGRAM)).expect("write the program");
    let (bni, compiled, dynamic) = match policy {
        Policy::ReadRoot => {
            let root = fs::canonicalize(dir.join("allowed")).expect("canonical root");
            let root = root.to_str().expect("a UTF-8 path");
            let options = ["--sandbox", "--read-root", root];
            web.run_three_modes_with_options(&dir, label, &source, &options)
        }
        Policy::Denied => {
            let denied = "[host.filesystem]\nmode = \"deny\"";
            web.run_three_modes_with_config(&dir, label, &source, denied)
        }
    };
    let expected = fill(expected).replace("\\\\", "\\");
    for (mode, output) in [("bni", bni), ("bnc", compiled), ("dynamic", dynamic)] {
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            expected,
            "{mode}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn a_directory_outside_the_read_roots_fails_at_the_mount() {
    check(
        "static-outside",
        &Policy::ReadRoot,
        "allowed mounted\n\
         refused TRUE FALSE the HOST.FileSystem policy does not let the program read the directory {refused}\n\
         missing FALSE TRUE static directory not found or invalid\n",
    );
}

#[test]
fn a_denied_file_system_refuses_every_directory() {
    check(
        "static-denied",
        &Policy::Denied,
        "allowed TRUE FALSE the HOST.FileSystem policy does not let the program read the directory {allowed}\n\
         refused TRUE FALSE the HOST.FileSystem policy does not let the program read the directory {refused}\n\
         missing TRUE FALSE the HOST.FileSystem policy does not let the program read the directory {missing}\n",
    );
}
