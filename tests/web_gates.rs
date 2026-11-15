#[path = "web_gates/web_failures.rs"]
mod web_failures;
#[path = "web_support/ledger.rs"]
mod web_ledger;
#[path = "web_gates/web_surface.rs"]
mod web_surface;

#[test]
fn migrated_tests_match_the_ledger() {
    web_ledger::check("web_gates");
}
#[path = "web_gates/binding_table.rs"]
#[allow(dead_code)]
mod binding_table;
#[path = "web_gates/binding_table_descriptor.rs"]
mod binding_table_descriptor;
#[path = "web_gates/shared_logic.rs"]
mod shared_logic;
