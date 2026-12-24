// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A failure at the `BNWeb` boundary is reported, never answered with a value
//! (`value-memory-abi.md`, section 7), in the three execution modes.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test inspects sources and runs real BN programs"
)]

use std::fs;
use std::path::{Path, PathBuf};

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// The body of `Start` of a program that imports `BNWeb`, and `HOST.Net` when
/// it uses it.
fn assert_program(label: &str, dir: &ScratchDir, body: &str, expected: &str) {
    let imports = if body.contains("Net.") {
        "IMPORT HOST.Net AS Net\n"
    } else {
        ""
    };
    let program =
        format!("IMPORT BNWeb AS Web\n{imports}\nFUNCTION Start() AS VOID\n{body}\nEND FUNCTION\n");
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(label, WEB.run_three_modes_in(dir, label, &source), expected);
}

/// Before the fix a local file it could not take counted as no file, and the
/// download started over on top of it. Port 1 answers nobody: the refusal
/// comes before any connection.
#[test]
fn a_resume_refuses_a_local_file_it_cannot_take() {
    let label = "web-entry-resume";
    let dir = ScratchDir::new(label);
    let local = dir.join("part.bin");
    let content = "0123456789";
    fs::write(&local, content).expect("write the local part");
    let path = local.to_string_lossy().replace('\\', "\\\\");
    let body = format!(
        r#"    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.DownloadResume("http://127.0.0.1:1/x", "{path}", 5)
    IF reply IS Error THEN
        PRINT reply.Code = Web.BODY_TOO_LARGE
    END IF"#
    );
    assert_program(label, &dir, &body, "TRUE\n");
    assert_eq!(fs::read_to_string(&local).expect("read it back"), content);
}

#[test]
fn a_session_store_refuses_an_idle_time_out_of_range() {
    let label = "web-entry-store";
    let dir = ScratchDir::new(label);
    let body = r"    LET times AS INTEGER[3] = [-5, 0, 1800001]
    FOR EACH idle IN times
        LET store AS Web.SessionStore OR Error = Web.SessionStore.New(10, idle)
        IF store IS Error THEN
            PRINT store.Code = Web.INVALID_ARGUMENT
        ELSE
            PRINT idle
        END IF
    END FOR";
    assert_program(label, &dir, body, "TRUE\nTRUE\nTRUE\n");
}

/// A constructor has no `OR Error`: the first member that uses the object
/// reports what the constructor was given.
#[test]
fn an_object_made_from_unusable_input_reports_it_at_its_first_use() {
    let label = "web-entry-late";
    let dir = ScratchDir::new(label);
    let body = r#"    LET client AS Web.Client = NEW Web.Client()
    PRINT client.UseProxy(NEW Web.Proxy("no proxy")) IS Error
    LET page AS Web.Scraper = NEW Web.Scraper("<script>x</script>")
    PRINT page.Text("p") IS Error
    LET store AS Web.SessionStore = NEW Web.SessionStore(0, 1000)
    LET made AS STRING OR Error = store.Create("value")
    LET changed AS VOID OR Error = store.Set("id", "value")
    IF made IS Error AND changed IS Error THEN
        PRINT made.Code = Web.INVALID_ARGUMENT, changed.Code = Web.INVALID_ARGUMENT
    END IF
    LET session AS Web.Session = NEW Web.Session()
    LET id AS STRING OR Error = session.Id()
    IF id IS Error THEN
        PRINT id.Code = Web.UNAVAILABLE
    END IF
    LET kept AS STRING OR Error = session.Get("key")
    IF kept IS Error THEN
        PRINT kept.Code = Web.UNAVAILABLE
    END IF
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, 0)
    IF place IS Error THEN
        RETURN
    END IF
    LET server AS Web.Server = NEW Web.Server()
    PRINT server.StartTLS(place, NEW Web.TLSConfig("no certificate", "no key")) IS Error"#;
    assert_program(
        label,
        &dir,
        body,
        "TRUE\nTRUE\nTRUE TRUE\nTRUE\nTRUE\nTRUE\n",
    );
}

/// What answers a missing value at the boundary. Each use says why the value
/// is no hidden failure, in a comment right above its statement.
const DEFAULTS: [&str; 7] = [
    ".unwrap_or(0)",
    ".unwrap_or(false)",
    ".unwrap_or(true)",
    ".unwrap_or_default()",
    ".map_or(0,",
    ".map_or(false,",
    ".ok()",
];
/// How far above a use its reason may stand.
const REASON_LINES: usize = 6;

fn sources(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read the sources") {
        let path = entry.expect("read an entry").path();
        if path.is_dir() {
            sources(&path, files);
        } else if path.file_name().is_some_and(|name| name != "tests.rs") {
            files.push(path);
        }
    }
}

/// The lines of `text` that answer a missing value without a reason.
fn unexplained(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let is_comment = |line: &&str| line.trim_start().starts_with("//");
    (0..lines.len())
        .filter(|&at| !is_comment(&lines[at]))
        .filter(|&at| DEFAULTS.iter().any(|default| lines[at].contains(default)))
        .filter(|&at| {
            !lines[at.saturating_sub(REASON_LINES)..at]
                .iter()
                .any(&is_comment)
        })
        .map(|at| at + 1)
        .collect()
}

#[test]
fn every_default_at_the_boundary_says_why() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/web_abi");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(!files.is_empty(), "no source was read");
    let mut found = Vec::new();
    for path in files {
        let text = fs::read_to_string(&path).expect("read a source");
        let lines = unexplained(&text);
        found.extend(
            lines
                .iter()
                .map(|line| format!("{}:{line}", path.display())),
        );
    }
    assert!(found.is_empty(), "defaults without a reason: {found:#?}");
    assert_eq!(unexplained("let a = b.unwrap_or(0);\n"), [1]);
}

#[test]
fn a_session_of_a_request_answers_its_identifier() {
    let label = "web-entry-session";
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free loopback port")
        .port();
    let dir = ScratchDir::new(label);
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Show(req AS Web.Request, resp AS Web.Response) AS VOID
    LET session AS Web.Session OR Error = req.Session()
    IF session IS Error THEN
        RETURN
    END IF
    LET first AS STRING OR Error = session.Id()
    LET again AS STRING OR Error = session.Id()
    IF first IS Error OR again IS Error THEN
        RETURN
    END IF
    IF first <> "" AND first = again THEN
        IF resp.Write("one identifier") IS Error THEN
            RETURN
        END IF
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
    PRINT server.UseSessions(4, 60000) IS Error
    PRINT server.Route("GET", "/", Show) IS Error
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {port})
    IF place IS Error THEN
        RETURN
    END IF
    PRINT server.Start(place) IS Error
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/", 100)
    IF NOT (reply IS Error) THEN
        LET body AS STRING OR Error = reply.BodyText(100)
        IF NOT (body IS Error) THEN
            PRINT body
        END IF
    END IF
    PRINT server.Stop(1000) IS Error
END FUNCTION
"#
    );
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "FALSE\nFALSE\nFALSE\none identifier\nFALSE\n",
    );
}
