// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Data.Embed` with a model the program supplies (`bndata.md`, "Vectors of
//! texts"), on `bni`, static `bnc` and `bnc --dynamic-libraries`.

use bn_provider_test::Provider;

const DATA: Provider = Provider::new("bn_data");

/// A model whose vector is the length of the text and a mark; `mode` makes it
/// fail in one way.
const MODEL: &str = r#"IMPORT BNData AS Data

CLASS Tiny IMPLEMENTS Data.Embedder
    PRIVATE mode AS STRING
    PRIVATE calls AS INTEGER

    PUBLIC FUNCTION CONSTRUCTOR(mode AS STRING)
        SELF.mode = mode
        SELF.calls = 0
    END FUNCTION

    PUBLIC FUNCTION Model() AS STRING
        RETURN "tiny-" + SELF.mode
    END FUNCTION

    PUBLIC FUNCTION Size() AS INTEGER
        IF SELF.mode = "size" THEN
            RETURN 0
        END IF
        IF SELF.mode = "huge" THEN
            RETURN 100000000
        END IF
        RETURN 2
    END FUNCTION

    PUBLIC FUNCTION Embed(texts AS STRING[], vectors AS POINTER TO FLOAT[]) AS VOID OR Error
        SELF.calls = SELF.calls + 1
        PRINT "call", SELF.calls, LEN(texts), LEN(vectors), texts[0]
        IF SELF.mode = "error" AND SELF.calls = 2 THEN
            RETURN NEW Error("Tiny", 77, "Tiny.Embed", "the model is away", "no answer")
        END IF
        FOR i AS INTEGER = 0 TO LEN(texts) - 1
            vectors[i * 2] = LEN(texts[i]) AS FLOAT
            vectors[i * 2 + 1] = 0.5
            IF texts[i] = "bad" THEN
                IF SELF.mode = "nan" THEN
                    vectors[i * 2 + 1] = NAN
                END IF
                IF SELF.mode = "inf" THEN
                    vectors[i * 2] = INF
                END IF
                IF SELF.mode = "zero" THEN
                    vectors[i * 2] = 0.0
                    vectors[i * 2 + 1] = 0.0
                END IF
            END IF
        END FOR
    END FUNCTION
END CLASS

FUNCTION Try(label AS STRING, table AS Data.DataFrame, text AS STRING, vector AS STRING) AS VOID
    LET result AS VOID OR Error = Data.Embed(table, text, vector, NEW Tiny(label))
    IF result IS Error THEN
        PRINT label, result.Code, result.Operation, result.Message
    ELSE
        PRINT label, "embedded"
    END IF
    PRINT table.ColumnCount()
END FUNCTION

"#;

#[test]
fn texts_get_the_vectors_of_the_model_in_batches() {
    let main = r#"FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET names AS STRING[72]
    LET name AS STRING = ""
    FOR i AS INTEGER = 0 TO 71
        name = name + "x"
        names[i] = name
    END FOR
    PRINT table.AddStringColumn("text", names) IS Error
    PRINT table.SetNA(1, "text") IS Error, table.SetNA(40, "text") IS Error
    Try("good", table, "text", "v")
    PRINT table.VectorSize("v"), table.CountNA("v"), table.CountNA("v_model"), table.ColumnName(2)
    LET one AS POINTER TO FLOAT[] = NEW FLOAT[2]
    LET wrong AS INTEGER = 0
    FOR row AS INTEGER = 0 TO 71
        LET copied AS VOID OR Error = table.CopyVector(row, "v", one)
        LET model AS STRING OR NA OR Error = table.GetString(row, "v_model")
        IF copied IS Error THEN
            PRINT row, copied.Message, model IS NA
        ELSE
            IF one[0] <> (row + 1) AS FLOAT OR one[1] <> 0.5 THEN
                wrong = wrong + 1
            END IF
            IF model IS STRING THEN
                IF model <> "tiny-good" THEN
                    wrong = wrong + 1
                END IF
            END IF
        END IF
    END FOR
    PRINT "wrong", wrong
END FUNCTION
"#;
    let second = "x".repeat(34);
    let last = "x".repeat(67);
    DATA.assert_three_way_parity(
        "embed-batches",
        &format!("{MODEL}{main}"),
        &format!(
            "FALSE\nFALSE FALSE\n\
             call 1 32 64 x\ncall 2 32 64 {second}\ncall 3 6 12 {last}\n\
             good embedded\n3\n2 2 2 v_model\n\
             1 row 1 of column \"v\" is NA TRUE\n40 row 40 of column \"v\" is NA TRUE\n\
             wrong 0\n"
        ),
    );
}

