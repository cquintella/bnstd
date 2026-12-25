// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-LIFE-1 (B7) acceptance tests: closed `BNWeb.Client` instances reject
//! subsequent requests with `Web.CLOSED` (5) before opening any connection, and
//! released/invalid `Headers`/`Fields`/`Form`/`Query`/`Bytes` handles fail with
//! `Web.CLOSED` instead of degrading to empty values.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test binds an ephemeral loopback listener to assert zero connections"
)]

use std::fs;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

#[test]
fn bn_web_closed_client_rejects_requests_before_connecting_in_all_three_modes() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    listener
        .set_nonblocking(true)
        .expect("set listener nonblocking");
    let port = listener.local_addr().expect("local_addr").port();
    let accepted = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let accepted_bg = Arc::clone(&accepted);
    let done_bg = Arc::clone(&done);
    let watcher = thread::spawn(move || {
        while !done_bg.load(Ordering::Acquire) {
            if let Ok((_stream, _)) = listener.accept() {
                accepted_bg.fetch_add(1, Ordering::AcqRel);
            }
            thread::sleep(Duration::from_millis(5));
        }
    });

    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()
    IF client.Close() IS Error THEN
        PRINT "close1_err"
        STOP 1
    END IF
    IF client.Close() IS Error THEN
        PRINT "close2_err"
        STOP 1
    END IF

    LET r1 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/should-not-connect", 1024)
    IF r1 IS Error THEN
        PRINT "get_closed", r1.Code
    ELSE
        PRINT "get_unexpected_ok"
    END IF

    LET r2 AS Web.Response OR Error = client.Request("GET", "http://127.0.0.1:{port}/should-not-connect", "")
    IF r2 IS Error THEN
        PRINT "req_closed", r2.Code
    ELSE
        PRINT "req_unexpected_ok"
    END IF
END FUNCTION
"#
    );

    let label = "web-life-closed-client";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "get_closed 5\nreq_closed 5\n",
    );

    done.store(true, Ordering::Release);
    watcher.join().expect("watcher thread");
    assert_eq!(
        accepted.load(Ordering::Acquire),
        0,
        "closed client must not open any TCP connection"
    );
}
