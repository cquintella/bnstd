// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::expect_used,
    reason = "integration test suite"
)]

#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/mod.rs"]
mod support;

use std::fs;
use std::process::Command;
use support::{TestDir, bnc, bni, workspace_root};

#[test]
fn executes_bnpallet_and_bngraphics_reexported_color_constants_on_both_backends() {
    let path = workspace_root().join("tests/fixtures/bngraphics.bn");
    let dir = TestDir::new("graphics-parity").expect("create parity test dir");
    let output_path = dir.join(format!("program{}", std::env::consts::EXE_SUFFIX));

    let interpreted = bni()
        .args(["run".as_ref(), path.as_os_str()])
        .output()
        .expect("run interpreter");
    assert_eq!(
        interpreted.status.code(),
        Some(0),
        "interpreted failed: {}",
        String::from_utf8_lossy(&interpreted.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&interpreted.stdout),
        "255 16711680 6697881\n",
        "interpreter output mismatch"
    );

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
    let _ = fs::remove_file(&output_path);

    assert_eq!(
        compiled.status.code(),
        Some(0),
        "compiled artifact failed: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&compiled.stdout),
        "255 16711680 6697881\n",
        "compiled output mismatch"
    );
}

#[test]
fn every_color_constant_in_bnpallet_spec_matches_module_and_bngraphics_reexport() {
    let spec = fs::read_to_string(workspace_root().join("language/0.7/bnpallet.md"))
        .expect("read bnpallet.md contract");
    let module = fs::read_to_string(workspace_root().join("modules/bn/BNPallet.bn"))
        .expect("read BNPallet.bn module");
    let graphics = fs::read_to_string(workspace_root().join("modules/bn/BNGraphics.bn"))
        .expect("read BNGraphics.bn module");

    assert!(
        !workspace_root()
            .join("modules/bn/BNPallet.binding")
            .exists(),
        "BNPallet is source-only and must not ship a native binding"
    );
    assert!(
        graphics
            .lines()
            .any(|line| line.trim() == "EXPORT IMPORT BNPallet AS Color"),
        "BNGraphics must re-export BNPallet as Color"
    );

    let constants: Vec<(&str, &str)> = module
        .lines()
        .filter_map(|line| line.trim().strip_prefix("EXPORT CONST "))
        .filter_map(|constant| constant.split_once(" AS UINT32 = "))
        .collect();
    assert_eq!(
        constants.len(),
        148,
        "BNPallet must export 148 color constants"
    );
    // The table of the contract is the module's: names, order, hexadecimal and
    // decimal values.
    let expected: Vec<String> = constants
        .iter()
        .map(|(name, value)| {
            let digits = value.strip_prefix("0x").expect("a hexadecimal value");
            let decimal = u32::from_str_radix(digits, 16).expect("a UINT32");
            format!("| `{name}` | `{value}` | {decimal} |")
        })
        .collect();
    let listed: Vec<&str> = spec
        .lines()
        .filter(|line| line.starts_with("| `"))
        .collect();
    assert_eq!(listed, expected);
}

#[test]
fn bnpallet_colors_work_with_host_console_on_both_backends() {
    let dir = TestDir::new("bnpallet-console-parity").expect("create console parity test dir");
    let source_path = dir.join("console_palette.bn");
    let output_path = dir.join(format!("console_palette{}", std::env::consts::EXE_SUFFIX));
    let program = "\
IMPORT BNPallet AS Color
IMPORT HOST.Console AS Console

FUNCTION Start() AS VOID
    Console.HideCursor()
    Console.Cls(Color.NAVY)
    Console.SetForeground(Color.GOLD)
    Console.ShowCursor()
    Console.Flush()
    PRINT \"CONSOLE_OK\"
END FUNCTION
";
    fs::write(&source_path, program).expect("write console palette fixture");

    let interpreted = bni()
        .args(["run".as_ref(), source_path.as_os_str()])
        .output()
        .expect("run interpreter");
    assert_eq!(
        interpreted.status.code(),
        Some(0),
        "interpreted failed: {}",
        String::from_utf8_lossy(&interpreted.stderr)
    );

    let built = bnc()
        .args([
            source_path.as_os_str(),
            "-o".as_ref(),
            output_path.as_os_str(),
        ])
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
    let _ = fs::remove_file(&output_path);

    assert_eq!(
        compiled.status.code(),
        Some(0),
        "compiled artifact failed: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let interp_out = String::from_utf8_lossy(&interpreted.stdout).replace("\r\n", "\n");
    let native_out = String::from_utf8_lossy(&compiled.stdout).replace("\r\n", "\n");
    assert_eq!(interp_out, native_out, "bni/bnc stdout mismatch");
    assert!(
        interp_out.contains("\x1b[2J\x1b[H"),
        "expected ANSI clear sequence in {interp_out:?}"
    );
    assert!(
        interp_out.ends_with("CONSOLE_OK\n"),
        "expected CONSOLE_OK in {interp_out:?}"
    );
}
