// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Client.Request` goes by the options of its client, as `Client.Get` does,
//! and a pin is the digest of the server's public key (`bnweb.md`, "Client
//! transfer, verbs, and reply data").

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against loopback servers"
)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// SHA-256 of the public key of `server.pem`, by `openssl x509 -pubkey | openssl
/// pkey -pubin -outform DER | openssl dgst -sha256`.
const KEY_DIGEST: &str = "a1f2e05a05cb90edd09f33158f81375a6c0382ada4d9c50ee266072cae56a732";
/// SHA-256 of the whole certificate, by `openssl x509 -outform DER | openssl
/// dgst -sha256`.
const CERTIFICATE_DIGEST: &str = "008bc171330d2097f99b939a69660216079fe82070eff9b796061c46041791c1";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/tls")
        .join(name)
}

/// Presents the same certificate to every client, whatever key it has.
#[derive(Debug)]
struct Presents(Arc<CertifiedKey>);

impl ResolvesServerCert for Presents {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }
}

/// Serves HTTPS with the certificate of `server.pem` and `key`; the port.
fn serve_tls(key: &PrivateKeyDer<'_>) -> u16 {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let chain = CertificateDer::pem_file_iter(fixture("server.pem"))
        .expect("the certificate file")
        .collect::<Result<Vec<_>, _>>()
        .expect("certificates");
    let key = rustls::crypto::ring::sign::any_supported_type(key).expect("a signing key");
    let config = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Presents(Arc::new(CertifiedKey::new(chain, key))))),
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let connection =
                rustls::ServerConnection::new(Arc::clone(&config)).expect("a connection");
            let mut tls = rustls::StreamOwned::new(connection, stream.expect("accept"));
            // A client that refuses the certificate ends the first read.
            if tls.read(&mut [0_u8; 1024]).is_ok_and(|count| count > 0) {
                tls.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                )
                .expect("answer");
                tls.conn.send_close_notify();
                tls.flush().expect("end the answer");
            }
        }
    });
    port
}

/// Answers each request with its target and its `Cookie` header, and sets one.
fn serve_echo() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accept");
            let mut head = Vec::new();
            let mut byte = [0_u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).expect("read") == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).expect("an ASCII request");
            let target = head.split(' ').nth(1).expect("a target");
            let cookie = head.lines().find_map(|line| {
                line.to_lowercase()
                    .strip_prefix("cookie: ")
                    .map(str::to_owned)
            });
            let cookie = cookie.as_deref().unwrap_or("none");
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nSet-Cookie: sid=1; Path=/\r\nX-Echo: {target} {cookie}\r\n\
                 Content-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .expect("answer");
        }
    });
    port
}

fn run(label: &str, program: &str, expected: &str) {
    let dir = ScratchDir::new(label);
    // The extra trust root of a program is beside it (`bnweb.md`, "HTTPS
    // client trust roots").
    fs::copy(fixture("test-ca.pem"), dir.join("bn-cacert.pem")).expect("copy the CA");
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        expected,
    );
}

#[test]
fn request_goes_through_the_proxy_with_the_cookies_of_the_client() {
    let proxy = serve_echo();
    run(
        "web-request-proxy",
        &format!(
            r#"IMPORT BNWeb AS Web

FUNCTION Ask(client AS Web.Client) AS VOID
    LET reply AS Web.Response OR Error = client.Request("GET", "http://shop.example/a", "")
    IF reply IS Error THEN
        PRINT "failed " + reply.Message
        RETURN
    END IF
    LET echo AS STRING OR Error = reply.Header("X-Echo")
    IF echo IS Error THEN
        PRINT "no echo " + echo.Message
    ELSE
        PRINT echo
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()
    LET proxy AS Web.Proxy OR Error = Web.Proxy.Http("http://127.0.0.1:{proxy}")
    IF proxy IS Error THEN
        PRINT proxy.Message
        RETURN
    END IF
    PRINT client.UseProxy(proxy) IS Error
    PRINT client.UseCookies(NEW Web.CookieJar()) IS Error
    Ask(client)
    Ask(client)
END FUNCTION
"#
        ),
        "FALSE\nFALSE\nhttp://shop.example/a none\nhttp://shop.example/a sid=1\n",
    );
}

