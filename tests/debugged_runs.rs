// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The code of the program that a library runs, under the debugger: a task of
//! a queue, the filters and handlers of a server (basicnext
//! `language/0.7/ide-tooling.md`, "Threads").

#![allow(
    dead_code,
    unreachable_pub,
    clippy::expect_used,
    clippy::panic,
    clippy::let_underscore_must_use,
    reason = "integration tests and the helpers they share"
)]

use bn_provider_test::loopback::free_port;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

#[path = "../../basicnext/crates/bn_dap/tests/support/dap_client.rs"]
mod dap_client;
#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/mod.rs"]
mod support;

use dap_client::{Client, TestDirectory};

const QUEUE: &str = r"IMPORT BNDispatch AS Dispatch
FUNCTION Work(n AS INTEGER) AS INTEGER
    RETURN n * 2
END FUNCTION
FUNCTION Start() AS VOID
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF queue IS Dispatch.Queue THEN
        LET ticket AS Dispatch.Ticket OR Error = queue.Async(Work, 21)
        IF ticket IS Dispatch.Ticket THEN
            LET twice AS INTEGER OR Error = AWAIT(ticket, 60000)
            PRINT twice
        END IF
    END IF
END FUNCTION
";

const SERVER: &str = r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net
FUNCTION Mark(request AS Web.Request, response AS Web.Response) AS VOID
    response.Write("filtered ")
END FUNCTION
FUNCTION Answer(request AS Web.Request, response AS Web.Response) AS VOID
    response.Write("answered")
END FUNCTION
FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
    server.AddFilter(Mark)
    server.Route("GET", "/", Answer)
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        STOP 1
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, @PORT@)
    IF place IS Error THEN
        STOP 1
    END IF
    IF server.Start(place) IS Error THEN
        STOP 1
    END IF
    PRINT "ready"
    WHILE TRUE
    END WHILE
END FUNCTION
"#;

/// A `bni dap` process that ends with the test.
struct Adapter(Child);

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Launches `source` with a breakpoint at each of `lines`.
fn launched(source: &str, lines: &[u64]) -> (Client, Adapter, TestDirectory) {
    let directory = TestDirectory::new("debugged-runs");
    let program = directory.write("main.bn", source);
    let mut process = support::bni()
        .arg("dap")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start bni dap");
    let mut client = Client::of_process(&mut process);
    client.launch(&program, false, &[(&program, lines)]);
    (client, Adapter(process), directory)
}

/// Waits for the program to stop at `line` of `function`, in a thread of its
/// own that `threads` lists, and resumes it.
fn passes(client: &mut Client, function: &str, line: u64) {
    let stop = client.event("stopped");
    assert_eq!(stop["body"]["reason"], "breakpoint", "{stop}");
    let thread = stop["body"]["threadId"].as_u64().expect("a number");
    let threads = client.request("threads", &json!({}));
    let listed = threads["body"]["threads"].as_array().expect("a list");
    let named = json!({"id": thread, "name": format!("{function} #{thread}")});
    assert!(listed.contains(&named), "{named} in {threads}");
    let stack = client.request("stackTrace", &json!({"threadId": thread}));
    let frame = &stack["body"]["stackFrames"][0];
    assert_eq!(frame["name"], function, "{stack}");
    assert_eq!(frame["line"], line, "{stack}");
    client.request("continue", &json!({"threadId": thread}));
}

#[test]
fn a_breakpoint_stops_in_a_task_of_a_queue() {
    let (mut client, _adapter, _directory) = launched(QUEUE, &[3]);
    passes(&mut client, "Work", 3);
    let output = client.event("output");
    assert_eq!(output["body"]["output"], "42\n", "{output}");
    client.event("terminated");
}

#[test]
fn a_breakpoint_stops_in_a_filter_and_in_a_handler() {
    let port = free_port();
    let source = SERVER.replace("@PORT@", &port.to_string());
    let (mut client, _adapter, _directory) = launched(&source, &[4, 7]);
    client.event("output");
    let request = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("send");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("an answer");
        answer
    });
    passes(&mut client, "Mark", 4);
    passes(&mut client, "Answer", 7);
    let answer = request.join().expect("the request");
    assert!(answer.ends_with("filtered answered"), "{answer}");
}

/// `Start` waits in the library for a task that never ends.
#[test]
fn a_call_to_a_library_that_has_not_ended_shows_where() {
    const WAIT: u64 = 12;
    let source = QUEUE
        .replace("    RETURN n * 2\n", "    WHILE TRUE\n    END WHILE\n    RETURN n\n")
        .replace(
            "            LET twice AS INTEGER OR Error = AWAIT(ticket, 60000)\n            PRINT twice\n",
            "            LET ended AS VOID OR Error = ticket.Wait(60000)\n",
        );
    let (mut client, _adapter, _directory) = launched(&source, &[]);
    let deadline = Instant::now() + Duration::from_secs(20);
    let frame = loop {
        client.request("pause", &json!({"threadId": 1}));
        let stop = client.event("stopped");
        let stack = client.request("stackTrace", &json!({"threadId": 1}));
        let frame = stack["body"]["stackFrames"][0].clone();
        let scopes = client.request("scopes", &json!({"frameId": frame["id"]}));
        let scopes = scopes["body"]["scopes"].as_array().expect("scopes").len();
        // A thread stopped before a statement shows its live objects too.
        if frame["line"] == WAIT && scopes == 1 {
            break frame;
        }
        assert!(Instant::now() < deadline, "{stop} {stack}");
        client.request("continue", &json!({"threadId": 1}));
    };
    let asked = json!({"expression": "queue", "frameId": frame["id"]});
    let reason = client.refused("evaluate", &asked);
    assert!(reason.contains("waits"), "{reason}");
}
