// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `MatMul`, `MeanPool` and `LayerNorm` (`bnmath.md`, "Layers of a model"):
//! products and means worked out by hand, masks, and sizes that do not match
//! the vectors.

use bn_provider_test::{Provider, assert_outputs, bnstd_root};

const MATH: Provider = Provider::new("bn_math");

const PROGRAM: &str = r#"IMPORT BNMath AS Math

FUNCTION Show(values AS FLOAT[]) AS VOID
    LET line AS STRING = STR(LEN(values)) + ":"
    FOR i AS INTEGER = 0 TO LEN(values) - 1
        line = line + " " + STR(values[i])
    END FOR
    PRINT line
END FUNCTION

FUNCTION Start() AS VOID
    LET a AS FLOAT[6] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
    LET b AS FLOAT[6] = [7.0, 8.0, 9.0, 10.0, 11.0, 12.0]
    LET none AS FLOAT[0] = []
    PRINT "matmul"
    Show(Math.MatMul(a, b, 2, 3, 2))
    Show(Math.MatMul(a, b, 3, 2, 3))
    Show(Math.MatMul(a, a, 1, 6, 1))
    Show(Math.MatMul(none, none, 2, 0, 2))
    Show(Math.MatMul(none, a, 0, 2, 3))

    PRINT "meanpool"
    LET every AS BOOLEAN[3] = [TRUE, TRUE, TRUE]
    LET ends AS BOOLEAN[3] = [TRUE, FALSE, TRUE]
    LET nothing AS BOOLEAN[3] = [FALSE, FALSE, FALSE]
    Show(Math.MeanPool(a, every, 3, 2))
    Show(Math.MeanPool(a, ends, 3, 2))
    Show(Math.MeanPool(a, nothing, 3, 2))
    LET padded AS FLOAT[4] = [1.0, 2.0, NAN, INF]
    LET first AS BOOLEAN[2] = [TRUE, FALSE]
    Show(Math.MeanPool(padded, first, 2, 2))

    PRINT "layernorm"
    // Mean 3 and variance 4; mean 10 and variance 1.
    LET rows AS FLOAT[4] = [1.0, 5.0, 9.0, 11.0]
    LET one AS FLOAT[2] = [1.0, 1.0]
    LET zero AS FLOAT[2] = [0.0, 0.0]
    LET gain AS FLOAT[2] = [2.0, 3.0]
    LET bias AS FLOAT[2] = [0.5, -0.5]
    Show(Math.LayerNorm(rows, one, zero, 2, 2, 0.0))
    Show(Math.LayerNorm(rows, gain, bias, 2, 2, 0.0))
    // The variance 4 with 12 added has the root 4.
    LET row AS FLOAT[2] = [1.0, 5.0]
    Show(Math.LayerNorm(row, one, zero, 1, 2, 12.0))
    LET flat AS FLOAT[2] = [3.0, 3.0]
    Show(Math.LayerNorm(flat, one, zero, 1, 2, 1.0))
    Show(Math.LayerNorm(flat, one, zero, 1, 2, 0.0))
    PRINT rows[0], rows[3]
END FUNCTION
"#;

const EXPECTED: &str = "matmul
4: 58.0 64.0 139.0 154.0
9: 27.0 30.0 33.0 61.0 68.0 75.0 95.0 106.0 117.0
1: 91.0
4: 0.0 0.0 0.0 0.0
0:
meanpool
2: 3.0 4.0
2: 3.0 4.0
2: NAN NAN
2: 1.0 2.0
layernorm
4: -1.0 1.0 -1.0 1.0
4: -1.5 2.5 -1.5 2.5
2: -0.5 0.5
2: 0.0 0.0
2: NAN NAN
1.0 11.0
";

#[test]
fn layers_have_the_stated_values_in_three_modes() {
    MATH.assert_three_way_parity("layers", PROGRAM, EXPECTED);
}

#[test]
fn sizes_that_do_not_match_the_vectors_stop_in_three_modes() {
    for (index, call) in [
        "Math.MatMul(a, a, 2, 2, 2)",
        "Math.MatMul(a, a, 2, 3, 3)",
        "Math.MatMul(a, a, -2, -3, -2)",
        "Math.MatMul(a, a, 65536, 65536, 65536)",
        "Math.MeanPool(a, mask, 3, 3)",
        "Math.MeanPool(a, mask, 2, 3)",
        "Math.LayerNorm(a, a, a, 1, 5, 0.0)",
        "Math.LayerNorm(a, pair, a, 1, 6, 0.0)",
        "Math.LayerNorm(a, a, pair, 1, 6, 0.0)",
    ]
    .into_iter()
    .enumerate()
    {
        let program = format!(
            "IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n    LET a AS FLOAT[6] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]\n    LET pair AS FLOAT[2] = [1.0, 2.0]\n    LET mask AS BOOLEAN[3] = [TRUE, TRUE, TRUE]\n    PRINT LEN({call}), pair[0], mask[0]\nEND FUNCTION\n"
        );
        MATH.assert_three_way_stop(
            &format!("layers-{index}"),
            &program,
            "VECTOR_LENGTH_MISMATCH",
        );
    }
}

/// What `bnmath_embedding.bn` prints. The second sentence differs from the
/// first a little in its tokens and a lot in its padding.
const EMBEDDING: &str = "first:   0.997027144108414 -0.07705111232824487
second:  0.9970271621505205 -0.07705087886636938
norm:    1.0
cosine:  0.9999999999999727
";

#[test]
fn the_embedding_example_prints_the_same_vector_in_three_modes() {
    let example = bnstd_root().join("examples/bnmath_embedding.bn");
    let outputs = MATH.run_three_modes("embedding-example", &example);
    assert_outputs("embedding-example", outputs, EMBEDDING);
}

/// A shape with a zero may have any other size, and its vector is empty: the
/// work must follow the result, not that size.
#[test]
fn an_empty_result_costs_nothing_whatever_the_other_sizes() {
    let program = r"IMPORT BNMath AS Math

FUNCTION Start() AS VOID
    LET none AS FLOAT[0] = []
    PRINT LEN(Math.MatMul(none, none, 0, 0, 2147483647))
    PRINT LEN(Math.MatMul(none, none, 0, 2147483647, 0))
    PRINT LEN(Math.MatMul(none, none, 2147483647, 0, 0))
    PRINT LEN(Math.LayerNorm(none, none, none, 2147483647, 0, 0.0))
END FUNCTION
";
    MATH.assert_three_way_parity("layers-empty", program, "0\n0\n0\n0\n");
}
