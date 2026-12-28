// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Every member of `DataFrame` has a stated result for a vector column
//! (`bndata.md`, "Vector columns"), on `bni`, static `bnc` and
//! `bnc --dynamic-libraries`.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs, bnstd_root};

const DATA: Provider = Provider::new("bn_data");

const IMPORT: &str = "IMPORT BNData AS Data\n";

/// A table of three rows: `id`, and `v` with the vectors (1, 2), `NA`, (5, 6).
const HELPERS: &str = r#"
FUNCTION Make() AS Data.DataFrame
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET ids AS INTEGER[3] = [10, 20, 30]
    LET values AS FLOAT[6] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
    LET a AS VOID OR Error = table.AddIntegerColumn("id", ids)
    LET b AS VOID OR Error = table.AddVectorColumn("v", values, 2)
    LET c AS VOID OR Error = table.SetNA(1, "v")
    IF a IS Error OR b IS Error OR c IS Error THEN
        PRINT "not made"
    END IF
    RETURN table
END FUNCTION

FUNCTION ShowTable(label AS STRING, result AS Data.DataFrame OR Error, column AS STRING) AS VOID
    IF result IS Error THEN
        PRINT label, result.Code, result.Message
        RETURN
    END IF
    PRINT label, result.RowCount(), result.ColumnCount(), result.VectorSize(column)
    LET one AS POINTER TO FLOAT[] = NEW FLOAT[2]
    FOR row AS INTEGER = 0 TO result.RowCount() - 1
        LET copied AS VOID OR Error = result.CopyVector(row, column, one)
        IF copied IS Error THEN
            PRINT "   ", copied.Message
        ELSE
            PRINT "   ", one[0], one[1]
        END IF
    END FOR
END FUNCTION

