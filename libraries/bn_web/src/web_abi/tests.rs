// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The exports refuse a call without a context and an unusable payload.

use std::ffi::c_void;

use super::*;

#[test]
fn null_context_is_rejected_without_panic() {
    let null = std::ptr::null();
    for create in [
        bn_web_server_create,
        bn_web_client_create,
        bn_web_request_create,
        bn_web_response_create,
        bn_web_cookie_jar_create,
    ] {
        let mut handle = u64::MAX;
        assert_ne!(create(null, &raw mut handle), 0);
        assert_eq!(handle, 0);
        assert_ne!(create(null, std::ptr::null_mut()), 0);
    }
}

#[test]
fn destructors_ignore_null_and_misaligned_payloads() {
    let unaligned = std::ptr::without_provenance_mut::<c_void>(1);
    for destroy in [
        bn_web_access_record_destroy,
        bn_web_client_destroy,
        bn_web_client_reply_destroy,
        bn_web_cookie_jar_destroy,
        bn_web_fields_destroy,
        bn_web_form_destroy,
        bn_web_header_values_destroy,
        bn_web_headers_destroy,
        bn_web_proxy_destroy,
        bn_web_query_destroy,
        bn_web_query_values_destroy,
        bn_web_request_destroy,
        bn_web_response_destroy,
        bn_web_retry_policy_destroy,
        bn_web_scraper_destroy,
        bn_web_server_destroy,
        bn_web_server_options_destroy,
        bn_web_session_destroy,
        bn_web_session_store_destroy,
        bn_web_tls_client_config_destroy,
        bn_web_tls_config_destroy,
    ] {
        destroy(std::ptr::null_mut());
        destroy(unaligned);
    }
}

#[test]
fn binding_descriptor_is_version_2_abi_0_without_policy_surface() {
    let descriptor = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../modules/bn/BNWeb.binding"
    ))
    .expect("descriptor");
    assert!(descriptor.contains("binding\t2\n"));
    assert!(descriptor.contains("abi\t0\n"));
    assert!(descriptor.contains("archive\tbn_web\n"));
    assert!(!descriptor.contains("EgressPolicy"));
    assert!(!descriptor.contains("ACL"));
    assert!(!descriptor.contains("bn_rt_web_"));
}
