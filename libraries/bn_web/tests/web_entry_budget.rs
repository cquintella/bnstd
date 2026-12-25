// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The limits of one input (`bnweb.md`, "Input limits"), each at its bound and
//! one past it, in the three execution modes.

#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "integration test runs real BN programs against loopback servers"
)]

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

const ITEMS: usize = 1_000;
const LEVELS: usize = 128;
const BODY: usize = 8 * 1024 * 1024;
const IN_FLIGHT: usize = 128 * 1024 * 1024;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    listener.local_addr().expect("local address").port()
}

fn assert_program(label: &str, program: &str, expected: &str) {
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
fn a_document_nests_to_its_bound_and_no_further() {
    let nested = |levels: usize| "<div>".repeat(levels) + "text" + &"</div>".repeat(levels);
    // None of these adds a level.
    let flat = [
        "<li>",
        "<br>",
        "<path d='>'/>",
        "<!-- <div> -->",
        "<script>'<div>'</script>",
    ]
    .map(|element| element.repeat(LEVELS + 1))
    .concat();
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Show(html AS STRING) AS VOID
    LET page AS Web.Scraper OR Error = Web.Scraper.Parse(html)
    IF page IS Error THEN
        PRINT page.Code = Web.LIMIT
    ELSE
        PRINT "parsed"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    Show("{}")
    Show("{}")
    Show("{}")
    Show("{}")
    LET late AS Web.Scraper = NEW Web.Scraper("{}")
    LET found AS STRING OR Error = late.Text("div")
    IF found IS Error THEN
        PRINT found.Code = Web.LIMIT
    END IF
END FUNCTION
"#,
        nested(LEVELS),
        nested(LEVELS + 1),
        flat,
        nested(LEVELS).repeat(2),
        nested(LEVELS + 1),
    );
    assert_program(
        "web-budget-nesting",
        &program,
        "parsed\nTRUE\nparsed\nparsed\nTRUE\n",
    );
}

#[test]
fn a_list_a_program_builds_takes_its_bound_and_no_more() {
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Show(last AS VOID OR Error, past AS VOID OR Error) AS VOID
    IF past IS Error THEN
        PRINT last IS Error, past.Code = Web.LIMIT
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET query AS Web.Query = NEW Web.Query()
    LET fields AS Web.Fields = NEW Web.Fields()
    LET form AS Web.Form = NEW Web.Form()
    LET failed AS INTEGER = 0
    FOR i = 1 TO {}
        IF query.Add("a", "1") IS Error OR fields.Add("a", "1") IS Error OR form.AddField("a", "1") IS Error THEN
            failed = failed + 1
        END IF
    END FOR
    PRINT failed
    Show(query.Add("a", "1"), query.Add("a", "1"))
    Show(fields.Add("a", "1"), fields.Add("a", "1"))
    Show(form.AddFile("f", "none.txt", "text/plain"), form.AddField("a", "1"))
    Show(fields.Add("a", "1"), form.AddFile("f", "none.txt", "text/plain"))
END FUNCTION
"#,
        ITEMS - 1
    );
    assert_program(
        "web-budget-lists",
        &program,
        "0\nFALSE TRUE\nFALSE TRUE\nFALSE TRUE\nTRUE TRUE\n",
    );
}

#[test]
fn a_request_holds_its_bound_of_parameters_and_cookies() {
    let port = free_port();
    let query = |count: usize| vec!["a=1"; count].join("&");
    let cookies = |count: usize| vec!["a=1"; count].join("; ");
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Read(req AS Web.Request, resp AS Web.Response) AS VOID
    LET told AS STRING = ""
    LET values AS Web.QueryValues OR Error = req.Query("a")
    IF values IS Error THEN
        IF values.Code = Web.LIMIT THEN
            told = "query past"
        END IF
    ELSE
        told = "query " + STR(values.Count())
    END IF
    LET cookie AS STRING OR Error = req.Cookie("a")
    IF cookie IS Error THEN
        IF cookie.Code = Web.LIMIT THEN
            told = told + ", cookies past"
        END IF
    ELSE
        told = told + ", cookie " + cookie
    END IF
    IF resp.Write(told) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Ask(port AS UINT16, query AS STRING, cookies AS STRING) AS VOID
    LET headers AS Web.Headers = NEW Web.Headers()
    IF headers.Add("Cookie", cookies) IS Error THEN
        RETURN
    END IF
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.GetWithHeaders("http://127.0.0.1:" + STR(port) + "/?" + query, headers, 100)
    IF reply IS Error THEN
        PRINT reply.Message
        RETURN
    END IF
    LET body AS STRING OR Error = reply.BodyText(100)
    IF body IS Error THEN
        PRINT body.Message
    ELSE
        PRINT reply.Status(), body
    END IF
END FUNCTION

FUNCTION Serve(port AS UINT16, sessions AS BOOLEAN) AS VOID
    LET server AS Web.Server = NEW Web.Server()
    IF sessions THEN
        PRINT server.UseSessions(4, 60000) IS Error
    END IF
    PRINT server.Route("GET", "/", Read) IS Error
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, port)
    IF place IS Error THEN
        RETURN
    END IF
    PRINT server.Start(place) IS Error
    IF NOT sessions THEN
        Ask(port, "{}", "{}")
    END IF
    Ask(port, "{}", "{}")
    PRINT server.Stop(1000) IS Error
