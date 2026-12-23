// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-OPTIONS-1 (B3) acceptance tests: `Client.UseCookies`, `Client.UseRetry`,
//! `Client.UseAddresses`, `Client.UseProxy`, `Client.UseTLS`, `Client.NewUnverified`,
//! `TLSClientConfig`, `Proxy`, and `RetryPolicy` across `bni`, static `bnc`, and
//! `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test serves scripted HTTP/1.1 responses on ephemeral loopback ports"
)]

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn spawn_options_server(expected_connections: usize) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind options server");
    let port = listener.local_addr().expect("addr").port();
    let retry_hits = Arc::new(AtomicUsize::new(0));
    let handle = thread::spawn(move || {
        for _ in 0..expected_connections {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            let target = first.split_whitespace().nth(1).unwrap_or("/");
            if target == "/flaky" {
                let hit = retry_hits.fetch_add(1, Ordering::AcqRel);
                if hit.is_multiple_of(2) {
                    // Drop connection on first attempt of each mode so UseRetry must retry.
                    drop(stream);
                    continue;
                }
                drop(stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nretry-good",
                ));
            } else if target == "/login" {
                drop(stream.write_all(
                    b"HTTP/1.1 200 OK\r\nSet-Cookie: sid=tok42; Path=/\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                ));
            } else if target == "/me" {
                let cookie = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("cookie:"))
                    .and_then(|l| l.split_once(':'))
                    .map_or("none", |(_, v)| v.trim());
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cookie}",
                    cookie.len()
                );
                drop(stream.write_all(resp.as_bytes()));
            } else if target.starts_with("http://") {
                // HTTP proxy request arrives with absolute-form URI.
                let body = format!("proxied:{target}");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                drop(stream.write_all(resp.as_bytes()));
            } else {
                drop(stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nv4",
                ));
            }
            drop(stream.flush());
        }
    });
    (port, handle)
}

#[allow(
    clippy::too_many_lines,
    reason = "integration test embeds a BN program covering all Use* options"
)]
#[test]
fn bn_web_client_options_work_in_all_three_modes() {
    // Per mode: /login (1), /me (1), /flaky drop+ok (2), /v4 (1), proxy (1) = 6 * 3 = 18.
    let (port, server) = spawn_options_server(18);
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()
    LET jar AS Web.CookieJar = NEW Web.CookieJar()
    IF client.UseCookies(jar) IS Error THEN
        PRINT "use_cookies_err"
        STOP 1
    END IF

    LET r1 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/login", 1024)
    IF r1 IS Error THEN
        PRINT "login_err"
        STOP 1
    END IF
    LET r2 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/me", 1024)
    IF r2 IS Error THEN
        PRINT "me_err"
        STOP 1
    END IF
    LET meBody AS STRING OR Error = r2.BodyText(1024)
    IF meBody IS Error THEN
        PRINT "me_body_err"
        STOP 1
    END IF
    LET jarVal AS STRING OR Error = jar.Get("sid", "127.0.0.1", "/")
    IF jarVal IS Error THEN
        PRINT "jar_err"
        STOP 1
    END IF
    PRINT "cookie", meBody, jarVal

    LET retry AS Web.RetryPolicy OR Error = Web.RetryPolicy.OnTransport(3, 5)
    IF retry IS Error THEN
        PRINT "retry_ctor_err"
        STOP 1
    END IF
    IF client.UseRetry(retry) IS Error THEN
        PRINT "use_retry_err"
        STOP 1
    END IF
    LET rFlaky AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/flaky", 1024)
    IF rFlaky IS Error THEN
        PRINT "flaky_err"
        STOP 1
    END IF
    LET flakyBody AS STRING OR Error = rFlaky.BodyText(1024)
    IF flakyBody IS Error THEN
        PRINT "flaky_body_err"
        STOP 1
    END IF
    PRINT "flaky", flakyBody

    IF client.UseAddresses(99) IS Error THEN
        PRINT "bad_family_rejected"
    END IF
    IF client.UseAddresses(Web.ADDRESS_IPV4) IS Error THEN
        PRINT "use_v4_err"
        STOP 1
    END IF
    LET rV4 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/v4", 1024)
    IF rV4 IS Error THEN
        PRINT "v4_err"
        STOP 1
    END IF
    LET v4Body AS STRING OR Error = rV4.BodyText(1024)
    IF v4Body IS Error THEN
        PRINT "v4_body_err"
        STOP 1
    END IF
    PRINT "v4", v4Body

    LET tlsCfg AS Web.TLSClientConfig OR Error = Web.TLSClientConfig.SystemTrust()
    IF tlsCfg IS Error THEN
        PRINT "tls_err"
        STOP 1
    END IF
    IF tlsCfg.WithPin(Crypto.FromText("short")) IS Error THEN
        PRINT "bad_pin_rejected"
    END IF
    LET goodPin AS Crypto.Bytes = Crypto.Hash(Crypto.FromText("pin"))
    LET pinned AS Web.TLSClientConfig OR Error = tlsCfg.WithPin(goodPin)
    IF pinned IS Error THEN
        PRINT "good_pin_err"
        STOP 1
    END IF
    IF client.UseTLS(pinned) IS Error THEN
        PRINT "use_tls_err"
        STOP 1
    END IF

    LET proxy AS Web.Proxy OR Error = Web.Proxy.Http("http://127.0.0.1:{port}")
    IF proxy IS Error THEN
        PRINT "proxy_ctor_err"
        STOP 1
    END IF
    IF client.UseProxy(proxy) IS Error THEN
        PRINT "use_proxy_err"
        STOP 1
    END IF
    LET rProxy AS Web.ClientReply OR Error = client.Get("http://example.invalid/via-proxy", 1024)
    IF rProxy IS Error THEN
        PRINT "proxy_req_err"
        STOP 1
    END IF
    LET proxyBody AS STRING OR Error = rProxy.BodyText(1024)
    IF proxyBody IS Error THEN
        PRINT "proxy_body_err"
        STOP 1
    END IF
    PRINT "proxy", proxyBody
END FUNCTION
"#
    );

    let label = "web-client-options";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "cookie sid=tok42 tok42\nflaky retry-good\nbad_family_rejected\nv4 v4\nbad_pin_rejected\nproxy proxied:http://example.invalid/via-proxy\n",
    );
    server.join().expect("options server");
}
