// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use bn_provider_test::{ScratchDir, assert_outputs, bn_rt_archive, bnc_bin, bni_bin, bnstd_root};
use std::process::Command;

#[test]
fn distribution_module_runs_the_companion_example_in_all_modes() {
    let modules = bnstd_root().join("modules/bn");
    assert!(
        !modules.join("BNJson.binding").exists(),
        "legacy BNJson descriptor"
    );
    let example = bnstd_root().join("examples/serialization");
    let source = example.join("main.bn");
    let scratch = ScratchDir::new("json-source-only");
    let interpreted = Command::new(bni_bin())
        .current_dir(scratch.path())
        .env_remove("BN_LIBRARY_PATH")
        .args(["run", "--module-path"])
        .arg(&modules)
        .arg(&source)
        .output()
        .expect("run the serialization example");
    let native = |dynamic| {
        let binary = scratch.join(format!("example-{dynamic}{}", std::env::consts::EXE_SUFFIX));
        let mut compiler = Command::new(bnc_bin());
        compiler
            .current_dir(scratch.path())
            .env_remove("BN_LIBRARY_PATH")
            .env("BN_RT_LIB", bn_rt_archive())
            .arg("--module-path")
            .arg(&modules);
        if dynamic {
            compiler.arg("--dynamic-libraries");
        }
        let build = compiler
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .output()
            .expect("compile example");
        assert!(
            build.status.success(),
            "dynamic={dynamic}: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        Command::new(binary)
            .current_dir(scratch.path())
            .env_remove("BN_LIBRARY_PATH")
            .output()
            .expect("run compiled example")
    };
    assert_outputs(
        "BNJson companion example",
        (interpreted, native(false), native(true)),
        "{\"name\":\"eagle\",\"wings\":2}\neagle\n2\ndecode-error TRUE\n",
    );
}
