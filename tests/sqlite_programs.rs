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
