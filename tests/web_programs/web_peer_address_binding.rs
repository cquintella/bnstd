// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A program that imports `HOST.Net` binds a library member's
//! `Net.Address OR Error` result to its own `Net.Address OR Error`: the
//! library's signature and the program name one `HOST.Net.Address` type, so
//! the binding checks, runs and compiles alike on both backends.

use super::support::{TestDir, bni, compile_native, run, workspace_root};
use std::process::Command;
use std::time::Duration;

const PROGRAM: &str = "tests/host/web_peer_address_binding.bn";
const PROCESS_TIMEOUT: Duration = Duration::from_secs(60);
const EXPECTED: &str = "peer error\nsame identity TRUE\n";

#[test]
fn library_host_net_result_binds_to_the_program_host_net_type_on_both_backends() {
    let source = workspace_root().join(PROGRAM);
    let interpreted = run(bni().arg("run").arg(&source), None, PROCESS_TIMEOUT).expect("run bni");
    assert_eq!(
        String::from_utf8_lossy(&interpreted.stdout),
        EXPECTED,
        "bni: {}",
        String::from_utf8_lossy(&interpreted.stderr)
    );
    let directory = TestDir::new("web-peer-address-binding").expect("directory");
    let artifact = compile_native(&source, &directory);
    let compiled = run(&mut Command::new(&artifact), None, PROCESS_TIMEOUT).expect("run artifact");
    assert_eq!(String::from_utf8_lossy(&compiled.stdout), EXPECTED, "bnc");
}
