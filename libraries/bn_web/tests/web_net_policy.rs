// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `host.net.mode = "deny"` reaches BNWeb: a client opens no connection and a
//! server does not start, in the three modes.

#![allow(clippy::expect_used, reason = "integration test")]

use std::fs;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

const PROGRAM: &str = r#"IMPORT BNWeb AS Web

FUNCTION Report(name AS STRING, failure AS Error) AS VOID
    PRINT name, failure.Code = Web.UNAVAILABLE, failure.Message
END FUNCTION

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()
    LET url AS STRING = "http://127.0.0.1:{port}/"
    LET got AS Web.ClientReply OR Error = client.Get(url, 100)
    IF got IS Error THEN
        Report("get", got)
    END IF
    LET asked AS Web.Response OR Error = client.Request("GET", url, "")
    IF asked IS Error THEN
        Report("request", asked)
    END IF
    LET saved AS Web.ClientReply OR Error = client.Download(url, "saved.txt", 100)
    IF saved IS Error THEN
        Report("download", saved)
    END IF
END FUNCTION
"#;

#[test]
fn a_denied_network_keeps_the_client_from_connecting() {
    let label = "web-net-denied";
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port().to_string();
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&connections);
    // Each connection closes at once, so a client that connects does not wait.
    std::thread::spawn(move || {
        for _connection in listener.incoming() {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, PROGRAM.replace("{port}", &port)).expect("write the program");
    let outputs =
        WEB.run_three_modes_with_config(&dir, label, &source, "[host.net]\nmode = \"deny\"");
    let text = "TRUE the HOST.Net policy does not let the program use the network";
    assert_outputs(
        label,
        outputs,
        &format!("get {text}\nrequest {text}\ndownload {text}\n"),
    );
    assert_eq!(connections.load(Ordering::SeqCst), 0, "nothing connected");
}
