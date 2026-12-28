//! Structured previews through the built `bnr` and installed providers.

#[allow(dead_code)]
mod web_support;

use std::{env, fs, path::PathBuf, process::Command, time::Duration};

fn repl(input: &str) -> String {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let core_target = env::var_os("BN_INTERPRETER").map_or_else(
        || workspace.join("../basicnext/target/debug"),
        |path| PathBuf::from(path).with_file_name(""),
    );
    let bnr = core_target.join(format!("bnr{}", env::consts::EXE_SUFFIX));
    let native_root = PathBuf::from(env!("CARGO_BIN_EXE_bni-stdlib")).with_file_name("lib");
    let directory = web_support::TestDir::new("repl-previews").expect("test directory");
    let config = directory.join("host.toml");
    let native_root = serde_json::to_string(&native_root).expect("encode provider path");
    fs::write(
        &config,
        format!("[host.libraries]\nnative_roots = [{native_root}]\n"),
    )
    .expect("write host configuration");
    let output = web_support::run(
        Command::new(bnr)
            .current_dir(directory.path())
            .env("BN_HOST_CONFIG", config)
            .env_remove("BN_LIBRARY_PATH")
            .arg("--module-path")
            .arg(workspace.join("modules/bn"))
            .args(["--no-log", "--color", "never"]),
        Some(input.as_bytes()),
        Duration::from_secs(30),
    )
    .expect("run bnr session");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("preview output is UTF-8")
}

#[test]
fn dataframe_previews_show_typed_cells_and_preserve_union_values() {
    let out = repl(
        r#"IMPORT BNData AS Tabular
LET frame AS Tabular.DataFrame = NEW Tabular.DataFrame()
LET whole AS INTEGER[2] = [7, 9]
LET real AS FLOAT[2] = [2.5, 3.25]
IMPORT BNJson AS J
LET word AS STRING[2] = ["", "fim"]
LET payload AS J.Json OR Error = J.Json.Parse("{\"text\":\"ação\\nsegunda\"}")
IF payload IS J.Json THEN
    LET text AS STRING OR Error = J.Json.GetString(payload, "text")
    IF text IS STRING THEN
        word[0] = text
    END IF
END IF
LET flag AS BOOLEAN[2] = [TRUE, FALSE]
LET wide AS INT64[2] = [5000000000, -7]
frame.AddIntegerColumn("whole", whole)
frame.AddFloatColumn("real", real)
frame.AddStringColumn("word", word)
frame.AddBooleanColumn("flag", flag)
frame.AddInt64Column("wide", wide)
frame.SetNA(1, "whole")
frame
LET maybe AS Tabular.DataFrame OR Error = frame
maybe
"#,
    );
    let rows: Vec<Vec<&str>> = out
        .lines()
        .filter(|line| line.contains(" | "))
        .map(|line| line.split('|').map(str::trim).collect())
        .collect();
    let header = [
        "whole [INTEGER]",
        "real [FLOAT]",
        "word [STRING]",
        "flag [BOOLEAN]",
        "wide [INT64]",
    ];
    let first = ["7", "2.5", r"ação\nsegunda", "TRUE", "5000000000"];
    let second = ["NA", "3.25", "fim", "FALSE", "-7"];
    for expected in [&header, &first, &second] {
        assert_eq!(
            rows.iter()
                .filter(|row| row.as_slice() == expected.as_slice())
                .count(),
            2,
            "{out}"
        );
    }
}

#[test]
fn json_previews_show_indented_output_under_an_alias() {
    let out = repl(
        r#"IMPORT BNJson AS Document
LET maybe AS Document.Json OR Error = Document.Json.Parse("{\"a\":1}")
maybe
LET doc AS Document.Json = Document.Json.Object()
Document.Json.SetInteger(doc, "a", 1)
doc
Document.Json.Parse("{")
"#,
    );
    assert_eq!(out.matches("{\n  \"a\": 1\n}").count(), 2, "{out}");
    assert!(out.lines().any(|line| line.contains("Error")), "{out}");
}

#[test]
fn dataframe_previews_show_vector_columns_and_na() {
    let out = repl(
        r#"IMPORT BNData AS Tabular
LET frame AS Tabular.DataFrame = NEW Tabular.DataFrame()
LET emb AS FLOAT[8] = [1.0, 2.5, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
LET xy AS FLOAT[4] = [1.5, -2.0, 0.0, 3.0]
frame.AddVectorColumn("emb", emb, 4)
frame.AddVectorColumn("xy", xy, 2)
frame.SetNA(1, "emb")
frame
"#,
    );
    let rows: Vec<Vec<&str>> = out
        .lines()
        .filter(|line| line.contains(" | "))
        .map(|line| line.split('|').map(str::trim).collect())
        .collect();
    assert!(
        rows.iter()
            .any(|row| row.as_slice() == ["emb [VECTOR]", "xy [VECTOR]"]),
        "{out}"
    );
    assert!(
        rows.iter()
            .any(|row| row.as_slice() == ["[1.0, 2.5, 3.0, ...]", "[1.5, -2.0]"]),
        "{out}"
    );
    assert!(
        rows.iter()
            .any(|row| row.as_slice() == ["NA", "[0.0, 3.0]"]),
        "{out}"
    );
}

#[test]
fn program_dataframe_keeps_its_object_preview() {
    let out = repl(
        r#"IMPORT BNData AS Tabular
CLASS DataFrame
    PUBLIC FUNCTION CONSTRUCTOR()
    END FUNCTION
END CLASS
NEW DataFrame()
"#,
    );
    assert!(out.contains("DataFrame (instance #"), "{out}");
    assert!(!out.contains("rows ×"), "{out}");
}
