#[path = "web_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::process::Command;

fn run(source: &str, _input: &str) -> Result<(i32, String), Box<dyn std::error::Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = support::TestDir::new("imported-class")?;
    let path = dir.join("main.bn");
    std::fs::write(&path, source)?;
    let output = Command::new(env!("CARGO_BIN_EXE_bni-stdlib"))
        .env("BN_HOME", root)
        .arg("run")
        .arg(&path)
        .output()?;
    drop(dir);
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok((
        output.status.code().unwrap_or(1),
        String::from_utf8(output.stdout)?,
    ))
}

/// `IS` on a class of a BN-written standard module through its alias
/// (`Str.Tokenizer`): the test uses the class identity its objects carry
/// (`TRUE` was impossible before).
#[test]
fn is_names_an_imported_bn_class_through_its_alias() {
    let source = r#"IMPORT BNString AS Str
FUNCTION Start() AS VOID
LET a AS Str.Tokenizer OR NULL = Str.Tokenizer.New("a&b", "&")
LET b AS Str.Tokenizer OR NULL = NULL
PRINT a IS NULL, a IS Str.Tokenizer, b IS NULL, b IS Str.Tokenizer
END FUNCTION
"#;
    let (_, output) = run(source, "").expect("execute IS on an imported BN class");
    assert_eq!(output, "FALSE TRUE TRUE FALSE\n");
}
