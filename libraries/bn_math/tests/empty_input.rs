// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A library member that declares `INDEX_OUT_OF_BOUNDS` for an empty vector
//! explains the empty input, not an index, identically in the three modes,
//! while an ordinary index out of bounds keeps its own cause and help.

use std::fs;

use bn_provider_test::{Provider, ScratchDir};

const MATH: Provider = Provider::new("bn_math");

fn explanation(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("= cause:") || line.starts_with("= help:"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn empty_vector_min_and_max_explain_the_empty_input_in_the_three_modes() {
    for member in ["MIN", "MAX"] {
        for element_type in [
            "BYTE", "INT8", "INT16", "INTEGER", "INT64", "UINT16", "UINT32", "UINT64", "FLOAT32",
            "FLOAT",
        ] {
            let label = format!(
                "math-empty-{}-{}",
                member.to_lowercase(),
                element_type.to_lowercase()
            );
            let dir = ScratchDir::new(&label);
            let main = dir.join("main.bn");
            let program = format!(
                "IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n    LET empty AS POINTER TO {element_type}[] = NEW {element_type}[0]\n    PRINT Math.{member}(empty)\nEND FUNCTION\n"
            );
            assert!(fs::write(&main, program).is_ok(), "write main.bn");
            let (bni, fixed, dynamic) = MATH.run_three_modes_in(&dir, &label, &main);
            let expected = [
                format!("= cause: BNMath.{member} needs a non-empty vector"),
                "= help: pass a vector with at least one element".to_owned(),
            ];
            for (mode, output) in [
                ("bni", &bni),
                ("bnc static", &fixed),
                ("bnc dynamic", &dynamic),
            ] {
                assert!(
                    !output.status.success(),
                    "{member}({element_type}) stops on {mode}"
                );
                let text = String::from_utf8_lossy(&output.stderr);
                assert!(
                    text.contains("error[INDEX_OUT_OF_BOUNDS]:"),
                    "{mode}: {text}"
                );
                assert_eq!(
                    explanation(&output.stderr),
                    expected,
                    "{member}({element_type}) on {mode}\n{text}"
                );
            }
        }
    }
}

#[test]
fn ordinary_index_out_of_bounds_keeps_its_index_explanation() {
    let label = "math-empty-ordinary-index";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    let program = "FUNCTION Start() AS VOID\n    LET values AS INTEGER[2] = [1, 2]\n    LET i AS INTEGER = 5\n    PRINT values[i]\nEND FUNCTION\n";
    assert!(fs::write(&main, program).is_ok(), "write main.bn");
    let (bni, fixed, dynamic) = MATH.run_three_modes_in(&dir, label, &main);
    let expected = [
        "= cause: the index is negative or greater than the available length".to_owned(),
        "= help: use an index in the range zero through bound minus one".to_owned(),
    ];
    for (mode, output) in [
        ("bni", &bni),
        ("bnc static", &fixed),
        ("bnc dynamic", &dynamic),
    ] {
        assert!(
            !output.status.success(),
            "index out of bounds stops on {mode}"
        );
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(
            text.contains("error[INDEX_OUT_OF_BOUNDS]:"),
            "{mode}: {text}"
        );
        assert_eq!(
            explanation(&output.stderr),
            expected,
            "index out of bounds on {mode}\n{text}"
        );
    }
}
