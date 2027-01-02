// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Data.Nearest` (`bndata.md`, "The nearest rows") on `bni`, static `bnc` and
//! `bnc --dynamic-libraries`.

use bn_core_math::cosine_similarity_values;
use bn_provider_test::Provider;

const DATA: Provider = Provider::new("bn_data");

const ROWS: usize = 1000;
const SIZE: usize = 8;

/// The numbers the program makes: a fixed seed and integer steps.
fn numbers() -> impl Iterator<Item = f64> {
    let next = |value: &i32| Some((value * 1103 + 12345) % 100_003);
    std::iter::successors(Some(7), next)
        .skip(1)
        .map(|value| f64::from(value) / 100_003.0 - 0.5)
}

#[test]
fn the_rows_and_scores_are_those_of_a_full_sort() {
    let program = r#"IMPORT BNData AS Data

FUNCTION Start() AS VOID
    LET ids AS INTEGER[1000]
    LET models AS STRING[1000]
    LET values AS POINTER TO FLOAT[] = NEW FLOAT[8000]
    LET seed AS INTEGER = 7
    FOR i AS INTEGER = 0 TO 7999
        seed = (seed * 1103 + 12345) % 100003
        values[i] = (seed AS FLOAT) / 100003.0 - 0.5
    END FOR
    FOR i AS INTEGER = 0 TO 999
        ids[i] = i
        models[i] = "m"
    END FOR
    LET query AS FLOAT[8]
    FOR i AS INTEGER = 0 TO 7
        seed = (seed * 1103 + 12345) % 100003
        query[i] = (seed AS FLOAT) / 100003.0 - 0.5
    END FOR
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    PRINT table.AddIntegerColumn("id", ids) IS Error, table.AddVectorColumn("v", values, 8) IS Error, table.AddStringColumn("v_model", models) IS Error
    LET near AS Data.DataFrame OR Error = Data.Nearest(table, "v", query, "m", 5000)
    IF near IS Error THEN
        PRINT near.Code, near.Message
        RETURN
    END IF
    PRINT near.RowCount(), near.ColumnCount(), near.ColumnName(3), near.VectorSize("v")
    FOR row AS INTEGER = 0 TO near.RowCount() - 1
        PRINT near.GetInteger(row, "id"), near.GetFloat(row, "score")
    END FOR
END FUNCTION
"#;
    let all: Vec<f64> = numbers().take((ROWS + 1) * SIZE).collect();
    let (values, query) = all.split_at(ROWS * SIZE);
    #[allow(clippy::cast_possible_truncation, reason = "the cells are FLOAT32")]
    let kept: Vec<f64> = values
        .iter()
        .map(|value| f64::from(*value as f32))
        .collect();
    let mut rows: Vec<(usize, f64)> = kept
        .chunks(SIZE)
        .map(|row| cosine_similarity_values(row.iter().copied(), query.iter().copied()))
        .map(|score| score.unwrap_or(f64::NAN))
        .enumerate()
        .collect();
    rows.sort_by(|left, right| right.1.total_cmp(&left.1));
    let lines: Vec<String> = rows
        .iter()
        .map(|(id, score)| format!("{id} {score:?}\n"))
        .collect();
    DATA.assert_three_way_parity(
        "nearest-sort",
        program,
        &format!("FALSE FALSE FALSE\n1000 4 score 8\n{}", lines.concat()),
    );
}

const TABLE: &str = r#"IMPORT BNData AS Data

FUNCTION Make() AS Data.DataFrame
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    LET names AS STRING[5] = ["east", "north", "far east", "none", "west"]
    LET values AS FLOAT[10] = [1.0, 0.0, 0.0, 1.0, 5.0, 0.0, 1.0, 1.0, -1.0, 0.0]
    LET models AS STRING[5] = ["m", "m", "m", "m", "m"]
    PRINT table.AddStringColumn("name", names) IS Error, table.AddVectorColumn("v", values, 2) IS Error, table.AddStringColumn("v_model", models) IS Error, table.SetNA(3, "v") IS Error
    RETURN table
END FUNCTION

FUNCTION Show(label AS STRING, near AS Data.DataFrame OR Error) AS VOID
    IF near IS Error THEN
        PRINT label, near.Code, near.Operation, near.Message
        RETURN
    END IF
    PRINT label, near.RowCount()
    FOR row AS INTEGER = 0 TO near.RowCount() - 1
        PRINT "   ", near.GetString(row, "name"), near.GetFloat(row, "score")
    END FOR
