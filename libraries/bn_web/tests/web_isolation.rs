// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bnweb.md`, "Parallel handlers and server sessions", and `0.7.md`,
//! "Isolation and conformance": a handler runs in a copy of the program of
//! its own, so what one request leaves in a `STATIC` field is never read by
//! another, nor by the program that serves it.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration tests run BN servers on ephemeral loopback ports"
)]

use std::fs;
use std::net::TcpListener;
#[cfg(target_os = "macos")]
use std::process::Command;

#[cfg(target_os = "macos")]
use bn_provider_test::compile_bnc_static;
use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    listener.local_addr().expect("local_addr").port()
}

/// State of every shape a `STATIC` field can have; `/login` fills it and
/// `/who` answers what it finds.
const STATE: &str = r#"IMPORT BNWeb AS Web

CLASS Box
    PUBLIC text AS STRING
    PUBLIC FUNCTION CONSTRUCTOR(text AS STRING)
        SELF.text = text
    END FUNCTION
END CLASS

CLASS State
    PUBLIC STATIC user AS STRING = "nobody"
    PUBLIC STATIC visits AS INTEGER = 0
    PUBLIC STATIC marks AS INTEGER[3] = [0, 0, 0]
    PUBLIC STATIC box AS Box OR NULL = NULL
END CLASS

FUNCTION Login(req AS Web.Request, resp AS Web.Response) AS VOID
    State.user = "carlos" + req.Target()
    State.visits = State.visits + 1
    State.marks[1] = 7
    State.box = NEW Box("secret" + req.Target())
    IF resp.Write("in") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Seen() AS STRING
    LET held AS STRING = "empty"
    LET box AS Box OR NULL = State.box
    IF box IS Box THEN
        held = box.text
    END IF
    RETURN State.user + " " + STR(State.visits) + " " + STR(State.marks[1]) + " " + held
END FUNCTION

FUNCTION Who(req AS Web.Request, resp AS Web.Response) AS VOID
    LET kept AS Web.Response = resp
    IF kept.Write(Seen()) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Check(what AS STRING, done AS VOID OR Error) AS VOID
    IF done IS Error THEN
        PRINT what, done.Message
        STOP 1
    END IF
END FUNCTION
"#;

fn holds(label: &str, program: &str, expected: &str) {
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        expected,
    );
}

/// A server with `setup` before its start; the client logs in and asks who it
/// is `rounds` times, and prints each answer that is not the initial state.
fn serves_strangers(label: &str, import: &str, setup: &str) {
    let port = free_port();
    let program = format!(
        r#"{import}IMPORT HOST.Net AS Net
{STATE}
FUNCTION Ask(client AS Web.Client, path AS STRING) AS STRING
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}" + path, 4096)
    IF reply IS Error THEN
        RETURN "no reply: " + reply.Message
    END IF
    LET body AS STRING OR Error = reply.BodyText(4096)
    IF body IS Error THEN
        RETURN "no body: " + body.Message
    END IF
    RETURN body
END FUNCTION

FUNCTION Start() AS VOID
    State.user = "owner"
    LET srv AS Web.Server = NEW Web.Server()
{setup}
    Check("login", srv.Route("GET", "/login", Login))
    Check("who", srv.Route("GET", "/who", Who))
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        STOP 1
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {port})
    IF ep IS Error THEN
        STOP 1
    END IF
    Check("start", srv.Start(ep))
    LET client AS Web.Client = NEW Web.Client()
    LET wrong AS INTEGER = 0
    FOR n AS INTEGER = 1 TO 4
        LET entered AS STRING = Ask(client, "/login")
        IF entered <> "in" THEN
            PRINT entered
        END IF
        FOR asked AS INTEGER = 1 TO 2
            LET who AS STRING = Ask(client, "/who")
            IF who <> "nobody 0 0 empty" THEN
                wrong = wrong + 1
                PRINT who
            END IF
        END FOR
    END FOR
    Check("stop", srv.Stop(1000))
    PRINT wrong, Seen()
END FUNCTION
"#
    );
    holds(label, &program, "0 owner 0 0 empty\n");
}

#[test]
fn a_queued_handler_reads_nothing_of_an_earlier_request() {
    serves_strangers(
        "web-isolation-queue",
        "IMPORT BNDispatch AS Dispatch\n",
        r#"    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(2)
    IF queue IS Error THEN
        STOP 1
    END IF
    Check("queue", srv.UseQueue(queue))"#,
    );
}

#[test]
fn a_handler_without_a_queue_reads_nothing_of_an_earlier_request() {
    serves_strangers("web-isolation-serial", "", "");
}

