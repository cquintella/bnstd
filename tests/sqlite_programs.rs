#![allow(dead_code, unreachable_pub)]

#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/ledger.rs"]
mod sqlite_ledger;
#[path = "web_support/mod.rs"]
mod support;

#[path = "sqlite_programs/execute.rs"]
mod execute;
#[path = "sqlite_programs/parity.rs"]
mod parity;
#[path = "sqlite_programs/semantic.rs"]
mod semantic;

#[test]
fn migrated_tests_match_the_ledger() {
    sqlite_ledger::check("sqlite_programs");
}

#[test]
fn bnsqlite_works_without_bndata_import() {
    let ok_path = support::workspace_root().join("tests/modules/bnsqlite-companion/main.bn");
    let ok_out = support::bni()
        .args(["run", ok_path.to_str().expect("path")])
        .output()
        .expect("run bni");
    assert!(
        ok_out.status.success(),
        "expected success, got: {}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
}
