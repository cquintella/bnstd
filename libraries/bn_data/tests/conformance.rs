// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNData` programs on `bni`, static `bnc` and `bnc --dynamic-libraries`:
//! the three modes print what `bndata.md` specifies.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs, assert_refused_before_running};

const DATA: Provider = Provider::new("bn_data");

/// Runs `source` in the three modes from a scratch directory holding
/// `files` (name, content).
fn assert_with_files(label: &str, files: &[(&str, &str)], source: &str, expected: &str) {
    let dir = ScratchDir::new(label);
    for (name, content) in files {
        assert!(fs::write(dir.join(name), content).is_ok(), "write {name}");
    }
    let main = dir.join("main.bn");
    assert!(fs::write(&main, source).is_ok(), "write main.bn");
    assert_outputs(label, DATA.run_three_modes_in(&dir, label, &main), expected);
}

const FRAME: &str = "IMPORT BNData AS Data

FUNCTION Start() AS VOID
    LET df AS Data.DataFrame = NEW Data.DataFrame()
    LET nomes AS STRING[3] = [\"Ana\", \"Carlos\", \"João\"]
    LET idades AS INTEGER[3] = [28, 35, 42]
    LET pesos AS FLOAT[3] = [60.5, 70.0, 80.5]
    LET ativos AS BOOLEAN[3] = [TRUE, FALSE, TRUE]
    LET a1 AS VOID OR Error = df.AddStringColumn(\"Nome\", nomes)
    LET a2 AS VOID OR Error = df.AddIntegerColumn(\"Idade\", idades)
    LET a3 AS VOID OR Error = df.AddFloatColumn(\"Peso\", pesos)
    LET a4 AS VOID OR Error = df.AddBooleanColumn(\"Ativo\", ativos)
    PRINT a1 IS Error, a2 IS Error, a3 IS Error, a4 IS Error
    PRINT df.RowCount(), df.ColumnCount()
    PRINT df.ColumnName(0), df.ColumnName(3)
    PRINT df.GetString(2, \"Nome\"), df.GetInteger(1, \"Idade\"), df.GetFloat(0, \"Peso\"), df.GetBoolean(1, \"Ativo\")
    PRINT df.Mean(\"Idade\"), df.Median(\"Idade\"), df.Quartile1(\"Idade\"), df.Quartile3(\"Idade\"), df.Mode(\"Idade\")
    PRINT df.Stdev(\"Idade\"), df.Variance(\"Idade\"), df.Range(\"Idade\"), df.Min(\"Idade\"), df.Max(\"Idade\")
    PRINT df.Median(\"Peso\"), df.Range(\"Peso\"), df.Min(\"Peso\"), df.Max(\"Peso\")
    LET z AS Data.DataFrame OR Error = df.ZScore(\"Idade\")
    IF z IS Data.DataFrame THEN
        LET zn AS STRING OR Error = z.ColumnName(0)
        IF zn IS STRING THEN
            PRINT z.RowCount(), z.ColumnCount(), z.GetFloat(0, zn), z.GetFloat(1, zn), z.GetFloat(2, zn)
        END IF
    END IF
END FUNCTION
";

#[test]
fn columns_cells_and_statistics() {
    DATA.assert_three_way_parity(
        "data-frame",
        FRAME,
        "FALSE FALSE FALSE FALSE
3 4
Nome Ativo
João 35 60.5 FALSE
35.0 35.0 28.0 42.0 NA
7.0 49.0 14.0 28.0 42.0
70.0 20.0 60.5 80.5
3 1 -1.0 0.0 1.0
",
    );
}

const ERRORS: &str = "IMPORT BNData AS Data

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT \"unexpected\", result.Code, result.Message
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET df AS Data.DataFrame = NEW Data.DataFrame()
    LET nomes AS STRING[3] = [\"Ana\", \"Carlos\", \"João\"]
    LET idades AS INTEGER[3] = [28, 35, 42]
    LET curto AS INTEGER[2] = [1, 2]
    Check(df.AddStringColumn(\"Nome\", nomes))
    Check(df.AddIntegerColumn(\"Idade\", idades))
    LET e1 AS INTEGER OR NA OR Error = df.GetInteger(0, \"Nome\")
    IF e1 IS Error THEN
        PRINT \"type\", e1.Code = Data.TYPE_MISMATCH
    END IF
    LET e2 AS STRING OR NA OR Error = df.GetString(3, \"Nome\")
    IF e2 IS Error THEN
        PRINT \"row\", e2.Code = Data.OUT_OF_RANGE
    END IF
    LET e3 AS FLOAT OR Error = df.Mean(\"Nada\")
    IF e3 IS Error THEN
        PRINT \"name\", e3.Code = Data.NOT_FOUND
    END IF
    LET e4 AS FLOAT OR Error = df.Mean(\"Nome\")
    IF e4 IS Error THEN
        PRINT \"string stat\", e4.Code = Data.TYPE_MISMATCH
    END IF
    LET e5 AS VOID OR Error = df.AddIntegerColumn(\"Curto\", curto)
    IF e5 IS Error THEN
        PRINT \"length\", e5.Code = Data.INVALID_ARGUMENT
    END IF
    LET e6 AS VOID OR Error = df.AddIntegerColumn(\"Idade\", idades)
    IF e6 IS Error THEN
        PRINT \"duplicate\", e6.Code = Data.INVALID_ARGUMENT
    END IF
    LET e7 AS STRING OR Error = df.ColumnName(9)
    IF e7 IS Error THEN
        PRINT \"column\", e7.Code = Data.OUT_OF_RANGE
    END IF
    PRINT df.RowCount(), df.ColumnCount()
END FUNCTION
";

#[test]
fn every_failure_is_an_error_with_its_code_and_the_frame_is_unchanged() {
    DATA.assert_three_way_parity(
        "data-errors",
        ERRORS,
        "type TRUE
row TRUE
name TRUE
string stat TRUE
length TRUE
duplicate TRUE
column TRUE
3 2
",
    );
}

const SUBSETS: &str = "IMPORT BNData AS Data

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT \"unexpected\", result.Code, result.Message
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET df AS Data.DataFrame = NEW Data.DataFrame()
    LET nomes AS STRING[3] = [\"Ana\", \"Carlos\", \"João\"]
    LET idades AS INTEGER[3] = [28, 35, 42]
    LET pesos AS FLOAT[3] = [60.5, 70.0, 80.5]
    Check(df.AddStringColumn(\"Nome\", nomes))
    Check(df.AddIntegerColumn(\"Idade\", idades))
    Check(df.AddFloatColumn(\"Peso\", pesos))
    LET rows AS INTEGER[2] = [0, 2]
    LET cols AS INTEGER[1] = [1]
    LET s AS Data.DataFrame OR Error = df.Select(rows, cols)
    IF s IS Data.DataFrame THEN
        PRINT s.RowCount(), s.ColumnCount(), s.GetInteger(1, \"Idade\")
    END IF
    LET one AS INTEGER[1] = [0]
    LET twice AS INTEGER[2] = [1, 1]
    LET far AS INTEGER[1] = [5]
    LET sd AS Data.DataFrame OR Error = df.Select(one, twice)
    IF sd IS Error THEN
        PRINT \"repeat\", sd.Code = Data.INVALID_ARGUMENT
    END IF
    LET so AS Data.DataFrame OR Error = df.Select(far, one)
    IF so IS Error THEN
        PRINT \"select range\", so.Code = Data.OUT_OF_RANGE
    END IF
    LET sl AS Data.DataFrame OR Error = df.Slice(1, 2, 0, 1)
    IF sl IS Data.DataFrame THEN
        PRINT sl.RowCount(), sl.ColumnCount(), sl.GetString(0, \"Nome\")
    END IF
    LET sn AS Data.DataFrame OR Error = df.Slice(-1, 1, 0, 1)
    IF sn IS Error THEN
        PRINT \"negative\", sn.Code = Data.INVALID_ARGUMENT
    END IF
    LET sr AS Data.DataFrame OR Error = df.Slice(2, 5, 0, 1)
    IF sr IS Error THEN
        PRINT \"slice range\", sr.Code = Data.OUT_OF_RANGE
    END IF
    LET l1 AS VOID OR Error = df.SetLabel(\"Peso\", \"Massa\")
    PRINT l1 IS Error, df.ColumnName(2)
    LET l2 AS VOID OR Error = df.SetLabel(\"Nome\", \"Idade\")
    IF l2 IS Error THEN
        PRINT \"label taken\", l2.Code = Data.INVALID_ARGUMENT
    END IF
    LET l3 AS VOID OR Error = df.SetLabel(\"X\", \"Y\")
    IF l3 IS Error THEN
        PRINT \"label missing\", l3.Code = Data.NOT_FOUND
    END IF
    LET t AS Data.DataFrame OR Error = df.Transpose()
    IF t IS Data.DataFrame THEN
        PRINT \"transpose rows\", t.RowCount()
    END IF
    LET ints AS POINTER TO INTEGER[] = NEW INTEGER[3]
    LET c1 AS VOID OR Error = df.CopyIntegerColumn(\"Idade\", ints)
    PRINT c1 IS Error, ints[0], ints[2]
    LET floats AS POINTER TO FLOAT[] = NEW FLOAT[3]
    LET c2 AS VOID OR Error = df.CopyFloatColumn(\"Massa\", floats)
    PRINT c2 IS Error, floats[1]
    LET short AS POINTER TO INTEGER[] = NEW INTEGER[2]
    LET c3 AS VOID OR Error = df.CopyIntegerColumn(\"Idade\", short)
    IF c3 IS Error THEN
        PRINT \"copy length\", c3.Code = Data.INVALID_ARGUMENT
    END IF
    LET c4 AS VOID OR Error = df.CopyIntegerColumn(\"Nome\", ints)
    IF c4 IS Error THEN
        PRINT \"copy type\", c4.Code = Data.TYPE_MISMATCH
    END IF
    RELEASE ints
    RELEASE floats
    RELEASE short
END FUNCTION
";

#[test]
fn subsets_labels_transpose_and_copy_out_regions() {
    DATA.assert_three_way_parity(
        "data-subsets",
        SUBSETS,
        "2 1 42
repeat TRUE
select range TRUE
2 1 Carlos
negative TRUE
slice range TRUE
FALSE Massa
label taken TRUE
label missing TRUE
transpose rows 3
FALSE 28 42
FALSE 70.0
copy length TRUE
copy type TRUE
",
    );
}

const COMBINE: &str = "IMPORT BNData AS Data

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT \"unexpected\", result.Code, result.Message
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET left AS Data.DataFrame = NEW Data.DataFrame()
    LET ids AS INTEGER[3] = [1, 2, 3]
    LET names AS STRING[3] = [\"a\", \"b\", \"c\"]
    Check(left.AddIntegerColumn(\"id\", ids))
    Check(left.AddStringColumn(\"name\", names))
    LET right AS Data.DataFrame = NEW Data.DataFrame()
    LET keys AS INTEGER[3] = [2, 3, 4]
    LET scores AS FLOAT[3] = [20.0, 30.0, 40.0]
    Check(right.AddIntegerColumn(\"key\", keys))
    Check(right.AddFloatColumn(\"score\", scores))
    LET inner AS Data.DataFrame OR Error = left.Join(right, \"id\", \"key\")
    IF inner IS Data.DataFrame THEN
        PRINT \"inner\", inner.RowCount(), inner.ColumnCount(), inner.Mean(\"score\")
    END IF
    LET l AS Data.DataFrame OR Error = left.LeftJoin(right, \"id\", \"key\")
    IF l IS Data.DataFrame THEN
        PRINT \"left\", l.RowCount(), l.CountNA(\"score\"), l.CountNA(\"name\")
    END IF
    LET r AS Data.DataFrame OR Error = left.RightJoin(right, \"id\", \"key\")
    IF r IS Data.DataFrame THEN
        PRINT \"right\", r.RowCount(), r.CountNA(\"name\"), r.Max(\"id\")
    END IF
    LET f AS Data.DataFrame OR Error = left.FullJoin(right, \"id\", \"key\")
    IF f IS Data.DataFrame THEN
        PRINT \"full\", f.RowCount(), f.CountNA(\"name\"), f.CountNA(\"score\"), f.Max(\"id\"), f.Min(\"id\")
    END IF
    LET self_join AS Data.DataFrame OR Error = left.Join(left, \"id\", \"id\")
    IF self_join IS Error THEN
        PRINT \"duplicate label\", self_join.Code = Data.INVALID_ARGUMENT
    END IF
    LET doubled AS Data.DataFrame OR Error = left.AppendRows(left)
    IF doubled IS Data.DataFrame THEN
        PRINT \"rows\", doubled.RowCount(), doubled.ColumnCount(), doubled.GetString(4, \"name\")
    END IF
    LET extra AS Data.DataFrame = NEW Data.DataFrame()
    LET more AS BOOLEAN[3] = [TRUE, TRUE, FALSE]
    Check(extra.AddBooleanColumn(\"flag\", more))
    LET wide AS Data.DataFrame OR Error = left.AppendColumns(extra)
    IF wide IS Data.DataFrame THEN
        PRINT \"columns\", wide.RowCount(), wide.ColumnCount(), wide.GetBoolean(2, \"flag\")
    END IF
    LET clash AS Data.DataFrame OR Error = left.AppendColumns(left)
    IF clash IS Error THEN
        PRINT \"label clash\", clash.Code = Data.INVALID_ARGUMENT
    END IF
    LET pair AS Data.DataFrame = NEW Data.DataFrame()
    LET two AS INTEGER[2] = [1, 2]
    Check(pair.AddIntegerColumn(\"other\", two))
    LET uneven AS Data.DataFrame OR Error = left.AppendColumns(pair)
    IF uneven IS Error THEN
        PRINT \"row counts\", uneven.Code = Data.INVALID_ARGUMENT
    END IF
END FUNCTION
";

#[test]
fn joins_and_appends_including_a_frame_with_itself() {
    DATA.assert_three_way_parity(
        "data-combine",
        COMBINE,
        "inner 2 3 25.0
left 3 1 0
right 3 1 4.0
full 4 1 1 4.0 1.0
duplicate label TRUE
rows 6 2 b
columns 3 3 FALSE
label clash TRUE
row counts TRUE
",
    );
}

const CSV_NA: &str = "IMPORT BNData AS Data
IMPORT HOST.FileSystem AS FS

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT \"unexpected\", result.Code, result.Message
    END IF
END FUNCTION

FUNCTION Load(path AS STRING) AS Data.DataFrame OR Error
    LET file AS FS.File OR Error = FS.Open(path, FS.READ)
    IF file IS Error THEN
        RETURN file
    END IF
    LET table AS Data.DataFrame OR Error = Data.ReadCSV(file, TRUE, \";\")
    Check(file.Close())
    RETURN table
END FUNCTION

FUNCTION Start() AS VOID
    LET t AS Data.DataFrame OR Error = Load(\"quoted.csv\")
    IF t IS Error THEN
        PRINT \"load\", t.Code
        RETURN
    END IF
    PRINT t.RowCount(), t.ColumnCount(), t.GetString(0, \"nome\")
    PRINT t.GetString(1, \"nome\")
    LET empty_cell AS STRING OR NA OR Error = t.GetString(1, \"valor\")
    IF empty_cell IS STRING THEN
        PRINT \"[\" + empty_cell + \"]\"
    END IF
    LET c AS VOID OR Error = t.ConvertToFloat(\"valor\")
    PRINT c IS Error, t.CountNA(\"valor\"), t.Mean(\"valor\"), t.GetFloat(1, \"valor\")
    LET copy_na AS POINTER TO FLOAT[] = NEW FLOAT[3]
    LET cn AS VOID OR Error = t.CopyFloatColumn(\"valor\", copy_na)
    IF cn IS Error THEN
        PRINT \"copy na\", cn.Code = Data.TYPE_MISMATCH
    END IF
    LET dropped AS Data.DataFrame OR Error = t.DropNA()
    IF dropped IS Data.DataFrame THEN
        PRINT \"dropna\", dropped.RowCount(), t.RowCount()
    END IF
    LET filled AS VOID OR Error = t.FillNA(\"valor\", 5.0)
    PRINT filled IS Error, t.CountNA(\"valor\"), t.Mean(\"valor\")
    LET fs AS VOID OR Error = t.FillNA(\"nome\", 1.0)
    IF fs IS Error THEN
        PRINT \"fill string\", fs.Code = Data.TYPE_MISMATCH
    END IF

    LET n AS Data.DataFrame OR Error = Load(\"ints.csv\")
    IF n IS Data.DataFrame THEN
        LET ci AS VOID OR Error = n.ConvertToInteger(\"z\")
        PRINT ci IS Error, n.CountNA(\"z\"), n.GetInteger(0, \"z\"), n.GetInteger(1, \"z\")
        LET fi AS VOID OR Error = n.FillNA(\"z\", 2.5)
        IF fi IS Error THEN
            PRINT \"fill fraction\", fi.Code = Data.INVALID_ARGUMENT, n.CountNA(\"z\")
        END IF
        LET fw AS VOID OR Error = n.FillNA(\"z\", 5.0)
        PRINT fw IS Error, n.GetInteger(1, \"z\")
        LET big AS VOID OR Error = n.ConvertToInteger(\"big\")
        IF big IS Error THEN
            PRINT \"overflow\", big.Code = Data.TYPE_MISMATCH, n.GetString(0, \"big\")
        END IF
        LET cf AS VOID OR Error = n.ConvertToFloat(\"empty\")
        PRINT cf IS Error, n.CountNA(\"empty\"), n.Mode(\"empty\")
        LET mn AS FLOAT OR Error = n.Min(\"empty\")
        PRINT \"empty min\", mn IS Error
    END IF

    LET ragged AS Data.DataFrame OR Error = Load(\"ragged.csv\")
    IF ragged IS Error THEN
        PRINT \"ragged\", ragged.Code = Data.INVALID_FORMAT
    END IF
    LET dupe AS Data.DataFrame OR Error = Load(\"dupe.csv\")
    IF dupe IS Error THEN
        PRINT \"duplicate header\", dupe.Code = Data.INVALID_ARGUMENT
    END IF
    RELEASE copy_na
END FUNCTION
";

#[test]
fn csv_quoting_conversion_and_missing_values() {
    assert_with_files(
        "data-csv-na",
        &[
            (
                "quoted.csv",
                "nome;valor\n\"Silva; Ana\";10\n\"diz \"\"oi\"\"\";\nJoao;30\n",
            ),
            ("ints.csv", "z;big;empty\n4;99999999999;\n;1;\n6;2;\n"),
            ("ragged.csv", "a;b\n1\n"),
            ("dupe.csv", "a;a\n1;2\n"),
        ],
        CSV_NA,
        "3 2 Silva; Ana
diz \"oi\"
[]
FALSE 1 20.0 NA
copy na TRUE
dropna 2 3
FALSE 0 15.0
fill string TRUE
FALSE 1 4 NA
fill fraction TRUE 1
FALSE 5
overflow TRUE 99999999999
FALSE 3 NA
empty min TRUE
ragged TRUE
duplicate header TRUE
",
    );
}

const CSV_IO: &str = "IMPORT BNData AS Data
IMPORT HOST.FileSystem AS FS

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT \"unexpected\", result.Code, result.Message
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET df AS Data.DataFrame = NEW Data.DataFrame()
    LET nomes AS STRING[2] = [\"a,b\", \"diz \\\"oi\\\"\"]
    LET ns AS INTEGER[2] = [1, 2]
    Check(df.AddStringColumn(\"Nome\", nomes))
    Check(df.AddIntegerColumn(\"N,1\", ns))
    LET out AS FS.File OR Error = FS.Open(\"out.csv\", FS.WRITE)
    IF out IS Error THEN
        PRINT \"open out\", out.Code
        RETURN
    END IF
    LET written AS VOID OR Error = Data.WriteCSV(out, df, TRUE, \",\")
    Check(out.Close())
    PRINT \"written\", written IS Error
    LET back AS FS.File OR Error = FS.Open(\"out.csv\", FS.READ)
    IF back IS Error THEN
        PRINT \"open back\", back.Code
        RETURN
    END IF
    LET bad AS Data.DataFrame OR Error = Data.ReadCSV(back, TRUE, \";;\")
    IF bad IS Error THEN
        PRINT \"separator\", bad.Code = Data.INVALID_ARGUMENT
    END IF
    LET r AS Data.DataFrame OR Error = Data.ReadCSV(back, TRUE, \",\")
    IF r IS Data.DataFrame THEN
        Check(r.ConvertToInteger(\"N,1\"))
        PRINT \"round trip\", r.RowCount(), r.ColumnCount(), r.GetString(0, \"Nome\"), r.GetString(1, \"Nome\"), r.GetInteger(1, \"N,1\")
    END IF
    LET wr AS VOID OR Error = Data.WriteCSV(back, df, TRUE, \",\")
    IF wr IS Error THEN
        PRINT \"write to read file\", wr.Code = Data.IO_FAILED
    END IF
    Check(back.Close())
    LET again AS Data.DataFrame OR Error = Data.ReadCSV(back, TRUE, \",\")
    LET direct AS STRING OR Error = back.ReadAll()
    IF again IS Error AND direct IS Error THEN
        PRINT \"closed read\", again.Code = Data.IO_FAILED
        PRINT direct.Code
        PRINT again.Cause
    END IF
END FUNCTION
";

#[test]
fn csv_write_read_back_and_io_failures() {
    let dir = ScratchDir::new("data-csv-io");
    let main = dir.join("main.bn");
    assert!(fs::write(&main, CSV_IO).is_ok(), "write main.bn");
    let (bni_out, static_out, dyn_out) = DATA.run_three_modes_in(&dir, "data-csv-io", &main);
    for (mode, out) in [
        ("bni", bni_out),
        ("bnc static", static_out),
        ("bnc dynamic", dyn_out),
    ] {
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert!(
            out.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(
            lines.get(..5),
            Some(
                &[
                    "written FALSE",
                    "separator TRUE",
                    "round trip 2 2 a,b diz \"oi\" 2",
                    "write to read file TRUE",
                    "closed read TRUE",
                ][..]
            ),
            "{mode}: {stdout}"
        );
        // The FS Error keeps its own code in Cause.
        let (Some(fs_code), Some(cause)) = (lines.get(5), lines.get(6)) else {
            unreachable!("{mode}: missing FS code and Cause lines: {stdout}");
        };
        assert!(
            cause.contains(fs_code),
            "{mode}: Cause {cause:?} lacks FS code {fs_code}"
        );
        assert_eq!(lines.len(), 7, "{mode}: {stdout}");
    }
}

/// `INTEGER[]` takes only `INTEGER` vectors: a wider vector is refused
/// before running (B138 under binding 2).
#[test]
fn a_vector_of_another_integer_type_is_refused_before_running() {
    for (label, declaration) in [
        (
            "data-uint64",
            "LET wide AS UINT64[2] = [9223372036854775807, 9223372036854775808]",
        ),
        ("data-int64", "LET wide AS INT64[2] = [1, 2]"),
    ] {
        assert_refused_before_running(
            label,
            &format!(
                "IMPORT BNData AS Data\nFUNCTION Start() AS VOID\n    LET df AS Data.DataFrame = NEW Data.DataFrame()\n    {declaration}\n    LET added AS VOID OR Error = df.AddIntegerColumn(\"W\", wide)\n    PRINT added IS Error\nEND FUNCTION\n"
            ),
            "TYPE_MISMATCH",
        );
    }
}

/// Frames created and dropped in a loop are released: the program ends
/// normally, with no handle left behind to fail at exit.
#[test]
fn frames_released_in_a_loop() {
    DATA.assert_three_way_parity(
        "data-release",
        "IMPORT BNData AS Data

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT \"unexpected\", result.Code, result.Message
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET total AS INTEGER = 0
    LET values AS INTEGER[2] = [1, 2]
    FOR i AS INTEGER = 1 TO 2000
        LET f AS Data.DataFrame = NEW Data.DataFrame()
        Check(f.AddIntegerColumn(\"v\", values))
        total = total + f.RowCount()
    END FOR
    PRINT total
END FUNCTION
",
        "4000\n",
    );
}

/// `INT64` columns and `SetNA` (D-8, D-9): 64-bit integer cells round-trip,
/// `GetInteger` refuses a cell outside `INTEGER`, and `SetNA` marks one cell
/// missing in a column of any type, refusing a missing name or row.
const INT64_AND_SET_NA: &str = "IMPORT BNData AS Data
FUNCTION Start() AS VOID
    LET df AS Data.DataFrame = NEW Data.DataFrame()
    LET big AS INT64[3] = [5000000000, -7, 9007199254740993]
    LET nomes AS STRING[3] = [\"a\", \"b\", \"c\"]
    PRINT df.AddInt64Column(\"N\", big) IS Error, df.AddStringColumn(\"S\", nomes) IS Error
    PRINT df.GetInt64(0, \"N\"), df.GetInt64(1, \"N\"), df.GetInt64(2, \"N\")
    PRINT df.GetInteger(1, \"N\")
    LET wide AS INTEGER OR NA OR Error = df.GetInteger(0, \"N\")
    IF wide IS Error THEN
        PRINT \"wide\", wide.Code = Data.TYPE_MISMATCH
    END IF
    LET text AS INT64 OR NA OR Error = df.GetInt64(0, \"S\")
    IF text IS Error THEN
        PRINT \"text\", text.Code = Data.TYPE_MISMATCH
    END IF
    PRINT df.SetNA(1, \"N\") IS Error, df.SetNA(2, \"S\") IS Error
    PRINT df.GetInt64(1, \"N\") IS NA, df.GetString(2, \"S\") IS NA, df.CountNA(\"N\"), df.CountNA(\"S\")
    PRINT df.GetInt64(0, \"N\"), df.RowCount()
    LET missing AS VOID OR Error = df.SetNA(0, \"Nada\")
    IF missing IS Error THEN
        PRINT \"name\", missing.Code = Data.NOT_FOUND
    END IF
    LET outside AS VOID OR Error = df.SetNA(3, \"N\")
    IF outside IS Error THEN
        PRINT \"row\", outside.Code = Data.OUT_OF_RANGE
    END IF
END FUNCTION
";

#[test]
fn int64_columns_and_set_na() {
    DATA.assert_three_way_parity(
        "data-int64-set-na",
        INT64_AND_SET_NA,
        "FALSE FALSE\n5000000000 -7 9007199254740993\n-7\nwide TRUE\ntext TRUE\nFALSE FALSE\nTRUE TRUE 1 1\n5000000000 3\nname TRUE\nrow TRUE\n",
    );
}

#[test]
fn a_vector_of_another_type_is_refused_by_add_int64_column() {
    assert_refused_before_running(
        "data-int64-int32",
        "IMPORT BNData AS Data\nFUNCTION Start() AS VOID\n    LET df AS Data.DataFrame = NEW Data.DataFrame()\n    LET narrow AS INTEGER[2] = [1, 2]\n    LET added AS VOID OR Error = df.AddInt64Column(\"W\", narrow)\n    PRINT added IS Error\nEND FUNCTION\n",
        "TYPE_MISMATCH",
    );
}