#[test]
fn a_failure_leaves_the_table_as_it_was() {
    let main = r#"FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET texts AS STRING[4] = ["one", "none", "two", "bad"]
    LET ids AS INTEGER[4] = [1, 2, 3, 4]
    PRINT table.AddStringColumn("text", texts) IS Error, table.AddIntegerColumn("id", ids) IS Error
    PRINT table.SetNA(1, "text") IS Error
    Try("size", table, "text", "v")
    Try("huge", table, "text", "v")
    Try("column", table, "none", "v")
    Try("type", table, "id", "v")
    Try("name", table, "text", "id")
    Try("nan", table, "text", "v")
    Try("inf", table, "text", "v")
    Try("zero", table, "text", "v")
    LET long AS STRING[40]
    FOR i AS INTEGER = 0 TO 39
        long[i] = "t"
    END FOR
    LET other AS Data.DataFrame = NEW Data.DataFrame()
    PRINT other.AddStringColumn("text", long) IS Error, other.AddStringColumn("w_model", long) IS Error
    Try("error", other, "text", "v")
    Try("model", other, "text", "w")
END FUNCTION
"#;
    let value = |label: &str, element: u8| {
        format!(
            "call 1 3 6 one\n{label} 1 BNData.Embed the value at position {element} of row 3 of \
             column \"v\" has no finite FLOAT32\n2\n"
        )
    };
    let (nan, inf) = (value("nan", 1), value("inf", 0));
    DATA.assert_three_way_parity(
        "embed-failures",
        &format!("{MODEL}{main}"),
        &format!(
            "FALSE FALSE\nFALSE\n\
             size 1 BNData.Embed cannot use 0 as the size of a vector\n2\n\
             huge 7 BNData.Embed the vectors of column \"v\" cannot be allocated\n2\n\
             column 2 BNData.Embed column \"none\" not found\n2\n\
             type 3 BNData.Embed column \"id\" is not of type STRING\n2\n\
             name 1 BNData.Embed duplicate column name \"id\"\n2\n\
             {nan}{inf}\
             call 1 3 6 one\nzero 1 BNData.Embed the vector of row 3 of column \"v\" is zero\n2\n\
             FALSE FALSE\n\
             call 1 32 64 t\ncall 2 8 16 t\nerror 77 Tiny.Embed the model is away\n2\n\
             model 1 BNData.Embed duplicate column name \"w_model\"\n2\n"
        ),
    );
}

#[test]
fn a_table_without_a_text_gets_the_columns_and_the_model_is_not_called() {
    let main = r#"FUNCTION Start() AS VOID
    LET pieces AS Data.DataFrame OR Error = Data.Chunks("empty.txt", "", 10, 0)
    IF pieces IS Data.DataFrame THEN
        Try("none", pieces, "text", "v")
        PRINT pieces.RowCount(), pieces.VectorSize("v")
    END IF
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET texts AS STRING[1] = ["one"]
    PRINT table.AddStringColumn("text", texts) IS Error, table.SetNA(0, "text") IS Error
    Try("na", table, "text", "v")
    PRINT table.CountNA("v"), table.VectorSize("v"), table.CountNA("v_model")
END FUNCTION
"#;
    DATA.assert_three_way_parity(
        "embed-none",
        &format!("{MODEL}{main}"),
        "none embedded\n5\n0 2\nFALSE FALSE\nna embedded\n3\n1 2 1\n",
    );
}

/// The model holds the table and adds a row's worth of `NA` while it works.
#[test]
fn a_model_that_changes_the_table_is_an_error() {
    DATA.assert_three_way_parity(
        "embed-changed",
        r#"IMPORT BNData AS Data

CLASS Meddler IMPLEMENTS Data.Embedder
    PRIVATE table AS Data.DataFrame

    PUBLIC FUNCTION CONSTRUCTOR(table AS Data.DataFrame)
        SELF.table = table
    END FUNCTION

    PUBLIC FUNCTION Model() AS STRING
        RETURN "meddler"
    END FUNCTION

    PUBLIC FUNCTION Size() AS INTEGER
        RETURN 1
    END FUNCTION

    PUBLIC FUNCTION Embed(texts AS STRING[], vectors AS POINTER TO FLOAT[]) AS VOID OR Error
        FOR i AS INTEGER = 0 TO LEN(texts) - 1
            vectors[i] = 1.0
        END FOR
        RETURN SELF.table.SetNA(0, "text")
    END FUNCTION
END CLASS

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET texts AS STRING[2] = ["one", "two"]
    PRINT table.AddStringColumn("text", texts) IS Error
    LET result AS VOID OR Error = Data.Embed(table, "text", "v", NEW Meddler(table))
    IF result IS Error THEN
        PRINT result.Code, result.Message, table.ColumnCount()
    END IF
END FUNCTION
"#,
        "FALSE\n1 the table changed while its texts were embedded 1\n",
    );
}

