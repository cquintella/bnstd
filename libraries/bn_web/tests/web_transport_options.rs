// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Every constructor of `BNWeb.Proxy` and `BNWeb.TLSClientConfig` carries a
//! transfer that succeeds (`bnweb.md`, "Client transfer, verbs, and reply
//! data"): none is an option that can only fail.

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against loopback servers"
)]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// SHA-256 of the public key of `server.pem`, by `openssl x509 -pubkey | openssl
/// pkey -pubin -outform DER | openssl dgst -sha256`.
const KEY_DIGEST: &str = "a1f2e05a05cb90edd09f33158f81375a6c0382ada4d9c50ee266072cae56a732";
/// `openssl base64` of `ana:s3nha`.
const CREDENTIALS: &str = "basic yw5honmzbmhh";
/// The port a tunnel asks for; nothing is there, so only the proxy answers.
const UNUSED_PORT: u16 = 1;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/tls")
        .join(name)
}

/// Reads up to the empty line that ends the head, in lower case.
fn head_of(stream: &mut impl Read) -> String {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|count| count == 1) {
        head.push(byte[0]);
    }
    String::from_utf8(head)
        .expect("an ASCII request")
        .to_lowercase()
}

fn header<'a>(head: &'a str, name: &str) -> &'a str {
    head.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
        .unwrap_or("none")
}

/// Answers with the target, the host and the proxy credentials it was sent.
fn answer(stream: &mut impl Write, who: &str, head: &str) {
    let target = head.split(' ').nth(1).unwrap_or("none");
    let body = format!(
        "{who} {target} {}",
        header(head, "proxy-authorization").replace(CREDENTIALS, "credentials")
    );
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("answer");
}

fn listen(serve: impl Fn(TcpStream) + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    let serve = Arc::new(serve);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (stream, serve) = (stream.expect("accept"), Arc::clone(&serve));
            std::thread::spawn(move || serve(stream));
        }
    });
    port
}

/// An HTTPS origin with the certificate of `server.pem`.
fn origin() -> u16 {
    let chain = CertificateDer::pem_file_iter(fixture("server.pem"))
        .expect("the certificate file")
        .collect::<Result<Vec<_>, _>>()
        .expect("certificates");
    let key = PrivateKeyDer::from_pem_file(fixture("server-key.pem")).expect("key");
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .expect("server configuration"),
    );
    listen(move |stream| {
        let connection = rustls::ServerConnection::new(Arc::clone(&config)).expect("connection");
        let mut tls = rustls::StreamOwned::new(connection, stream);
        let head = head_of(&mut tls);
        if !head.is_empty() {
            answer(&mut tls, "origin", &head);
            tls.conn.send_close_notify();
            tls.flush().expect("end the answer");
        }
    })
}

/// A proxy that answers a plain request itself and takes every tunnel to
/// `origin`, except one without credentials to the host `127.0.0.1`.
fn proxy(origin: u16) -> u16 {
    listen(move |mut stream| {
        let head = head_of(&mut stream);
        if !head.starts_with("connect ") {
            answer(&mut stream, "proxy", &head);
            return;
        }
        let credentials = header(&head, "proxy-authorization");
        if head.starts_with("connect 127.0.0.1:") && credentials != CREDENTIALS {
            stream
                .write_all(
                    b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
                )
                .expect("refuse");
            return;
        }
        assert_eq!(
            header(&head, "host"),
            head.split(' ').nth(1).expect("a target"),
            "the host of a tunnel is its target"
        );
        let mut upstream = TcpStream::connect(("127.0.0.1", origin)).expect("the origin");
        stream
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .expect("open the tunnel");
        let (mut from, mut to) = (
            stream.try_clone().expect("clone"),
            upstream.try_clone().expect("clone"),
        );
        std::thread::spawn(move || {
            // The client may leave at any time.
            drop(std::io::copy(&mut from, &mut to));
            drop(to.shutdown(std::net::Shutdown::Write));
        });
        drop(std::io::copy(&mut upstream, &mut stream));
        drop(stream.shutdown(std::net::Shutdown::Write));
    })
}

fn run(label: &str, program: &str, expected: &str) {
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    // The extra trust root of a program is beside it (`bnweb.md`, "HTTPS client
    // trust roots").
    fs::copy(fixture("test-ca.pem"), dir.join("bn-cacert.pem")).expect("copy the CA");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        expected,
    );
}

const ASK: &str = r#"
FUNCTION Ask(name AS STRING, client AS Web.Client, url AS STRING) AS VOID
    LET reply AS Web.ClientReply OR Error = client.Get(url, 200)
    IF reply IS Error THEN
        PRINT name, "failed", reply.Code = Web.HTTP_STATUS, reply.Message
        RETURN
    END IF
    LET body AS STRING OR Error = reply.BodyText(200)
    IF body IS Error THEN
        PRINT name, body.Message
    ELSE
        PRINT name, body
    END IF
