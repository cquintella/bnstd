#![allow(dead_code, unreachable_pub)]

#[path = "web_execute/bn_web.rs"]
mod bn_web;
#[path = "web_execute/support.rs"]
mod support;

#[test]
fn migrated_web_execution_tests_match_the_ledger() {
    use std::{collections::BTreeSet, fs, path::Path, process::Command};
    let ledger = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../basicnext/tests/migration-ledger.csv"),
    )
    .expect("migration ledger");
    let expected: BTreeSet<_> = ledger
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split("\",\"").collect();
            (fields.len() >= 7 && fields[4] == "web_execute").then(|| fields[5].to_owned())
        })
        .collect();
    let output = Command::new(std::env::current_exe().expect("test executable"))
        .args(["--list", "--format", "terse"])
        .output()
        .expect("list tests");
    assert!(output.status.success());
    let observed: BTreeSet<_> = String::from_utf8(output.stdout)
        .expect("UTF-8 test list")
        .lines()
        .filter_map(|line| line.strip_suffix(": test"))
        .filter(|name| name.starts_with("bn_web::"))
        .map(|name| format!("bnstandardlibs::test/web_execute::{name}"))
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(observed, expected, "Web execution test identity drift");
}
