// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Linear-time performance regression test for native `BNString`:
//! 100k-scalar `IndexOf` / `Trim` and 10k-token `Tokenizer.Next` + `ToNumber`
//! on both `bni` and `bnc`.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use harness::{
    ScratchDir, compile_bnc_static, ensure_bn_string_built, run_bni, run_executable,
    stage_dynamic_root,
};

const MAX_WALL_TIME: Duration = Duration::from_secs(15);

const PERF_PROGRAM: &str = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET pad AS STRING = \"                \"
    LET block AS STRING = \"abcdefghij\"
    LET i AS INTEGER = 0
    WHILE i < 10
        block = block + block
        i = i + 1
    END WHILE
    LET big AS STRING = \"\"
    LET k AS INTEGER = 0
    WHILE k < 10
        big = big + block
        k = k + 1
    END WHILE
    LET s AS S.String = NEW S.String(pad + big + \"NEEDLE\" + pad)
    LET trimmed AS S.String = s.Trim()
    LET idx AS INTEGER OR NA = trimmed.IndexOf(\"NEEDLE\")
    IF idx IS INTEGER THEN
        PRINT \"idx\", idx
    END IF

    LET csv AS STRING = \"42\"
    LET m AS INTEGER = 0
    WHILE m < 10
        csv = csv + \",\" + csv
        m = m + 1
    END WHILE
    LET ten AS STRING = csv
    LET r AS INTEGER = 1
    WHILE r < 10
        ten = ten + \",\" + csv
        r = r + 1
    END WHILE
    LET csvStr AS S.String = NEW S.String(ten)
    LET tok AS S.Tokenizer OR NULL = csvStr.Tokenizer(\",\")
    LET count AS INTEGER = 0
    LET sum AS INT64 = 0
    IF tok IS S.Tokenizer THEN
        REPEAT
            LET part AS STRING OR EOF = tok.Next()
            IF part IS STRING THEN
                count = count + 1
                LET parsed AS INTEGER OR INT64 OR FLOAT OR NA = S.ToNumber(part)
                IF parsed IS INTEGER THEN
                    sum = sum + (parsed AS INT64)
                END IF
            ELSE
                EXIT REPEAT
            END IF
        UNTIL FALSE
        END REPEAT
    END IF
    PRINT \"tokens\", count, \"sum\", sum
END FUNCTION
";

const EXPECTED_OUTPUT: &str = "idx 102400\ntokens 10240 sum 430080\n";

#[test]
fn large_index_of_trim_and_ten_thousand_tokens_stay_linear_on_both_backends() {
    let (static_lib, shared_lib) = ensure_bn_string_built();
    let dir = ScratchDir::new("perf");
    let source = dir.join("perf.bn");
    assert!(fs::write(&source, PERF_PROGRAM).is_ok(), "write perf.bn");
    let (config, _dest) = stage_dynamic_root(&dir, &shared_lib);

    let interp_start = Instant::now();
    let interp_out = run_bni(&source, dir.path(), &config);
    let interp_elapsed = interp_start.elapsed();
    assert!(
        interp_out.status.success(),
        "bni perf failed: {}",
        String::from_utf8_lossy(&interp_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&interp_out.stdout),
        EXPECTED_OUTPUT,
        "bni perf output"
    );
    assert!(
        interp_elapsed < MAX_WALL_TIME,
        "bni took {interp_elapsed:?} (budget {MAX_WALL_TIME:?})"
    );

    let static_exe = dir.join(format!("perf_app{}", std::env::consts::EXE_SUFFIX));
    let static_dir = static_lib.parent().unwrap_or_else(|| Path::new("."));
    let built = compile_bnc_static(&source, &static_exe, static_dir);
    assert!(
        built.status.success(),
        "bnc perf build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let native_start = Instant::now();
    let native_out = run_executable(&static_exe, dir.path(), None);
    let native_elapsed = native_start.elapsed();
    assert!(
        native_out.status.success(),
        "bnc perf failed: {}",
        String::from_utf8_lossy(&native_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&native_out.stdout),
        EXPECTED_OUTPUT,
        "bnc perf output"
    );
    assert!(
        native_elapsed < MAX_WALL_TIME,
        "bnc took {native_elapsed:?} (budget {MAX_WALL_TIME:?})"
    );
}