/// `Server.Dispatch` runs the handler in the caller's thread: its copy
/// begins fresh there too, and the caller's own state is what it was.
#[test]
fn a_handler_run_in_process_leaves_the_state_of_its_caller() {
    let (first, second) = (free_port(), free_port());
    let program = format!(
        r#"IMPORT HOST.Net AS Net
{STATE}
FUNCTION Begin(srv AS Web.Server, port AS UINT16) AS VOID
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        STOP 1
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, port)
    IF ep IS Error THEN
        STOP 1
    END IF
    Check("start", srv.Start(ep))
END FUNCTION

FUNCTION Run(srv AS Web.Server) AS VOID
    LET req AS Web.Request = NEW Web.Request()
    LET resp AS Web.Response = NEW Web.Response()
    Check("dispatch", srv.Dispatch(req, resp))
    PRINT Seen()
END FUNCTION

FUNCTION Start() AS VOID
    LET login AS Web.Server = NEW Web.Server()
    LET who AS Web.Server = NEW Web.Server()
    Check("login", login.Route("GET", "/", Login))
    Check("who", who.Route("GET", "/", Who))
    Begin(login, {first})
    Begin(who, {second})
    State.user = "owner"
    State.visits = 40
    State.marks[1] = 5
    State.box = NEW Box("kept")
    Run(login)
    Run(who)
    State.visits = State.visits + 1
    State.marks[1] = State.marks[1] + 1
    PRINT Seen()
    Check("stop", login.Stop(1000))
    Check("stop", who.Stop(1000))
END FUNCTION
"#
    );
    holds(
        "web-isolation-dispatch",
        &program,
        "owner 40 5 kept\nowner 40 5 kept\nowner 41 6 kept\n",
    );
}

/// What a handler leaves in `STATIC` fields is reclaimed with its copy: a
/// server that kept 35 KB a request would end by exhausting the memory. The
/// peak is read from the system's `time -l`, which only macOS has.
#[cfg(target_os = "macos")]
#[test]
fn what_a_handler_leaves_is_reclaimed() {
    const FEW: usize = 500;
    const MANY: usize = 3000;
    const ALLOWED_GROWTH_BYTES: u64 = 8 * 1024 * 1024;

    let program = |requests: usize| {
        format!(
            r#"IMPORT HOST.Net AS Net
{STATE}
FUNCTION Fill(req AS Web.Request, resp AS Web.Response) AS VOID
    LET kept AS Web.Request = req
    LET text AS STRING = kept.Target() + "0123456789"
    FOR n AS INTEGER = 1 TO 10
        text = text + text
    END FOR
    State.user = text
    State.box = NEW Box(text + "!")
END FUNCTION
FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    IF srv.Route("GET", "/", Fill) IS Error THEN
        STOP 1
    END IF
    LET a AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF a IS Error THEN
        STOP 1
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(a, {})
    IF ep IS Error THEN
        STOP 1
    END IF
    LET opts AS Web.ServerOptions OR Error = Web.ServerOptions.New(1, 128, 1, 1, 65536, 100, 8192, 8388608, 5000, 5000, 30000, 60000, 120000, 5000, 10000, 10000, 10000, FALSE)
    IF opts IS Error THEN
        PRINT opts.Message, opts.Cause
        STOP 1
    END IF
    IF srv.StartWithOptions(ep, opts) IS Error THEN
        STOP 1
    END IF
    LET req AS Web.Request = NEW Web.Request()
    LET bad AS INTEGER = 0
    FOR n AS INTEGER = 1 TO {requests}
        LET resp AS Web.Response = NEW Web.Response()
        IF srv.Dispatch(req, resp) IS Error THEN
            bad = bad + 1
        END IF
    END FOR
    PRINT bad
    IF srv.Stop(1000) IS Error THEN
        STOP 1
    END IF
END FUNCTION
"#,
            free_port()
        )
    };
    let [few, many] = [FEW, MANY].map(|requests| {
        let dir = ScratchDir::new("web-isolation-memory");
        let source = dir.join("main.bn");
        fs::write(&source, program(requests)).expect("write main.bn");
        let (_, static_lib) = WEB.ensure_built();
        let artifact = dir.join("main");
        let compiled = compile_bnc_static(
            &source,
            &artifact,
            static_lib.parent().expect("the archive's directory"),
        );
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let output = Command::new("/usr/bin/time")
            .arg("-l")
            .arg(&artifact)
            .output()
            .expect("run /usr/bin/time");
        let report = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{report}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "0\n", "{report}");
        report
            .lines()
            .find(|line| line.contains("maximum resident set size"))
            .and_then(|line| line.split_whitespace().next())
            .and_then(|bytes| bytes.parse::<u64>().ok())
            .expect("time -l reports the peak resident set size")
    });
    assert!(
        many.saturating_sub(few) < ALLOWED_GROWTH_BYTES,
        "{FEW} requests peak at {few} bytes, {MANY} at {many}"
    );
}