END FUNCTION
"#;

#[test]
fn every_proxy_carries_plain_and_tls_requests() {
    let proxy = proxy(origin());
    run(
        "web-transport-proxy",
        &format!(
            r#"IMPORT BNWeb AS Web
{ASK}
FUNCTION Through(name AS STRING, proxy AS Web.Proxy OR Error) AS VOID
    IF proxy IS Error THEN
        PRINT name, proxy.Message
        RETURN
    END IF
    LET client AS Web.Client = NEW Web.Client()
    LET used AS VOID OR Error = client.UseProxy(proxy)
    IF used IS Error THEN
        PRINT name, used.Message
        RETURN
    END IF
    Ask(name, client, "http://shop.example/a")
    Ask(name, client, "https://localhost:{UNUSED_PORT}/a")
END FUNCTION

FUNCTION Start() AS VOID
    LET url AS STRING = "http://127.0.0.1:{proxy}"
    Through("new", NEW Web.Proxy(url))
    Through("http", Web.Proxy.Http(url))
    Through("basic", Web.Proxy.HttpBasic(url, "ana", "s3nha"))
END FUNCTION
"#
        ),
        "new proxy http://shop.example/a none\n\
         new origin /a none\n\
         http proxy http://shop.example/a none\n\
         http origin /a none\n\
         basic proxy http://shop.example/a credentials\n\
         basic origin /a none\n",
    );
}

#[test]
fn a_tunnel_the_proxy_refuses_is_the_status_it_gave() {
    let proxy = proxy(origin());
    run(
        "web-transport-refused",
        &format!(
            r#"IMPORT BNWeb AS Web

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()
    LET proxy AS Web.Proxy OR Error = Web.Proxy.Http("http://127.0.0.1:{proxy}")
    IF proxy IS Error THEN
        PRINT proxy.Message
        RETURN
    END IF
    PRINT client.UseProxy(proxy) IS Error
    LET reply AS Web.ClientReply OR Error = client.Get("https://127.0.0.1:{UNUSED_PORT}/", 200)
    IF reply IS Error THEN
        PRINT reply.Code = Web.HTTP_STATUS
    ELSE
        PRINT reply.Status()
    END IF
END FUNCTION
"#
        ),
        "FALSE\nTRUE\n",
    );
}

/// The connection to the proxy is not encrypted, so a URL that says it is would
/// send the credentials in the clear.
#[test]
fn a_proxy_url_that_is_not_http_is_refused() {
    run(
        "web-transport-scheme",
        r#"IMPORT BNWeb AS Web

FUNCTION Refused(proxy AS Web.Proxy OR Error) AS BOOLEAN
    IF proxy IS Error THEN
        RETURN proxy.Code = Web.INVALID_URL
    END IF
    RETURN FALSE
END FUNCTION

FUNCTION Start() AS VOID
    PRINT Refused(Web.Proxy.Http("https://127.0.0.1:1"))
    PRINT Refused(Web.Proxy.HttpBasic("https://127.0.0.1:1", "ana", "s3nha"))
    PRINT Refused(Web.Proxy.Http("socks5://127.0.0.1:1"))
END FUNCTION
"#,
        "TRUE\nTRUE\nTRUE\n",
    );
}

#[test]
fn every_tls_configuration_reaches_an_https_server() {
    let origin = origin();
    run(
        "web-transport-tls",
        &format!(
            r#"IMPORT BNWeb AS Web
IMPORT BNCrypto AS Crypto
{ASK}
FUNCTION With(name AS STRING, config AS Web.TLSClientConfig OR Error) AS VOID
    IF config IS Error THEN
        PRINT name, config.Message
        RETURN
    END IF
    LET client AS Web.Client = NEW Web.Client()
    LET used AS VOID OR Error = client.UseTLS(config)
    IF used IS Error THEN
        PRINT name, used.Message
        RETURN
    END IF
    Ask(name, client, "https://127.0.0.1:{origin}/a")
END FUNCTION

FUNCTION Start() AS VOID
    LET system AS Web.TLSClientConfig OR Error = Web.TLSClientConfig.SystemTrust()
    LET key AS Crypto.Bytes OR Error = Crypto.FromHex("{KEY_DIGEST}")
    IF system IS Error OR key IS Error THEN
        PRINT "no configuration"
        RETURN
    END IF
    With("new", NEW Web.TLSClientConfig())
    With("system", system)
    With("unverified", Web.TLSClientConfig.Unverified())
    With("pin", system.WithPin(key))
    LET other AS Web.TLSClientConfig OR Error = system.WithPin(Crypto.Hash(Crypto.FromText("other")))
    IF other IS Error THEN
        PRINT other.Message
        RETURN
    END IF
    With("added", other.AddPin(key))
END FUNCTION
"#
        ),
        "new origin /a none\nsystem origin /a none\nunverified origin /a none\n\
         pin origin /a none\nadded origin /a none\n",
    );
}
