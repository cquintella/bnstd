// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Data.Embed` when the model holds the table and changes it, and when the name
//! of the model is long (`bndata.md`, "Vectors of texts"), on `bni`, static
//! `bnc` and `bnc --dynamic-libraries`.

use std::fmt::Write as _;

use bn_provider_test::Provider;

const DATA: Provider = Provider::new("bn_data");

/// A model that does `mode` to the table in its call number `at`.
const MODEL: &str = r#"IMPORT BNData AS Data

CLASS Meddler IMPLEMENTS Data.Embedder
    PRIVATE table AS Data.DataFrame
    PRIVATE mode AS STRING
    PRIVATE at AS INTEGER
    PRIVATE calls AS INTEGER = 0

    PUBLIC FUNCTION CONSTRUCTOR(table AS Data.DataFrame, mode AS STRING, at AS INTEGER)
        SELF.table = table
        SELF.mode = mode
        SELF.at = at
    END FUNCTION

    PUBLIC FUNCTION Model() AS STRING
        RETURN "meddler"
    END FUNCTION

    PUBLIC FUNCTION Size() AS INTEGER
        RETURN 1
    END FUNCTION

    PRIVATE FUNCTION Change() AS VOID OR Error
        LET table AS Data.DataFrame = SELF.table
        IF SELF.mode = "read" THEN
            RETURN table.SetNA(0, "text")
        END IF
        IF SELF.mode = "last" THEN
            RETURN table.SetNA(39, "text")
        END IF
        IF SELF.mode = "rest" THEN
            FOR row AS INTEGER = 32 TO 39
                LET gone AS VOID OR Error = table.SetNA(row, "text")
                IF gone IS Error THEN
                    RETURN gone
                END IF
            END FOR
        END IF
        IF SELF.mode = "swap" THEN
            LET away AS VOID OR Error = table.SetLabel("text", "before")
            IF away IS Error THEN
                RETURN away
            END IF
            RETURN table.SetLabel("other", "text")
        END IF
        IF SELF.mode = "rename" THEN
            RETURN table.SetLabel("text", "before")
        END IF
        IF SELF.mode = "convert" THEN
            RETURN table.ConvertToInteger("text")
        END IF
        IF SELF.mode = "add" THEN
            LET extra AS INTEGER[40]
            RETURN table.AddIntegerColumn("extra", extra)
        END IF
    END FUNCTION

    PUBLIC FUNCTION Embed(texts AS STRING[], vectors AS POINTER TO FLOAT[]) AS VOID OR Error
        SELF.calls = SELF.calls + 1
        FOR i AS INTEGER = 0 TO LEN(texts) - 1
            vectors[i] = 1.0
        END FOR
        IF SELF.calls = SELF.at THEN
            RETURN SELF.Change()
        END IF
    END FUNCTION
END CLASS

FUNCTION Try(mode AS STRING, at AS INTEGER) AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET texts AS STRING[40]
    LET other AS STRING[40]
    FOR i AS INTEGER = 0 TO 39
        texts[i] = i AS STRING
        other[i] = "other"
    END FOR
    IF table.AddStringColumn("text", texts) IS Error OR table.AddStringColumn("other", other) IS Error THEN
        STOP 1
    END IF
    LET result AS VOID OR Error = Data.Embed(table, "text", "v", NEW Meddler(table, mode, at))
    IF result IS Error THEN
        PRINT mode, at, result.Code, result.Operation, result.Message, table.ColumnCount()
    ELSE
        PRINT mode, at, "embedded", table.ColumnCount()
    END IF
END FUNCTION

"#;

/// Two calls of the model: 32 texts, then 8.
#[test]
fn a_model_that_changes_the_texts_is_one_error_whenever_it_does_it() {
    let modes = ["read", "last", "rest", "swap", "rename", "convert"];
    let (mut calls, mut expected) = (String::new(), String::new());
    for mode in modes {
        for at in [1, 2] {
            writeln!(calls, "    Try(\"{mode}\", {at})").expect("a string");
            writeln!(
                expected,
                "{mode} {at} 1 BNData.Embed the table changed while its texts were embedded 2"
            )
            .expect("a string");
        }
    }
    DATA.assert_three_way_parity(
        "embed-changes",
        &format!(
            "{MODEL}FUNCTION Start() AS VOID\n{calls}    Try(\"none\", 1)\n    Try(\"add\", 1)\nEND FUNCTION\n"
        ),
        &format!("{expected}none 1 embedded 4\nadd 1 embedded 5\n"),
    );
}

