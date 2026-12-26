// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A length mismatch in `BNMath` explains itself: its cause and help speak
//! of the two vectors of the call, not of the assignment of a vector, and
//! are the same text in the three execution modes.

use std::fs;

use bn_provider_test::{Provider, ScratchDir};

const MATH: Provider = Provider::new("bn_math");

/// The lines of a diagnostic that explain it.
fn explanation(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("= cause:") || line.starts_with("= help:"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_length_mismatch_explains_the_two_vectors_in_the_three_modes() {
    for member in ["Dot", "Covariance", "Correlation"] {
        let label = format!("math-stop-text-{}", member.to_lowercase());
        let dir = ScratchDir::new(&label);
        let main = dir.join("main.bn");
        let program = format!(
            "IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n    LET a AS FLOAT[2] = [1.0, 2.0]\n    LET b AS FLOAT[3] = [1.0, 2.0, 3.0]\n    PRINT Math.{member}(a, b)\nEND FUNCTION\n"
        );
        assert!(fs::write(&main, program).is_ok(), "write main.bn");
        let (bni, fixed, dynamic) = MATH.run_three_modes_in(&dir, &label, &main);
        let expected = [
            format!(
                "= cause: BNMath.{member} needs vectors of the same length, or of the sizes given with them"
            ),
            "= help: pass vectors of the same length, or of the sizes given with them".to_owned(),
        ];
        for (mode, output) in [
            ("bni", &bni),
            ("bnc static", &fixed),
            ("bnc dynamic", &dynamic),
        ] {
            assert!(!output.status.success(), "{member} stops on {mode}");
            let text = String::from_utf8_lossy(&output.stderr);
            assert!(text.contains("VECTOR_LENGTH_MISMATCH"), "{mode}: {text}");
            assert_eq!(explanation(&output.stderr), expected, "{member} on {mode}");
        }
    }
}