END FUNCTION

FUNCTION Start() AS VOID
    Serve({port}, FALSE)
    Serve({port}, TRUE)
END FUNCTION
"#,
        query(ITEMS),
        cookies(ITEMS),
        query(ITEMS + 1),
        cookies(ITEMS + 1),
    );
    assert_program(
        "web-budget-request",
        &program,
        "FALSE\nFALSE\n200 query 1000, cookie 1\n200 query past, cookies past\nFALSE\n\
         FALSE\nFALSE\nFALSE\n431 the request holds too many cookies\nFALSE\n",
    );
}

/// The status of a `POST /` with a body of `size` bytes.
fn post(port: u16, size: usize) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .write_all(&request(size, size))
        .expect("send a whole request");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("read the reply");
    reply.split(' ').nth(1).unwrap_or("none").to_owned()
}

/// A `POST /` that announces `announced` bytes and carries `sent` of them.
fn request(announced: usize, sent: usize) -> Vec<u8> {
    let mut bytes = format!(
        "POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {announced}\r\n\r\n"
    )
    .into_bytes();
    bytes.resize(bytes.len() + sent, b'x');
    bytes
}

/// Asks until the answer is `status`: the server reads what others sent in its
/// own time.
fn post_until(port: u16, size: usize, status: &str) -> String {
    let mut last = String::new();
    for _ in 0..200 {
        last = post(port, size);
        if last == status {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    last
}

/// A request the server at `port` keeps waiting for: its body lacks one byte.
fn hold(port: u16) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .write_all(&request(BODY, BODY - 1))
        .expect("send a body but its last byte");
    stream
}

/// Whether the server still waits for the body of `held`: an answer or an end
/// means that it refused it.
fn waits(held: &TcpStream) -> bool {
    held.set_nonblocking(true).expect("do not wait");
    held.peek(&mut [0])
        .is_err_and(|error| error.kind() == ErrorKind::WouldBlock)
}

/// Fills the server at `port` up to one byte for each body held, then asks at
/// the bound and one byte past it, and again once the bodies are gone.
fn fill(port: u16) -> String {
    let holders = IN_FLIGHT / BODY;
    let mut held: Vec<TcpStream> = (0..holders).map(|_| hold(port)).collect();
    // Asked while a body is still being read, the server gives the last bytes to
    // the question and refuses the body: that one is sent again.
    let mut past = String::new();
    for _ in 0..200 {
        past = post(port, holders + 1);
        let refused: Vec<usize> = (0..holders).filter(|&at| !waits(&held[at])).collect();
        if past == "503" && refused.is_empty() {
            break;
        }
        for at in refused {
            held[at] = hold(port);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let bound = post(port, holders);
    drop(held);
    let after = post_until(port, holders + 1, "200");
    format!("{past} {bound} {after}")
}

/// Each run of the program asks this server, which then fills the program's.
fn serve_filler(listener: &TcpListener, port: u16) {
    for stream in listener.incoming() {
        let mut stream = stream.expect("accept");
        let mut head = [0_u8; 1024];
        let _ = stream.read(&mut head).expect("read the request");
        let told = fill(port);
        let reply = format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{told}",
            told.len()
        );
        stream.write_all(reply.as_bytes()).expect("answer");
    }
}

#[test]
fn a_server_holds_its_bound_of_request_bodies() {
    let port = free_port();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let filler = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || serve_filler(&listener, port));
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Take(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.Write(req.Method()) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
    PRINT server.Route("POST", "/", Take) IS Error
    LET options AS Web.ServerOptions = NEW Web.ServerOptions(128, 128, 128, 32, 65536, 100, 8192, {BODY}, 5000, 5000, 30000, 60000, 120000, 5000, 1000, 1000, 1000, FALSE)
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {port})
    IF place IS Error THEN
        RETURN
    END IF
    PRINT server.StartWithOptions(place, options) IS Error
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{filler}/", 100)
    IF reply IS Error THEN
        PRINT reply.Message
    ELSE
        LET body AS STRING OR Error = reply.BodyText(100)
        IF NOT (body IS Error) THEN
            PRINT body
        END IF
    END IF
    PRINT server.Stop(5000) IS Error
END FUNCTION
"#
    );
    assert_program(
        "web-budget-bodies",
        &program,
        "FALSE\nFALSE\n503 200 200\nFALSE\n",
    );
}
