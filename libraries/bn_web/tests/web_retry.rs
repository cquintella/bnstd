// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `RetryPolicy.OnTransport` repeats only what is safe to repeat (`bnweb.md`,
//! "Client transfer, verbs, and reply data"): the test counts the requests
//! that reach a server which reads each one and hangs up.

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against a loopback server"
)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);
/// `bni`, static `bnc` and `bnc --dynamic-libraries`.
const MODES: usize = 3;
const ATTEMPTS: usize = 3;

type Hits = Arc<Mutex<BTreeMap<String, usize>>>;

/// Reads each request, counts it by method and closes without an answer.
fn serve_silence() -> (u16, Hits) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    let hits = Hits::default();
    let counted = Arc::clone(&hits);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accept");
            let mut head = Vec::new();
            let mut byte = [0_u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).expect("read") == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).expect("an ASCII request");
            let method = head.split(' ').next().expect("a method").to_owned();
            *counted
                .lock()
                .expect("the counts")
                .entry(method)
                .or_default() += 1;
        }
    });
    (port, hits)
}

fn run(label: &str, program: &str, expected: &str) {
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        expected,
    );
}

#[test]
fn only_an_idempotent_request_is_sent_again() {
    let (port, hits) = serve_silence();
    run(
        "web-retry-methods",
        &format!(
            r#"IMPORT BNWeb AS Web

FUNCTION Say(name AS STRING, reply AS Web.ClientReply OR Error) AS VOID
    IF reply IS Error THEN
        PRINT name, reply.Code = Web.HTTP_FAILED
    ELSE
        PRINT name, "answered"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET url AS STRING = "http://127.0.0.1:{port}/"
    LET client AS Web.Client = NEW Web.Client()
    LET retry AS Web.RetryPolicy OR Error = Web.RetryPolicy.OnTransport({ATTEMPTS}, 1)
    IF retry IS Error THEN
        PRINT retry.Message
        RETURN
    END IF
    PRINT client.UseRetry(retry) IS Error
    Say("get", client.Get(url, 100))
    Say("head", client.Head(url, 100))
    Say("options", client.Options(url, 100))
    Say("put", client.Put(url, "x", "text/plain", 100))
    Say("delete", client.Delete(url, 100))
    Say("post", client.Post(url, "x", "text/plain", 100))
    Say("patch", client.Patch(url, "x", "text/plain", 100))
END FUNCTION
"#
        ),
        "FALSE\nget TRUE\nhead TRUE\noptions TRUE\nput TRUE\ndelete TRUE\npost TRUE\npatch TRUE\n",
    );
    let expected: BTreeMap<String, usize> = [
        ("GET", ATTEMPTS),
        ("HEAD", ATTEMPTS),
        ("OPTIONS", ATTEMPTS),
        ("PUT", ATTEMPTS),
        ("DELETE", ATTEMPTS),
        ("POST", 1),
        ("PATCH", 1),
    ]
    .into_iter()
    .map(|(method, attempts)| (method.to_owned(), attempts * MODES))
    .collect();
    assert_eq!(*hits.lock().expect("the counts"), expected);
}

#[test]
fn a_policy_has_one_to_eight_attempts() {
    run(
        "web-retry-bounds",
        r#"IMPORT BNWeb AS Web

FUNCTION Try(attempts AS INTEGER) AS VOID
    LET retry AS Web.RetryPolicy OR Error = Web.RetryPolicy.OnTransport(attempts, 1)
    IF retry IS Error THEN
        PRINT attempts, retry.Code = Web.INVALID_ARGUMENT, retry.Message
    ELSE
        PRINT attempts, "accepted"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    Try(0)
    Try(1)
    Try(8)
    Try(9)
END FUNCTION
"#,
        "0 TRUE retry attempts must be 1..=8 and delayMs 0..=60000\n1 accepted\n8 accepted\n\
         9 TRUE retry attempts must be 1..=8 and delayMs 0..=60000\n",
    );
}
