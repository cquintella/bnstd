// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bnweb.md`, "Client and security policy": the access record of a client
//! carries the duration and the response headers without the sensitive ones;
//! the record of a server carries the duration and the `X-Request-ID` its
//! response names.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::panic,
    reason = "integration test serves one hostile response per mode on an ephemeral loopback port"
)]

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;

use bn_provider_test::{Provider, ScratchDir};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);
const MODES: [&str; 3] = ["bni", "static bnc", "dynamic bnc"];

/// Every header below the first two carries a value the log must not hold.
const RESPONSE: &str = "HTTP/1.1 200 OK\r\n\
    Content-Type: text/plain\r\n\
    X-Quote: a\"b]c\r\n\
    Set-Cookie: sid=leaked\r\n\
    X-Auth-Token: leaked\r\n\
    X-Api-Key: leaked\r\n\
    WWW-Authenticate: Basic realm=\"leaked\"\r\n\
    Location: http://user:leaked@example.com/?token=leaked\r\n\
    Link: </next?code=leaked>; rel=next\r\n\
    Content-Length: 2\r\n\
    Connection: close\r\n\r\nok";

fn program(remote_port: u16, server_port: u16) -> String {
    format!(
        r#"IMPORT BNWeb AS Web
IMPORT BNLog AS Log
IMPORT HOST.Net AS Net

FUNCTION Hello(req AS Web.Request, resp AS Web.Response) AS VOID
    LET sent AS VOID OR Error = resp.Write("hi")
    IF sent IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Logger(name AS STRING) AS Log.Logger
    LET made AS Log.Logger = Log.Logger.ToPipe(name, "host", Log.FORMAT_SYSLOG, Log.PIPE_STDOUT)
    LET options AS VOID OR Error = made.SetSyslogOptions(1, 32473, FALSE)
    IF options IS Error THEN
        PRINT options.Message
    END IF
    RETURN made
END FUNCTION

FUNCTION Fetch(client AS Web.Client, url AS STRING) AS VOID
    LET reply AS Web.ClientReply OR Error = client.Get(url, 4096)
    IF reply IS Error THEN
        PRINT "get failed:", reply.Message
        RETURN
    END IF
    LET id AS STRING OR Error = reply.Header("X-Request-ID")
    IF id IS STRING THEN
        PRINT "id", id
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        STOP 1
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {server_port})
    IF ep IS Error THEN
        STOP 1
    END IF
    LET srv AS Web.Server OR Error = Web.Server.New(Logger("server"))
    LET client AS Web.Client OR Error = Web.Client.New(Logger("client"))
    IF srv IS Error OR client IS Error THEN
        STOP 1
    END IF
    IF srv.Route("GET", "/hello", Hello) IS Error OR srv.Start(ep) IS Error THEN
        STOP 1
    END IF
    Fetch(client, "http://127.0.0.1:{remote_port}/item?token=leaked")
    Fetch(client, "http://127.0.0.1:{server_port}/hello?token=leaked")
    IF client.Close() IS Error OR srv.Close(2000) IS Error THEN
        PRINT "close failed"
    END IF
END FUNCTION
"#
    )
}

/// The one record of `application` for `path`.
fn record<'a>(mode: &str, stdout: &'a str, application: &str, path: &str) -> &'a str {
    let found = stdout
        .lines()
        .filter(|line| {
            line.contains(&format!(" host {application} - - "))
                && line.contains(&format!("\"GET {path} HTTP/1.1\" 200 2"))
        })
        .collect::<Vec<_>>();
    let [line] = found.as_slice() else {
        panic!("{mode}: one {application} record for {path} expected:\n{stdout}");
    };
    line
}

/// The value of a parameter that needs no escape.
fn parameter<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.split_once(&format!(" {name}=\""))?.1;
    Some(rest.split_once('"')?.0)
}

fn assert_duration(mode: &str, line: &str) {
    let duration = parameter(line, "duration_ms").and_then(|text| text.parse::<u32>().ok());
    assert!(
        duration.is_some_and(|ms| (1..60_000).contains(&ms)),
        "{mode}: {line}"
    );
}

#[test]
fn access_records_carry_duration_request_id_and_safe_headers() {
    let label = "web-log-fields";
    let dir = ScratchDir::new(label);
    let remote = TcpListener::bind("127.0.0.1:0").expect("bind the remote server");
    let remote_port = remote.local_addr().expect("remote address").port();
    let server_port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free port")
        .port();
    std::thread::spawn(move || {
        for stream in remote.incoming() {
            let mut stream = stream.expect("accept");
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).expect("read the request");
            stream.write_all(RESPONSE.as_bytes()).expect("respond");
        }
    });

    let source = dir.join("main.bn");
    fs::write(&source, program(remote_port, server_port)).expect("write main.bn");
    let (bni, fixed, dynamic) = WEB.run_three_modes_in(&dir, label, &source);
    for (mode, output) in MODES.into_iter().zip([bni, fixed, dynamic]) {
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{mode}: {stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let client = record(mode, &stdout, "client", "/item");
        assert_duration(mode, client);
        assert!(
            client.contains(r#" header="content-type: text/plain" header="x-quote: a\"b\]c""#),
            "{mode}: {client}"
        );
        assert!(!stdout.contains("leaked"), "{mode}: {stdout}");

        let server = record(mode, &stdout, "server", "/hello");
        assert_duration(mode, server);
        let id = stdout
            .lines()
            .find_map(|line| line.strip_prefix("id "))
            .unwrap_or_else(|| panic!("{mode}: the response names no request:\n{stdout}"));
        assert_eq!(
            parameter(server, "request_id"),
            Some(id),
            "{mode}: {server}"
        );
        assert_eq!(parameter(server, "header"), None, "{mode}: {server}");
    }
}
