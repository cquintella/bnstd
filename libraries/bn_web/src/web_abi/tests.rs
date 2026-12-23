#[cfg(test)]
mod abi_isolation_tests {
    use super::*;

    #[test]
    fn null_context_is_rejected_without_panic() {
        assert_eq!(bn_web_server_create(std::ptr::null()), 0);
        assert_eq!(bn_web_client_create(std::ptr::null()), 0);
        assert_eq!(bn_web_request_create(std::ptr::null()), 0);
        assert_eq!(bn_web_response_create(std::ptr::null()), 0);
        assert_eq!(bn_web_cookie_jar_create(std::ptr::null()), 0);
        assert_eq!(string_text(std::ptr::null(), std::ptr::null()), None);
    }

    #[test]
    fn destructors_ignore_null_and_misaligned_payloads() {
        let unaligned = std::ptr::without_provenance_mut::<c_void>(1);
        for ptr in [std::ptr::null_mut(), unaligned] {
            bn_web_client_destroy(ptr);
            bn_web_client_reply_destroy(ptr);
            bn_web_cookie_jar_destroy(ptr);
            bn_web_fields_destroy(ptr);
            bn_web_form_destroy(ptr);
            bn_web_headers_destroy(ptr);
            bn_web_query_destroy(ptr);
            bn_web_request_destroy(ptr);
            bn_web_response_destroy(ptr);
            bn_web_scraper_destroy(ptr);
            bn_web_server_destroy(ptr);
            bn_web_server_options_destroy(ptr);
            bn_web_session_store_destroy(ptr);
            bn_web_tls_config_destroy(ptr);
            bn_web_header_values_destroy(ptr);
            bn_web_query_values_destroy(ptr);
            bn_web_session_destroy(ptr);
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
}
