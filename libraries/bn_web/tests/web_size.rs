// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-SIZE-1 (B1) acceptance tests: `BNWeb.Client` enforces `maximum` during
//! streaming reads (known `Content-Length` and chunked unknown length), rejects
//! overflow with `Web.BODY_TOO_LARGE` without unbounded allocation, and reports
//! negotiated HTTP version and non-negative timings across all three modes.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test serves scripted HTTP/1.1 responses on ephemeral loopback ports"
)]

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::thread;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn spawn_size_test_server(expected_requests: usize) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    let port = listener.local_addr().expect("local_addr").port();
    let handle = thread::spawn(move || {
        for _ in 0..expected_requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let target = req
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let response: &[u8] = match target {
                "/exact-cl" => {
                    b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\n0123456789abcdef"
                }
                "/over-cl" => {
                    // Advertises 17 bytes (> 16); client must reject on header before reading.
                    b"HTTP/1.1 200 OK\r\nContent-Length: 17\r\nConnection: close\r\n\r\n0123456789abcdefX"
                }
                "/exact-chunked" => {
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n8\r\n01234567\r\n8\r\n89abcdef\r\n0\r\n\r\n"
                }
                "/over-chunked" => {
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n8\r\n01234567\r\n9\r\n89abcdefX\r\n0\r\n\r\n"
                }
                _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            };
            drop(stream.write_all(response));
            drop(stream.flush());
        }
    });
    (port, handle)
}

#[test]
fn bn_web_client_enforces_response_size_during_reads_in_all_three_modes() {
    // 4 requests per execution mode * 3 modes (bni, static bnc, dynamic bnc) = 12 requests.
    let (port, server) = spawn_size_test_server(12);
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()

    LET r1 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/exact-cl", 16)
    IF r1 IS Error THEN
        PRINT "r1_err"
        STOP 1
    END IF
    LET b1 AS STRING OR Error = r1.BodyText(16)
    IF b1 IS Error THEN
        PRINT "b1_err"
        STOP 1
    END IF
    PRINT r1.Status(), r1.HttpVersion(), b1
    IF r1.TotalMs() >= 0 AND r1.ConnectMs() >= 0 THEN
        PRINT "timings_ok"
    END IF

    LET r2 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/over-cl", 16)
    IF r2 IS Error THEN
        PRINT "over_cl_code", r2.Code
    ELSE
        PRINT "over_cl_unexpected_ok"
    END IF

    LET r3 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/exact-chunked", 16)
    IF r3 IS Error THEN
        PRINT "r3_err"
        STOP 1
    END IF
    LET b3 AS STRING OR Error = r3.BodyText(16)
    IF b3 IS Error THEN
        PRINT "b3_err"
        STOP 1
    END IF
    PRINT r3.Status(), b3

    LET r4 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/over-chunked", 16)
    IF r4 IS Error THEN
        PRINT "over_chunked_code", r4.Code
    ELSE
        PRINT "over_chunked_unexpected_ok"
    END IF
END FUNCTION
"#
    );

    let label = "web-size-bounds";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "200 HTTP/1.1 0123456789abcdef\ntimings_ok\nover_cl_code 19\n200 0123456789abcdef\nover_chunked_code 19\n",
    );
    server.join().expect("server thread");
}
