#[cfg(test)]
mod string_contract_tests {
    /// A NUL-terminated text after 16 bytes that are no STRING header.
    #[repr(C, align(8))]
    struct ForeignText([u8; 32]);

    /// A web argument is a STRING payload; any other pointer is refused,
    /// never guessed to be a C string.
    #[test]
    fn a_web_argument_that_is_not_a_string_is_refused_not_guessed() {
        let mut bytes = [0_u8; 32];
        bytes[..16].fill(0xFE);
        bytes[16..22].copy_from_slice(b"plain\0");
        let foreign = ForeignText(bytes);
        let pointer = foreign.0[16..].as_ptr().cast::<std::ffi::c_char>();
        assert_eq!(super::string_text(pointer), None);
        let real = super::c_string("plain");
        assert_eq!(super::string_text(real).as_deref(), Some("plain"));
    }
}

#[cfg(test)]
mod server_abi_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    extern "C" fn test_route_handler(_req: u64, resp: u64) {
        let msg = c_string("native ok");
        assert_eq!(bn_web_response_write(std::ptr::null(), resp, msg), BN_WEB_OK);
    }

    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("free port");
        listener.local_addr().expect("port").port()
    }

    #[test]
    fn compiled_server_binds_listener_serves_request_and_stops() {
        let handle = bn_web_server_create(std::ptr::null());
        let method = c_string("GET");
        let pattern = c_string("/test");
        assert_eq!(
            bn_web_server_route(std::ptr::null(), handle, method, pattern, test_route_handler),
            BN_WEB_OK
        );
        let port = free_port();
        let addr = c_string("127.0.0.1");
        assert_eq!(
            bn_web_server_start(std::ptr::null(), handle, addr, i32::from(port)),
            BN_WEB_OK
        );

        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .write_all(b"GET /test HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("write request");
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read response");
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.contains("native ok"), "{response}");

        assert_eq!(bn_web_server_stop(std::ptr::null(), handle, 1000), BN_WEB_OK);
        arc_release_handle(std::ptr::null(), handle);
    }

    #[test]
    fn compiled_server_start_with_options_and_start_tls() {
        let handle = bn_web_server_create(std::ptr::null());
        let mut opt_handle = 0u64;
        assert_eq!(
            bn_web_server_options_new(
                std::ptr::null(),
                10,
                64,
                10,
                2,
                8192,
                64,
                4096,
                65536,
                5000,
                5000,
                5000,
                10000,
                30000,
                1000,
                10,
                10,
                100,
                BN_FALSE,
                &raw mut opt_handle,
            ),
            BN_WEB_OK
        );
        let port = free_port();
        let addr = c_string("127.0.0.1");
        assert_eq!(
            bn_web_server_start_with_options(std::ptr::null(), handle, addr, i32::from(port), opt_handle),
            BN_WEB_OK
        );
        assert_eq!(bn_web_server_stop(std::ptr::null(), handle, 1000), BN_WEB_OK);

        let cert_str = include_str!("../../../../tests/fixtures/tls/server.pem");
        let key_str = include_str!("../../../../tests/fixtures/tls/server-key.pem");
        let cert_c = c_string(cert_str);
        let key_c = c_string(key_str);
        let mut tls_handle = 0u64;
        assert_eq!(
            bn_web_tls_from_pem(std::ptr::null(), cert_c, key_c, &raw mut tls_handle),
            BN_WEB_OK
        );

        let tls_server = bn_web_server_create(std::ptr::null());
        let tls_port = free_port();
        let tls_addr = c_string("127.0.0.1");
        assert_eq!(
            bn_web_server_start_tls_with_options(
                std::ptr::null(),
                tls_server,
                tls_addr,
                i32::from(tls_port),
                tls_handle,
                opt_handle
            ),
            BN_WEB_OK
        );
        assert_eq!(bn_web_server_stop(std::ptr::null(), tls_server, 1000), BN_WEB_OK);
        arc_release_handle(std::ptr::null(), handle);
        arc_release_handle(std::ptr::null(), opt_handle);
        arc_release_handle(std::ptr::null(), tls_handle);
        arc_release_handle(std::ptr::null(), tls_server);
    }
}

#[cfg(test)]
mod arc_descriptor_tests {
    use super::*;

    /// Every `handle` record of the shipped descriptor names one ARC destructor.
    #[test]
    fn every_descriptor_handle_names_arc_destructor() {
        let descriptor = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../modules/bn/BNWeb.binding"
        ))
        .expect("descriptor");
        let mut records = 0;
        for line in descriptor.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.first() == Some(&"handle") {
                records += 1;
                assert_eq!(fields.len(), 3, "ARC handle record has 3 fields: {line}");
                assert!(fields[2].ends_with("_destroy"), "{}", fields[2]);
            }
        }
        assert_eq!(records, 19);
    }

    #[test]
    fn server_options_arc_object_resolves_and_releases() {
        let handle = super::sessions_abi::server_options_handle(
            std::ptr::null(),
            crate::web::ServerOptions::default(),
        );
        assert_ne!(handle, 0);
        assert!(
            with_arc::<crate::web::ServerOptions, _>(
                std::ptr::null(),
                handle,
                SERVER_OPTIONS_ARC_CLASS,
                |_| true
            )
            .unwrap_or(false)
        );
        arc_release_handle(std::ptr::null(), handle);
        assert!(with_arc::<crate::web::ServerOptions, _>(
            std::ptr::null(),
            handle,
            SERVER_OPTIONS_ARC_CLASS,
            |_| true
        )
        .is_none());
    }
}