/// The largest `STRING` in 17 rows passes the bytes a table of `Chunks` may
/// hold.
#[test]
fn a_long_name_of_the_model_has_a_bound() {
    let program = r#"IMPORT BNData AS Data

CLASS Named IMPLEMENTS Data.Embedder
    PRIVATE name AS STRING

    PUBLIC FUNCTION CONSTRUCTOR()
        LET name AS STRING = "m"
        FOR i AS INTEGER = 1 TO 24
            name = name + name
        END FOR
        SELF.name = name
    END FUNCTION

    PUBLIC FUNCTION Model() AS STRING
        RETURN SELF.name
    END FUNCTION

    PUBLIC FUNCTION Size() AS INTEGER
        RETURN 1
    END FUNCTION

    PUBLIC FUNCTION Embed(texts AS STRING[], vectors AS POINTER TO FLOAT[]) AS VOID OR Error
        FOR i AS INTEGER = 0 TO LEN(texts) - 1
            vectors[i] = 1.0
        END FOR
    END FUNCTION
END CLASS

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET texts AS STRING[17]
    IF table.AddStringColumn("text", texts) IS Error THEN
        STOP 1
    END IF
    LET all AS VOID OR Error = Data.Embed(table, "text", "v", NEW Named())
    IF all IS Error THEN
        PRINT all.Code, all.Operation, all.Message, table.ColumnCount()
    END IF
END FUNCTION
"#;
    DATA.assert_three_way_parity(
        "embed-name",
        program,
        "7 BNData.Embed the name of the model takes more than 268435456 bytes in the rows of the table 1\n",
    );
}

/// A model that lends the name of the texts to the column `lent` in its call
/// number `taken` and gives it back in its call number `given`.
const LENDER: &str = r#"IMPORT BNData AS Data

CLASS Lender IMPLEMENTS Data.Embedder
    PRIVATE table AS Data.DataFrame
    PRIVATE lent AS STRING
    PRIVATE taken AS INTEGER
    PRIVATE given AS INTEGER
    PRIVATE calls AS INTEGER = 0

    PUBLIC FUNCTION CONSTRUCTOR(table AS Data.DataFrame, lent AS STRING, taken AS INTEGER, given AS INTEGER)
        SELF.table = table
        SELF.lent = lent
        SELF.taken = taken
        SELF.given = given
    END FUNCTION

    PUBLIC FUNCTION Model() AS STRING
        RETURN "lender"
    END FUNCTION

    PUBLIC FUNCTION Size() AS INTEGER
        RETURN 1
    END FUNCTION

    PRIVATE FUNCTION Exchange(first AS STRING, second AS STRING) AS VOID OR Error
        LET table AS Data.DataFrame = SELF.table
        LET away AS VOID OR Error = table.SetLabel("text", first)
        IF away IS Error THEN
            RETURN away
        END IF
        RETURN table.SetLabel(second, "text")
    END FUNCTION

    PUBLIC FUNCTION Embed(texts AS STRING[], vectors AS POINTER TO FLOAT[]) AS VOID OR Error
        SELF.calls = SELF.calls + 1
        PRINT "call", SELF.calls, LEN(texts), texts[0]
        FOR i AS INTEGER = 0 TO LEN(texts) - 1
            vectors[i] = 1.0
        END FOR
        IF SELF.calls = SELF.taken THEN
            LET lent AS VOID OR Error = SELF.Exchange("kept", SELF.lent)
            IF lent IS Error THEN
                RETURN lent
            END IF
        END IF
        IF SELF.calls = SELF.given THEN
            RETURN SELF.Exchange(SELF.lent, "kept")
        END IF
    END FUNCTION
END CLASS

FUNCTION Try(lent AS STRING, taken AS INTEGER, given AS INTEGER) AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET texts AS STRING[70]
    LET other AS STRING[70]
    FOR i AS INTEGER = 0 TO 69
        texts[i] = i AS STRING
        other[i] = "other"
    END FOR
    IF table.AddStringColumn("text", texts) IS Error OR table.AddStringColumn("other", other) IS Error OR table.AddStringColumn("holes", texts) IS Error THEN
        STOP 1
    END IF
    FOR row AS INTEGER = 40 TO 43
        IF table.SetNA(row, "holes") IS Error THEN
            STOP 1
        END IF
    END FOR
    LET result AS VOID OR Error = Data.Embed(table, "text", "v", NEW Lender(table, lent, taken, given))
    IF result IS Error THEN
        PRINT lent, taken, given, result.Code, result.Operation, result.Message, table.ColumnCount()
    ELSE
        PRINT lent, taken, given, "embedded", table.ColumnCount()
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    Try("other", 1, 2)
    Try("other", 2, 3)
    Try("holes", 1, 2)
    Try("other", 1, 1)
    Try("other", 3, 3)
END FUNCTION
"#;

/// Three calls of the model: 32 texts, 32 and 6. The model is given no text that
/// is not of the table `Embed` began with, also when the texts would be back at
/// the end; a model that puts them back in the same call changed nothing.
#[test]
fn embed_mutation_snapshot_refuses_texts_lent_between_two_calls() {
    let changed = "1 BNData.Embed the table changed while its texts were embedded 3";
    DATA.assert_three_way_parity(
        "embed-lent",
        LENDER,
        &format!(
            "call 1 32 0\nother 1 2 {changed}\n\
             call 1 32 0\ncall 2 32 32\nother 2 3 {changed}\n\
             call 1 32 0\nholes 1 2 {changed}\n\
             call 1 32 0\ncall 2 32 32\ncall 3 6 64\nother 1 1 embedded 5\n\
             call 1 32 0\ncall 2 32 32\ncall 3 6 64\nother 3 3 embedded 5\n"
        ),
    );
}
