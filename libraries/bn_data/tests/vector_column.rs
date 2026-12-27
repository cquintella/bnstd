// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `AddVectorColumn`, `VectorSize` and `CopyVector` (`bndata.md`, "Vector
//! columns") on `bni`, static `bnc` and `bnc --dynamic-libraries`.

use bn_provider_test::Provider;

const DATA: Provider = Provider::new("bn_data");

#[test]
fn vectors_go_in_and_come_back_rounded_to_float32() {
    DATA.assert_three_way_parity(
        "vector-column",
        r#"IMPORT BNData AS Data

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET names AS STRING[3] = ["a", "b", "c"]
    LET values AS FLOAT[12] = [0.1, 0.25, -1.0, 2.0, 3.0, 4.0, 5.0, 16777217.0, 0.0, 2.0 ** -200.0, 7.5, 8.0]
    PRINT table.AddStringColumn("name", names) IS Error, table.AddVectorColumn("v", values, 4) IS Error
    PRINT table.RowCount(), table.ColumnCount(), table.VectorSize("v")
    LET one AS POINTER TO FLOAT[] = NEW FLOAT[4]
    FOR row AS INTEGER = 0 TO 2
        PRINT table.CopyVector(row, "v", one) IS Error, one[0], one[1], one[2], one[3]
    END FOR
    // A region filled at run time, as the first column of a table.
    LET region AS POINTER TO FLOAT[] = NEW FLOAT[6]
    FOR i AS INTEGER = 0 TO 5
        region[i] = i / 2
    END FOR
    LET other AS Data.DataFrame = NEW Data.DataFrame()
    PRINT other.AddVectorColumn("w", region, 2) IS Error, other.RowCount(), other.VectorSize("w")
    region[2] = 99.0
    LET pair AS POINTER TO FLOAT[] = NEW FLOAT[2]
    PRINT other.CopyVector(1, "w", pair) IS Error, pair[0], pair[1]
END FUNCTION
"#,
        "FALSE FALSE\n\
         3 2 4\n\
         FALSE 0.10000000149011612 0.25 -1.0 2.0\n\
         FALSE 3.0 4.0 5.0 16777216.0\n\
         FALSE 0.0 0.0 7.5 8.0\n\
         FALSE 3 2\n\
         FALSE 1.0 1.5\n",
    );
}

#[test]
fn a_refused_column_leaves_the_table_as_it_was() {
    DATA.assert_three_way_parity(
        "vector-column-refused",
        r#"IMPORT BNData AS Data

FUNCTION Show(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Code, result.Operation, result.Message
    ELSE
        PRINT "added"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET ids AS INTEGER[2] = [1, 2]
    PRINT table.AddIntegerColumn("id", ids) IS Error
    LET four AS FLOAT[4] = [1.0, 2.0, 3.0, 4.0]
    Show(table.AddVectorColumn("v", four, 0))
    Show(table.AddVectorColumn("v", four, -2))
    Show(table.AddVectorColumn("v", four, 3))
    Show(table.AddVectorColumn("v", four, 1))
    Show(table.AddVectorColumn("id", four, 2))
    LET bad AS FLOAT[4] = [1.0, 2.0, 3.0, NAN]
    Show(table.AddVectorColumn("v", bad, 2))
    bad[3] = 4.0
    bad[1] = INF
    Show(table.AddVectorColumn("v", bad, 2))
    bad[1] = -INF
    Show(table.AddVectorColumn("v", bad, 2))
    bad[1] = 10.0 ** 39.0
    Show(table.AddVectorColumn("v", bad, 2))
    PRINT table.RowCount(), table.ColumnCount()
    Show(table.AddVectorColumn("v", four, 2))
    PRINT table.RowCount(), table.ColumnCount()
END FUNCTION
"#,
        "FALSE\n\
         1 BNData.DataFrame.AddVectorColumn cannot use 0 as the size of a vector\n\
         1 BNData.DataFrame.AddVectorColumn cannot use -2 as the size of a vector\n\
         1 BNData.DataFrame.AddVectorColumn 4 values do not make whole vectors of 3\n\
         1 BNData.DataFrame.AddVectorColumn column length 4 does not match frame row count 2\n\
         1 BNData.DataFrame.AddVectorColumn duplicate column name \"id\"\n\
         1 BNData.DataFrame.AddVectorColumn the value at position 1 of row 1 of column \"v\" has no finite FLOAT32\n\
         1 BNData.DataFrame.AddVectorColumn the value at position 1 of row 0 of column \"v\" has no finite FLOAT32\n\
         1 BNData.DataFrame.AddVectorColumn the value at position 1 of row 0 of column \"v\" has no finite FLOAT32\n\
         1 BNData.DataFrame.AddVectorColumn the value at position 1 of row 0 of column \"v\" has no finite FLOAT32\n\
         2 1\n\
         added\n\
         2 2\n",
    );
}

#[test]
fn a_refused_copy_leaves_the_destination_as_it_was() {
    DATA.assert_three_way_parity(
        "vector-copy-refused",
        r#"IMPORT BNData AS Data

FUNCTION Show(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Code, result.Operation, result.Message
    ELSE
        PRINT "copied"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET four AS FLOAT[4] = [1.0, 2.0, 3.0, 4.0]
    LET ids AS INTEGER[2] = [1, 2]
    PRINT table.AddVectorColumn("v", four, 2) IS Error, table.AddIntegerColumn("id", ids) IS Error
    LET dest AS POINTER TO FLOAT[] = NEW FLOAT[2]
    dest[0] = 9.0
    LET long AS POINTER TO FLOAT[] = NEW FLOAT[3]
    Show(table.CopyVector(0, "v", long))
    Show(table.CopyVector(-1, "v", dest))
    Show(table.CopyVector(2, "v", dest))
    Show(table.CopyVector(0, "none", dest))
    Show(table.CopyVector(0, "id", dest))
    PRINT table.SetNA(1, "v") IS Error
    Show(table.CopyVector(1, "v", dest))
    PRINT dest[0], dest[1], long[0], table.VectorSize("v")
    Show(table.CopyVector(0, "v", dest))
    PRINT dest[0], dest[1]
    LET none AS INTEGER OR Error = table.VectorSize("none")
    IF none IS Error THEN
        PRINT none.Code, none.Operation
    END IF
    LET single AS INTEGER OR Error = table.VectorSize("id")
    IF single IS Error THEN
        PRINT single.Code, single.Message
    END IF
END FUNCTION
"#,
        "FALSE FALSE\n\
         1 BNData.DataFrame.CopyVector destination length 3 does not match vector size 2\n\
         4 BNData.DataFrame.CopyVector row index -1 out of range for frame with 2 rows\n\
         4 BNData.DataFrame.CopyVector row index 2 out of range for frame with 2 rows\n\
         2 BNData.DataFrame.CopyVector column \"none\" not found\n\
         3 BNData.DataFrame.CopyVector column \"id\" does not hold vectors\n\
         FALSE\n\
         3 BNData.DataFrame.CopyVector row 1 of column \"v\" is NA\n\
         9.0 0.0 0.0 2\n\
         copied\n\
         1.0 2.0\n\
         2 BNData.DataFrame.VectorSize\n\
         3 column \"id\" does not hold vectors\n",
    );
}