END FUNCTION

"#;

#[test]
fn equal_scores_keep_the_order_of_the_rows_and_na_is_left_out() {
    let main = r#"FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = Make()
    LET east AS FLOAT[2] = [3.0, 0.0]
    Show("three", Data.Nearest(table, "v", east, "m", 3))
    Show("one", Data.Nearest(table, "v", east, "m", 1))
    Show("all", Data.Nearest(table, "v", east, "m", 2147483647))
    PRINT table.ColumnCount(), table.RowCount()
    LET empty AS Data.DataFrame OR Error = table.Slice(0, 0, 0, 3)
    IF empty IS Data.DataFrame THEN
        Show("empty", Data.Nearest(empty, "v", east, "m", 3))
    END IF
END FUNCTION
"#;
    DATA.assert_three_way_parity(
        "nearest-order",
        &format!("{TABLE}{main}"),
        "FALSE FALSE FALSE FALSE\n\
         three 3\n    east 1.0\n    far east 1.0\n    north 0.0\n\
         one 1\n    east 1.0\n\
         all 4\n    east 1.0\n    far east 1.0\n    north 0.0\n    west -1.0\n\
         3 5\n\
         empty 0\n",
    );
}

#[test]
fn a_search_outside_the_contract_is_an_error() {
    let main = r#"FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = Make()
    LET east AS FLOAT[2] = [3.0, 0.0]
    LET long AS FLOAT[3] = [3.0, 0.0, 0.0]
    LET zero AS FLOAT[2] = [0.0, 0.0]
    LET notNumber AS FLOAT[2] = [NAN, 0.0]
    LET infinite AS FLOAT[2] = [1.0, INF]
    Show("limit", Data.Nearest(table, "v", east, "m", 0))
    Show("limit", Data.Nearest(table, "v", east, "m", -1))
    Show("size", Data.Nearest(table, "v", long, "m", 1))
    Show("zero", Data.Nearest(table, "v", zero, "m", 1))
    Show("nan", Data.Nearest(table, "v", notNumber, "m", 1))
    Show("inf", Data.Nearest(table, "v", infinite, "m", 1))
    Show("column", Data.Nearest(table, "w", east, "m", 1))
    Show("not vectors", Data.Nearest(table, "name", east, "m", 1))
    Show("model", Data.Nearest(table, "v", east, "other", 1))
    PRINT table.SetNA(2, "v_model") IS Error
    Show("no model", Data.Nearest(table, "v", east, "m", 1))
    PRINT table.SetLabel("v_model", "score") IS Error
    Show("no column", Data.Nearest(table, "v", east, "m", 1))
    LET scored AS Data.DataFrame OR Error = Data.Nearest(Make(), "v", east, "m", 2)
    IF scored IS Data.DataFrame THEN
        Show("score", Data.Nearest(scored, "v", east, "m", 1))
    END IF
    LET zeros AS Data.DataFrame = NEW Data.DataFrame()
    LET models AS STRING[1] = ["m"]
    PRINT zeros.AddVectorColumn("v", zero, 2) IS Error, zeros.AddStringColumn("v_model", models) IS Error
    Show("zero row", Data.Nearest(zeros, "v", east, "m", 1))
END FUNCTION
"#;
    let made = "FALSE FALSE FALSE FALSE\n";
    DATA.assert_three_way_parity(
        "nearest-errors",
        &format!("{TABLE}{main}"),
        &format!(
            "{made}\
             limit 1 BNData.Nearest cannot give 0 rows\n\
             limit 1 BNData.Nearest cannot give -1 rows\n\
             size 1 BNData.Nearest the query has 3 values and the vectors of the column have 2\n\
             zero 1 BNData.Nearest the query has no direction\n\
             nan 1 BNData.Nearest the query has no direction\n\
             inf 1 BNData.Nearest the query has no direction\n\
             column 2 BNData.Nearest column \"w\" not found\n\
             not vectors 3 BNData.Nearest column \"name\" does not hold vectors\n\
             model 1 BNData.Nearest the vector of row 0 is not of the model \"other\"\n\
             FALSE\n\
             no model 1 BNData.Nearest the vector of row 2 is not of the model \"m\"\n\
             FALSE\n\
             no column 2 BNData.Nearest column \"v_model\" not found\n\
             {made}\
             score 1 BNData.Nearest duplicate column name \"score\"\n\
             FALSE FALSE\n\
             zero row 1 BNData.Nearest the vector of row 0 of column \"v\" is zero\n"
        ),
    );
}
