// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Norm`, `Normalize`, `CosineSimilarity` and `EuclideanDistance`
//! (`bnmath.md`, "Vectors of an embedding"). The expected values are worked
//! out by hand from the 3-4-5 and 1-1 triangles.

use bn_provider_test::Provider;

const MATH: Provider = Provider::new("bn_math");

const PROGRAM: &str = r#"IMPORT BNMath AS Math

FUNCTION Near(value AS FLOAT, expected AS FLOAT) AS BOOLEAN
    RETURN Math.ABS(value - expected) <= 0.000000000000001
END FUNCTION

FUNCTION Start() AS VOID
    LET sides AS FLOAT[2] = [3.0, -4.0]
    LET whole AS INTEGER[2] = [3, 4]
    LET narrow AS FLOAT32[2] = [3.0, 4.0]
    LET big AS FLOAT = Math.POW(10.0, 200.0)
    LET small AS FLOAT = Math.POW(2.0, -1070.0)
    LET large AS FLOAT[2] = [3.0 * big, 4.0 * big]
    LET tiny AS FLOAT[2] = [3.0 * small, 4.0 * small]
    LET zeros AS FLOAT[2] = [0.0, 0.0]
    LET empty AS FLOAT[0] = []
    LET lost AS FLOAT[2] = [INF, NAN]
    LET endless AS FLOAT[2] = [-INF, 1.0]

    PRINT "norm"
    PRINT Math.Norm(sides), Math.Norm(whole), Math.Norm(narrow)
    PRINT Near(Math.Norm(large) / big, 5.0), Math.Norm(tiny) = 5.0 * small
    PRINT Math.Norm(zeros), Math.Norm(empty), Math.Norm(lost), Math.Norm(endless)

    PRINT "normalize"
    LET unit AS POINTER TO FLOAT[] = Math.Normalize(sides)
    PRINT LEN(unit), Near(unit[0], 0.6), Near(unit[1], -0.8), Near(Math.Norm(unit), 1.0)
    LET high AS POINTER TO FLOAT[] = Math.Normalize(large)
    PRINT Near(high[0], 0.6), Near(high[1], 0.8)
    LET low AS POINTER TO FLOAT[] = Math.Normalize(tiny)
    PRINT Near(low[0], 0.6), Near(low[1], 0.8)
    LET still AS POINTER TO FLOAT[] = Math.Normalize(zeros)
    PRINT still[0], still[1]
    PRINT LEN(Math.Normalize(empty))
    LET unknown AS POINTER TO FLOAT[] = Math.Normalize(endless)
    PRINT unknown[0], unknown[1]
    PRINT sides[0], sides[1]

    PRINT "cosine"
    LET turned AS FLOAT[2] = [4.0, 3.0]
    LET opposite AS FLOAT[2] = [-3.0, 4.0]
    PRINT Math.CosineSimilarity(sides, sides), Math.CosineSimilarity(sides, opposite)
    PRINT Math.CosineSimilarity(sides, turned), Near(Math.CosineSimilarity(whole, turned), 0.96)
    PRINT Near(Math.CosineSimilarity(large, tiny), 1.0)
    PRINT Math.CosineSimilarity(sides, zeros), Math.CosineSimilarity(empty, empty), Math.CosineSimilarity(endless, sides)

    PRINT "distance"
    LET origin AS FLOAT[2] = [1.0, 1.0]
    LET away AS INTEGER[2] = [4, 5]
    PRINT Math.EuclideanDistance(origin, away), Math.EuclideanDistance(away, origin)
    PRINT Math.EuclideanDistance(large, large), Math.EuclideanDistance(empty, empty)
    PRINT Near(Math.EuclideanDistance(large, zeros) / big, 5.0)
    PRINT Math.EuclideanDistance(endless, sides), Math.EuclideanDistance(endless, endless)
END FUNCTION
"#;

const EXPECTED: &str = "norm
5.0 5.0 5.0
TRUE TRUE
0.0 0.0 NAN INF
normalize
2 TRUE TRUE TRUE
TRUE TRUE
TRUE TRUE
0.0 0.0
0
NAN NAN
3.0 -4.0
cosine
1.0 -1.0
0.0 TRUE
TRUE
NAN NAN NAN
distance
5.0 5.0
0.0 0.0
TRUE
INF NAN
";

#[test]
fn embedding_vectors_have_the_stated_values_in_three_modes() {
    MATH.assert_three_way_parity("embedding-vectors", PROGRAM, EXPECTED);
}

#[test]
fn vectors_of_different_lengths_stop_in_three_modes() {
    for member in ["CosineSimilarity", "EuclideanDistance"] {
        let program = format!(
            "IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n    LET x AS FLOAT[2] = [1.0, 2.0]\n    LET y AS FLOAT[3] = [1.0, 2.0, 3.0]\n    PRINT Math.{member}(x, y)\nEND FUNCTION\n"
        );
        MATH.assert_three_way_stop(
            &format!("embedding-{member}"),
            &program,
            "VECTOR_LENGTH_MISMATCH",
        );
    }
}
