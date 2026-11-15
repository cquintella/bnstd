#![allow(dead_code, unreachable_pub)]

#[path = "web_support/ledger.rs"]
mod crypto_ledger;
#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/mod.rs"]
mod support;

#[path = "crypto_programs/crypto_handle_release.rs"]
mod crypto_handle_release;
#[path = "crypto_programs/crypto_limits.rs"]
mod crypto_limits;
#[path = "crypto_programs/crypto_tour.rs"]
mod crypto_tour;
#[path = "crypto_programs/parity.rs"]
mod parity;

#[test]
fn migrated_tests_match_the_ledger() {
    crypto_ledger::check("crypto_programs");
}
