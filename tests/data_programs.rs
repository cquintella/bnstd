#![allow(dead_code, unreachable_pub)]

#[path = "web_support/ledger.rs"]
mod data_ledger;
#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/mod.rs"]
mod support;

#[path = "data_programs/compiler_parity.rs"]
mod compiler_parity;
#[path = "data_programs/execute.rs"]
mod execute;
#[path = "data_programs/library_handle_release.rs"]
mod library_handle_release;
#[path = "data_programs/parity.rs"]
mod parity;

#[test]
fn migrated_tests_match_the_ledger() {
    data_ledger::check("data_programs");
}