/// The model gives every text one vector and does not look at them.
#[test]
fn a_model_that_does_not_read_the_texts_works() {
    DATA.assert_three_way_parity(
        "embed-constant",
        r#"IMPORT BNData AS Data

CLASS Constant IMPLEMENTS Data.Embedder
    PUBLIC FUNCTION CONSTRUCTOR()
    END FUNCTION

    PUBLIC FUNCTION Model() AS STRING
        RETURN "constant"
    END FUNCTION

    PUBLIC FUNCTION Size() AS INTEGER
        RETURN 2
    END FUNCTION

    PUBLIC FUNCTION Embed(texts AS STRING[], vectors AS POINTER TO FLOAT[]) AS VOID OR Error
        FOR i AS INTEGER = 0 TO LEN(vectors) - 1
            vectors[i] = 0.25
        END FOR
    END FUNCTION
END CLASS

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET texts AS STRING[3] = ["one", "two", "three"]
    PRINT table.AddStringColumn("text", texts) IS Error
    PRINT Data.Embed(table, "text", "v", NEW Constant()) IS Error
    LET one AS POINTER TO FLOAT[] = NEW FLOAT[2]
    PRINT table.CopyVector(2, "v", one) IS Error, one[0], one[1]
END FUNCTION
"#,
        "FALSE\nFALSE\nFALSE 0.25 0.25\n",
    );
}

/// A column keeps its declared type when no cell has a value.
#[test]
fn embed_declared_type_is_read_when_no_cell_has_a_value() {
    let main = r#"FUNCTION Missing(table AS Data.DataFrame, name AS STRING) AS VOID
    PRINT table.SetNA(0, name) IS Error, table.SetNA(1, name) IS Error
    Try(name, table, name, "v")
END FUNCTION

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET integers AS INTEGER[2] = [1, 2]
    LET longs AS INT64[2] = [1, 2]
    LET floats AS FLOAT[2] = [1.0, 2.0]
    LET flags AS BOOLEAN[2] = [TRUE, FALSE]
    LET texts AS STRING[2] = ["one", "two"]
    PRINT table.AddIntegerColumn("integer", integers) IS Error, table.AddInt64Column("int64", longs) IS Error
    PRINT table.AddFloatColumn("float", floats) IS Error, table.AddBooleanColumn("boolean", flags) IS Error
    PRINT table.AddStringColumn("string", texts) IS Error
    LET empty AS Data.DataFrame OR Error = table.Slice(0, 0, 0, 5)
    Missing(table, "integer")
    Missing(table, "int64")
    Missing(table, "float")
    Missing(table, "boolean")
    Missing(table, "string")
    IF empty IS Data.DataFrame THEN
        PRINT "rows", empty.RowCount()
        Try("integer", empty, "integer", "v")
        Try("int64", empty, "int64", "v")
        Try("float", empty, "float", "v")
        Try("boolean", empty, "boolean", "v")
        Try("string", empty, "string", "v")
    END IF
END FUNCTION
"#;
    let refused =
        |name: &str| format!("{name} 3 BNData.Embed column \"{name}\" is not of type STRING\n5\n");
    let others = ["integer", "int64", "float", "boolean"];
    let missing: String = others
        .map(|name| format!("FALSE FALSE\n{}", refused(name)))
        .concat();
    let empty: String = others.map(refused).concat();
    DATA.assert_three_way_parity(
        "embed-declared-type",
        &format!("{MODEL}{main}"),
        &format!(
            "FALSE FALSE\nFALSE FALSE\nFALSE\n\
             {missing}FALSE FALSE\nstring embedded\n7\n\
             rows 0\n{empty}string embedded\n7\n"
        ),
    );
}
