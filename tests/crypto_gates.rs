#![allow(dead_code, unreachable_pub)]

#[path = "crypto_gates/crypto_surface.rs"]
mod crypto_surface;

#[path = "web_support/ledger.rs"]
mod crypto_ledger;

#[test]
fn migrated_tests_match_the_ledger() {
    crypto_ledger::check("crypto_gates");
}
