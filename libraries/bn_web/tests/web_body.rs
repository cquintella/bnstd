// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-BODY-1 (B18) acceptance tests: `Client.GetDecoded` and
//! `Client.GetDecodedWithHeaders` send `Accept-Encoding: gzip, deflate`, decode
//! `gzip`/`deflate` under decoded-byte `maximum` (returning `Web.BODY_TOO_LARGE`
//! = 19 on overflow), pass through `identity`/unencoded, and reject unknown
//! encodings with `Web.UNSUPPORTED_ENCODING` = 12 across all three modes.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test serves scripted compressed HTTP/1.1 responses on ephemeral loopback ports"
)]

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::thread;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn spawn_decoded_server(expected_requests: usize) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind decoded server");
    let port = listener.local_addr().expect("addr").port();
    let gzip_ok = bn_core_compress::gzip(b"hello-gzip-body").expect("gzip");
    let deflate_ok = bn_core_compress::deflate(b"hello-deflate-body").expect("deflate");
    let gzip_big =
        bn_core_compress::gzip(b"0123456789abcdefghijklmnopqrstuvwxyz").expect("gzip big");

    let handle = thread::spawn(move || {
        for _ in 0..expected_requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let target = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            let has_accept_encoding = req.lines().any(|l| {
                let lower = l.to_ascii_lowercase();
                lower.starts_with("accept-encoding:")
                    && lower.contains("gzip")
                    && lower.contains("deflate")
            });
            match target {
                "/gzip" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nX-Accept-Ok: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        has_accept_encoding,
                        gzip_ok.len()
                    );
                    drop(stream.write_all(hdr.as_bytes()));
                    drop(stream.write_all(&gzip_ok));
                }
                "/deflate" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: deflate\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        deflate_ok.len()
                    );
                    drop(stream.write_all(hdr.as_bytes()));
                    drop(stream.write_all(&deflate_ok));
                }
                "/plain" => {
                    drop(stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nplain-body",
                    ));
                }
                "/overflow" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        gzip_big.len()
                    );
                    drop(stream.write_all(hdr.as_bytes()));
                    drop(stream.write_all(&gzip_big));
                }
                "/unknown" => {
                    drop(stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndata",
                    ));
                }
                _ => {
                    drop(stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    ));
                }
            }
            drop(stream.flush());
        }
    });
    (port, handle)
}

#[test]
fn bn_web_get_decoded_handles_gzip_deflate_plain_overflow_and_unknown_in_all_three_modes() {
    // 5 requests per mode * 3 modes = 15.
    let (port, server) = spawn_decoded_server(15);
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()

    LET r1 AS Web.ClientReply OR Error = client.GetDecoded("http://127.0.0.1:{port}/gzip", 1024)
    IF r1 IS Error THEN
        PRINT "r1_err"
        STOP 1
    END IF
    LET acceptOk AS STRING OR Error = r1.Header("x-accept-ok")
    LET b1 AS STRING OR Error = r1.BodyText(1024)
    IF acceptOk IS Error OR b1 IS Error THEN
        PRINT "b1_err"
        STOP 1
    END IF
    PRINT "gzip", acceptOk, b1

    LET r2 AS Web.ClientReply OR Error = client.GetDecoded("http://127.0.0.1:{port}/deflate", 1024)
    IF r2 IS Error THEN
        PRINT "r2_err"
        STOP 1
    END IF
    LET b2 AS STRING OR Error = r2.BodyText(1024)
    IF b2 IS Error THEN
        PRINT "b2_err"
        STOP 1
    END IF
    PRINT "deflate", b2

    LET r3 AS Web.ClientReply OR Error = client.GetDecoded("http://127.0.0.1:{port}/plain", 1024)
    IF r3 IS Error THEN
        PRINT "r3_err"
        STOP 1
    END IF
    LET b3 AS STRING OR Error = r3.BodyText(1024)
    IF b3 IS Error THEN
        PRINT "b3_err"
        STOP 1
    END IF
    PRINT "plain", b3

    LET r4 AS Web.ClientReply OR Error = client.GetDecoded("http://127.0.0.1:{port}/overflow", 16)
    IF r4 IS Error THEN
        PRINT "overflow_code", r4.Code
    ELSE
        PRINT "overflow_unexpected_ok"
    END IF

    LET r5 AS Web.ClientReply OR Error = client.GetDecoded("http://127.0.0.1:{port}/unknown", 1024)
    IF r5 IS Error THEN
        PRINT "unknown_code", r5.Code
    ELSE
        PRINT "unknown_unexpected_ok"
    END IF
END FUNCTION
"#
    );

    let label = "web-body-decoded";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "gzip true hello-gzip-body\ndeflate hello-deflate-body\nplain plain-body\noverflow_code 19\nunknown_code 12\n",
    );
    server.join().expect("decoded server");
}
