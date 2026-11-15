#![allow(dead_code, unreachable_pub)]

#[path = "web_support/ledger.rs"]
mod compress_ledger;
#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/mod.rs"]
mod support;

#[path = "compress_programs/compress_module.rs"]
mod compress_module;
#[path = "compress_programs/compress_policy.rs"]
mod compress_policy;

#[test]
fn migrated_tests_match_the_ledger() {
    compress_ledger::check("compress_programs");
}
