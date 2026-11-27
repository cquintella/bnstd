#[path = "web_programs/https_trust_roots.rs"]
mod https_trust_roots;
#[path = "web_programs/net_quota.rs"]
mod net_quota;
#[path = "web_programs/out_slot_loop.rs"]
mod out_slot_loop;
#[path = "web_programs/parity.rs"]
mod parity;
#[path = "web_support/mod.rs"]
#[allow(dead_code)]
mod support;
#[path = "web_programs/web_client_tour.rs"]
mod web_client_tour;
#[path = "web_programs/web_cookie_set_errors.rs"]
mod web_cookie_set_errors;
#[path = "web_programs/web_crypto_bytes.rs"]
mod web_crypto_bytes;
#[path = "web_programs/web_default_cookie_policy.rs"]
mod web_default_cookie_policy;
#[path = "web_programs/web_duplicate_header.rs"]
mod web_duplicate_header;
#[path = "web_programs/web_egress_policy_bounds.rs"]
mod web_egress_policy_bounds;
#[path = "web_programs/web_error_fields.rs"]
mod web_error_fields;
#[path = "web_support/ledger.rs"]
mod web_ledger;
#[path = "web_programs/web_narrowed_handles.rs"]
mod web_narrowed_handles;
#[path = "web_programs/web_peer_address_binding.rs"]
mod web_peer_address_binding;
#[path = "web_programs/web_refused_connection.rs"]
mod web_refused_connection;
#[path = "web_programs/web_server_members.rs"]
mod web_server_members;
#[path = "web_programs/web_server_options.rs"]
mod web_server_options;
#[path = "web_programs/web_static_policy.rs"]
mod web_static_policy;
#[path = "web_programs/web_string_results.rs"]
mod web_string_results;

#[test]
fn migrated_tests_match_the_ledger() {
    web_ledger::check("web_programs");
}
