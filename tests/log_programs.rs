#![allow(dead_code, unreachable_pub)]

#[path = "web_support/ledger.rs"]
mod log_ledger;
#[path = "web_support/mod.rs"]
mod support;

#[path = "log_programs/compiler_parity.rs"]
mod compiler_parity;
#[path = "log_programs/parity.rs"]
mod parity;

#[test]
fn migrated_tests_match_the_ledger() {
    log_ledger::check("log_programs");
}