FUNCTION Refused(label AS STRING, result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT label, result.Code, result.Message
    ELSE
        PRINT label, "accepted"
    END IF
END FUNCTION

FUNCTION RefusedNumber(label AS STRING, result AS FLOAT OR Error) AS VOID
    IF result IS Error THEN
        PRINT label, result.Code, result.Message
    ELSE
        PRINT label, "accepted"
    END IF
END FUNCTION

"#;

const KEPT: &str = r#"FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = Make()
    PRINT table.CountNA("v"), table.ColumnName(1), table.ColumnType("v")
    LET rows AS INTEGER[2] = [2, 0]
    LET columns AS INTEGER[1] = [1]
    ShowTable("Select", table.Select(rows, columns), "v")
    ShowTable("Slice", table.Slice(1, 2, 0, 2), "v")
    ShowTable("Slice none", table.Slice(0, 0, 0, 2), "v")
    ShowTable("DropNA", table.DropNA(), "v")
    ShowTable("AppendRows", table.AppendRows(Make()), "v")
    LET names AS Data.DataFrame = NEW Data.DataFrame()
    LET keys AS INTEGER[2] = [30, 40]
    PRINT names.AddIntegerColumn("key", keys) IS Error
    ShowTable("Join", table.Join(names, "id", "key"), "v")
    ShowTable("LeftJoin", table.LeftJoin(names, "id", "key"), "v")
    ShowTable("RightJoin", table.RightJoin(names, "id", "key"), "v")
    ShowTable("FullJoin", names.FullJoin(table, "key", "id"), "v")
    LET others AS Data.DataFrame = NEW Data.DataFrame()
    LET flags AS BOOLEAN[3] = [TRUE, FALSE, TRUE]
    PRINT others.AddBooleanColumn("flag", flags) IS Error
    ShowTable("AppendColumns", others.AppendColumns(table), "v")
    PRINT table.SetLabel("v", "w") IS Error
    ShowTable("SetLabel", table, "w")
    // A table keeps the vectors it took from one that is gone.
    LET all AS INTEGER[3] = [0, 1, 2]
    LET kept AS Data.DataFrame OR Error = Make().Select(all, columns)
    ShowTable("kept", kept, "v")
END FUNCTION
"#;

#[test]
fn operations_that_move_cells_keep_the_vectors() {
    let missing = |row: usize| format!("    row {row} of column \"v\" is NA\n");
    let (first, last) = ("    1.0 2.0\n", "    5.0 6.0\n");
    let whole = format!("{first}{}{last}", missing(1));
    let expected = [
        "1 v VECTOR\n".to_owned(),
        format!("Select 2 1 2\n{last}{first}"),
        format!("Slice 2 2 2\n{}{last}", missing(0)),
        "Slice none 0 2 2\n".to_owned(),
        format!("DropNA 2 2 2\n{first}{last}"),
        format!("AppendRows 6 2 2\n{whole}{first}{}{last}", missing(4)),
        "FALSE\n".to_owned(),
        format!("Join 1 2 2\n{last}"),
        format!("LeftJoin 3 2 2\n{whole}"),
        format!("RightJoin 2 2 2\n{last}{}", missing(1)),
        format!("FullJoin 4 2 2\n{last}{}{first}{}", missing(1), missing(3)),
        "FALSE\n".to_owned(),
        format!("AppendColumns 3 3 2\n{whole}"),
        "FALSE\n".to_owned(),
        format!("SetLabel 3 2 2\n{}", whole.replace("\"v\"", "\"w\"")),
        format!("kept 3 1 2\n{whole}"),
    ];
    DATA.assert_three_way_parity(
        "vector-kept",
        &format!("{IMPORT}{HELPERS}{KEPT}"),
        &expected.concat(),
    );
}

const APPENDED: &str = r#"FUNCTION OneColumn(name AS STRING, kind AS INTEGER) AS Data.DataFrame
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET values AS FLOAT[6] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
    LET single AS FLOAT[1] = [7.0]
    IF kind > 0 THEN
        table.AddVectorColumn(name, values, kind)
    ELSE
        table.AddFloatColumn(name, single)
        IF kind < 0 THEN
            table.SetNA(0, name)
        END IF
    END IF
    RETURN table
END FUNCTION

FUNCTION Start() AS VOID
    ShowTable("two sizes", OneColumn("v", 2).AppendRows(OneColumn("v", 3)), "v")
    ShowTable("number after", OneColumn("v", 2).AppendRows(OneColumn("v", 0)), "v")
    ShowTable("number before", OneColumn("v", 0).AppendRows(OneColumn("v", 2)), "v")
    ShowTable("NA after", OneColumn("v", 2).AppendRows(OneColumn("v", -1)), "v")
    ShowTable("NA before", OneColumn("v", -1).AppendRows(OneColumn("v", 2)), "v")
    // A vector column without a vector has its type.
    LET empty AS Data.DataFrame OR Error = OneColumn("v", 2).Slice(0, 0, 0, 1)
    IF empty IS Data.DataFrame THEN
        ShowTable("empty and number", empty.AppendRows(OneColumn("v", 0)), "v")
        ShowTable("empty and size 3", empty.AppendRows(OneColumn("v", 3)), "v")
    END IF
END FUNCTION
"#;

#[test]
fn appended_rows_have_one_type() {
    let rows = "    1.0 2.0\n    3.0 4.0\n    5.0 6.0\n";
    let sizes = "3 the vectors of column \"v\" have size 2 in one table and 3 in the other\n";
    let types = "3 column \"v\" types differ between frames\n";
    let expected = [
        format!("two sizes {sizes}"),
        format!("number after {types}"),
        format!("number before {types}"),
        format!("NA after 4 1 2\n{rows}    row 3 of column \"v\" is NA\n"),
        format!("NA before 4 1 2\n    row 0 of column \"v\" is NA\n{rows}"),
        format!("empty and number {types}"),
        format!("empty and size 3 {sizes}"),
    ];
    DATA.assert_three_way_parity(
        "vector-appended",
        &format!("{IMPORT}{HELPERS}{APPENDED}"),
        &expected.concat(),
    );
}

const REFUSED: &str = r#"FUNCTION RefusedCells(table AS Data.DataFrame, row AS INTEGER) AS VOID
    LET s AS STRING OR NA OR Error = table.GetString(row, "v")
    LET i AS INTEGER OR NA OR Error = table.GetInteger(row, "v")
    LET l AS INT64 OR NA OR Error = table.GetInt64(row, "v")
    LET f AS FLOAT OR NA OR Error = table.GetFloat(row, "v")
    LET b AS BOOLEAN OR NA OR Error = table.GetBoolean(row, "v")
    IF s IS Error THEN
        PRINT "GetString", s.Code, s.Message
    END IF
    IF i IS Error THEN
        PRINT "GetInteger", i.Code, i.Message
    END IF
    IF l IS Error THEN
        PRINT "GetInt64", l.Code, l.Message
    END IF
    IF f IS Error THEN
        PRINT "GetFloat", f.Code, f.Message
    END IF
    IF b IS Error THEN
        PRINT "GetBoolean", b.Code, b.Message
    END IF
END FUNCTION

// Every operation on single values; none depends on what the cells hold.
FUNCTION RefuseAll(table AS Data.DataFrame) AS VOID
    Refused("ConvertToInteger", table.ConvertToInteger("v"))
    Refused("ConvertToFloat", table.ConvertToFloat("v"))
    Refused("FillNA", table.FillNA("v", 0.0))
    RefusedNumber("Mean", table.Mean("v"))
    RefusedNumber("Median", table.Median("v"))
    RefusedNumber("Quartile1", table.Quartile1("v"))
    RefusedNumber("Quartile3", table.Quartile3("v"))
    RefusedNumber("Stdev", table.Stdev("v"))
    RefusedNumber("Variance", table.Variance("v"))
    RefusedNumber("Range", table.Range("v"))
    RefusedNumber("Min", table.Min("v"))
    RefusedNumber("Max", table.Max("v"))
    LET mode AS FLOAT OR NA OR Error = table.Mode("v")
    IF mode IS Error THEN
        PRINT "Mode", mode.Code, mode.Message
    END IF
    ShowTable("ZScore", table.ZScore("v"), "v")
    LET integers AS POINTER TO INTEGER[] = NEW INTEGER[3]
    LET floats AS POINTER TO FLOAT[] = NEW FLOAT[3]
    Refused("CopyIntegerColumn", table.CopyIntegerColumn("v", integers))
    Refused("CopyFloatColumn", table.CopyFloatColumn("v", floats))
    ShowTable("Transpose", table.Transpose(), "v")
    LET key AS Data.DataFrame = NEW Data.DataFrame()
    LET ids AS INTEGER[1] = [10]
    PRINT key.AddIntegerColumn("key", ids) IS Error
    ShowTable("Join", table.Join(key, "v", "key"), "v")
    ShowTable("LeftJoin", table.LeftJoin(key, "v", "key"), "v")
    ShowTable("RightJoin", key.RightJoin(table, "key", "v"), "v")
    ShowTable("FullJoin", key.FullJoin(table, "key", "v"), "v")
    LET file AS FS.File OR Error = FS.Open("out.csv", FS.WRITE)
    IF file IS Error THEN
        PRINT "not opened"
        RETURN
    END IF
    Refused("WriteCSV", Data.WriteCSV(file, table, TRUE, ","))
    file.Close()
END FUNCTION

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = Make()
    RefusedCells(table, 0)
    RefusedCells(table, 1)
    RefuseAll(table)
    PRINT "all NA"
    PRINT table.SetNA(0, "v") IS Error, table.SetNA(2, "v") IS Error
    RefuseAll(table)
    PRINT table.CountNA("v"), table.VectorSize("v")
    LET none AS Data.DataFrame OR Error = table.Slice(0, 0, 0, 2)
    IF none IS Data.DataFrame THEN
        PRINT "no rows"
        RefuseAll(none)
    END IF
END FUNCTION
"#;

/// What `RefuseAll` prints.
fn refused(names: &[&str]) -> String {
    let line = |name: &&str| format!("{name} 3 column \"v\" holds vectors\n");
    names.iter().map(line).collect::<Vec<_>>().concat()
}

#[test]
fn operations_on_single_values_refuse_a_vector_column() {
    let cells = refused(&[
        "GetString",
        "GetInteger",
        "GetInt64",
        "GetFloat",
        "GetBoolean",
    ]);
    let before_key = refused(&[
        "ConvertToInteger",
        "ConvertToFloat",
        "FillNA",
        "Mean",
        "Median",
        "Quartile1",
        "Quartile3",
        "Stdev",
        "Variance",
        "Range",
        "Min",
        "Max",
        "Mode",
        "ZScore",
        "CopyIntegerColumn",
        "CopyFloatColumn",
        "Transpose",
    ]);
    let after_key = refused(&["Join", "LeftJoin", "RightJoin", "FullJoin", "WriteCSV"]);
    let all = format!("{before_key}FALSE\n{after_key}");
    let expected = format!("{cells}{cells}{all}all NA\nFALSE FALSE\n{all}3 2\nno rows\n{all}");
    let label = "vector-refused";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    assert!(
        fs::write(
            &main,
            format!("{IMPORT}IMPORT HOST.FileSystem AS FS\n{HELPERS}{REFUSED}")
        )
        .is_ok()
    );
    assert_outputs(
        label,
        DATA.run_three_modes_in(&dir, label, &main),
        &expected,
    );
    let written = fs::read_to_string(dir.join("out.csv"));
    assert!(
        matches!(written.as_deref(), Ok("")),
        "WriteCSV wrote: {written:?}"
    );
}

/// The members of `DataFrame` that the module declares.
fn members() -> Vec<String> {
    let module = fs::read_to_string(bnstd_root().join("modules/bn/BNData.bn")).unwrap_or_default();
    let class = module
        .split_once("EXPORT CLASS DataFrame")
        .and_then(|(_, rest)| rest.split_once("END CLASS"))
        .map_or("", |(class, _)| class);
    class
        .lines()
        .filter_map(|line| line.trim().strip_prefix("PUBLIC FUNCTION "))
        .filter_map(|declaration| declaration.split_once('('))
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// The two members of a column of single values that no vector column reaches.
const ADDS_SINGLE_VALUES: [&str; 2] = ["AddStringColumn", "AddInt64Column"];

#[test]
fn every_member_of_a_table_is_in_a_program_of_this_test() {
    let programs = [HELPERS, KEPT, APPENDED, REFUSED].concat();
    let members = members();
    assert!(members.len() > 40, "the members of the class: {members:?}");
    for member in members {
        let is_called = programs.contains(&format!(".{member}("));
        assert!(
            is_called || member == "CONSTRUCTOR" || ADDS_SINGLE_VALUES.contains(&member.as_str()),
            "{member}: state in bndata.md what it does with a vector column, and test it here"
        );
    }
}
