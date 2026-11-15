#![allow(dead_code, unreachable_pub)]

#[path = "web_support/ledger.rs"]
mod json_ledger;
#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/mod.rs"]
mod support;

#[path = "json_programs/parity.rs"]
mod parity;

#[test]
fn migrated_tests_match_the_ledger() {
    json_ledger::check("json_programs");
}