/// A program that asks `port` with each pin, by `Get` and by `Request`; one
/// line for each says whether it got the page or the code of its error.
fn pin_program(port: u16, trust: &str, pins: &[&str]) -> String {
    let calls: Vec<String> = pins
        .iter()
        .map(|pin| format!("    Ask(\"{pin}\")\n"))
        .collect();
    let calls = calls.concat();
    format!(
        r#"IMPORT BNWeb AS Web
IMPORT BNCrypto AS Crypto

FUNCTION Pinned(pin AS STRING) AS Web.Client OR Error
    LET client AS Web.Client = NEW Web.Client()
    LET digest AS Crypto.Bytes OR Error = Crypto.FromHex(pin)
    IF digest IS Error THEN
        RETURN digest
    END IF
    LET trust AS Web.TLSClientConfig OR Error = Web.TLSClientConfig.{trust}()
    IF trust IS Error THEN
        RETURN trust
    END IF
    LET pinned AS Web.TLSClientConfig OR Error = trust.WithPin(digest)
    IF pinned IS Error THEN
        RETURN pinned
    END IF
    LET used AS VOID OR Error = client.UseTLS(pinned)
    IF used IS Error THEN
        RETURN used
    END IF
    RETURN client
END FUNCTION

FUNCTION Ask(pin AS STRING) AS VOID
    LET client AS Web.Client OR Error = Pinned(pin)
    IF client IS Error THEN
        PRINT "client " + client.Message
        RETURN
    END IF
    LET got AS Web.ClientReply OR Error = client.Get("https://127.0.0.1:{port}/", 100)
    IF got IS Error THEN
        PRINT "get", got.Code = Web.TLS_FAILED
    ELSE
        PRINT "get", got.Status()
    END IF
    LET asked AS Web.Response OR Error = client.Request("GET", "https://127.0.0.1:{port}/", "")
    IF asked IS Error THEN
        PRINT "request", asked.Code = Web.TLS_FAILED
    ELSE
        PRINT "request", asked.Status()
    END IF
END FUNCTION

FUNCTION Start() AS VOID
{calls}END FUNCTION
"#
    )
}

const OTHER_DIGEST: &str = "00000000000000000000000000000000000000000000000000000000000000ff";
const ACCEPTED: &str = "get 200\nrequest 200\n";
const REFUSED: &str = "get TRUE\nrequest TRUE\n";

#[test]
fn a_pin_is_the_digest_of_the_public_key() {
    let key = PrivateKeyDer::from_pem_file(fixture("server-key.pem")).expect("the server's key");
    let port = serve_tls(&key);
    let pins = [KEY_DIGEST, CERTIFICATE_DIGEST, OTHER_DIGEST];
    for (label, trust) in [
        ("web-request-pin", "SystemTrust"),
        ("web-request-pin-only", "Unverified"),
    ] {
        run(
            label,
            &pin_program(port, trust, &pins),
            &format!("{ACCEPTED}{REFUSED}{REFUSED}"),
        );
    }
}

/// A certificate is public: who shows it without its key is not the server.
#[test]
fn a_pinned_certificate_without_its_key_is_refused() {
    let generated = ring::signature::EcdsaKeyPair::generate_pkcs8(
        &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING,
        &ring::rand::SystemRandom::new(),
    )
    .expect("another key");
    let other = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(generated.as_ref()));
    let port = serve_tls(&other);
    run(
        "web-request-stolen",
        &pin_program(port, "Unverified", &[KEY_DIGEST]),
        REFUSED,
    );
}
