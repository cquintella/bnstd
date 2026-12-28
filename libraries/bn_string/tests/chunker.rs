// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Chunker` cuts a text into pieces that overlap, on `bni`, static `bnc` and
//! `bnc --dynamic-libraries`. No literal holds a line end, so the paragraph is
//! tested in `bn_core_string`, whose code every mode runs.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use harness::{ScratchDir, assert_three_way_parity, ensure_bn_string_built, three_modes};

const SHOW: &str = "\
IMPORT BNString AS S

FUNCTION Show(text AS STRING, size AS INTEGER, overlap AS INTEGER) AS VOID
    LET pieces AS S.Chunker OR NULL = S.Chunker.New(text, size, overlap)
    IF pieces IS NULL THEN
        PRINT \"NULL\"
        RETURN
    END IF
    REPEAT
        LET piece AS STRING OR EOF = pieces.Next()
        IF piece IS STRING THEN
            PRINT pieces.Position(), \"[\" + piece + \"]\"
        ELSE
            EXIT REPEAT
        END IF
    UNTIL FALSE
    END REPEAT
    PRINT \"EOF\"
END FUNCTION

";

#[test]
fn chunker_cuts_at_a_sentence_a_space_or_the_size() {
    assert_three_way_parity(
        "chunker-cuts",
        &format!(
            "{SHOW}\
FUNCTION Start() AS VOID
    Show(\"One. Two. Three.\", 10, 0)
    Show(\"one two three\", 9, 0)
    Show(\"abcdefgh\", 3, 0)
    Show(\"ação🙂é\", 3, 1)
    Show(\"a bcdefg\", 4, 2)
    Show(\"\", 4, 2)
    Show(\"ação\", 2147483647, 2147483646)
END FUNCTION
"
        ),
        "0 [One. Two. ]\n10 [Three.]\nEOF\n\
         0 [one two ]\n8 [three]\nEOF\n\
         0 [abc]\n3 [def]\n6 [gh]\nEOF\n\
         0 [açã]\n2 [ão🙂]\n4 [🙂é]\nEOF\n\
         0 [a bc]\n2 [bcde]\n4 [defg]\nEOF\n\
         EOF\n\
         0 [ação]\nEOF\n",
    );
}

#[test]
fn chunker_sizes_outside_the_contract_are_null() {
    assert_three_way_parity(
        "chunker-null",
        &format!(
            "{SHOW}\
FUNCTION Start() AS VOID
    Show(\"abc\", 0, 0)
    Show(\"abc\", -1, 0)
    Show(\"abc\", 3, -1)
    Show(\"abc\", 3, 3)
    Show(\"abc\", 3, 4)
    Show(\"\", 0, 0)
END FUNCTION
"
        ),
        &"NULL\n".repeat(6),
    );
}

#[test]
fn chunker_position_is_zero_at_first_and_stays_at_the_end() {
    assert_three_way_parity(
        "chunker-position",
        "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET pieces AS S.Chunker OR NULL = S.Chunker.New(\"one two\", 4, 0)
    IF pieces IS S.Chunker THEN
        PRINT pieces.Position()
        PRINT pieces.Next(), pieces.Position()
        PRINT pieces.Next(), pieces.Position()
        PRINT pieces.Next() IS EOF, pieces.Position()
        PRINT pieces.Next() IS EOF, pieces.Position()
    END IF
END FUNCTION
",
        "0\none  0\ntwo 4\nTRUE 4\nTRUE 4\n",
    );
}

/// 16 MiB, the largest text of a program: the pieces cover it.
#[test]
fn chunker_covers_the_largest_text() {
    let directory = ScratchDir::new("chunker-largest");
    let program = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET text AS STRING = \"abcdefg \"
    FOR i AS INTEGER = 1 TO 21
        text = text + text
    END FOR
    LET count AS INTEGER = 0
    LET last AS STRING = \"\"
    LET pieces AS S.Chunker OR NULL = S.Chunker.New(text, 1000, 200)
    IF pieces IS S.Chunker THEN
        REPEAT
            LET piece AS STRING OR EOF = pieces.Next()
            IF piece IS STRING THEN
                count = count + 1
                last = piece
            ELSE
                EXIT REPEAT
            END IF
        UNTIL FALSE
        END REPEAT
        PRINT count, pieces.Position() + LEN(last) = LEN(text)
    END IF
END FUNCTION
";
    // Each piece has 1000 characters and gives 800 new ones.
    let expected = format!("{} TRUE\n", (16 * 1024 * 1024_usize - 200).div_ceil(800));
    for (mode, output) in three_modes(&directory, program, &ensure_bn_string_built()) {
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            expected,
            "{mode}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
