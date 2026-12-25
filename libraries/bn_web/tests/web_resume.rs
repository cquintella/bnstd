// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Client.DownloadResume` joins a reply to the local file only when the reply
//! is the part that follows it; anything else is an `Error` that leaves the
//! file as it was (`bnweb.md`, "Client transfer, verbs, and reply data").

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against a loopback server"
)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);
/// The file at the server; the local file holds its first eight bytes.
const WHOLE: &str = "ABCDEFGHIJKL";
const LOCAL: &str = "ABCDEFGH";

/// Answers `/<case>` with the status, the `Content-Range` and the body of the
/// case.
fn serve(cases: &'static [(&'static str, u16, &'static str, &'static str)]) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accept");
            let mut head = Vec::new();
            let mut byte = [0_u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).expect("read") == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).expect("an ASCII request");
            assert!(head.to_lowercase().contains("range: bytes=8-"), "{head}");
            let target = head.split(' ').nth(1).expect("a target");
            let (_, status, range, body) = cases
                .iter()
                .find(|(name, ..)| target.strip_prefix('/') == Some(name))
                .expect("a known case");
            let range = if range.is_empty() {
                String::new()
            } else {
                format!("Content-Range: {range}\r\n")
            };
            write!(
                stream,
                "HTTP/1.1 {status} Answer\r\n{range}Content-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("answer");
        }
    });
    port
}

/// Resumes each case onto its own copy of `LOCAL`, in the three modes.
/// `expected` gives the line of the program and the file left behind.
fn resume(label: &str, port: u16, maximum: usize, cases: &[(&str, &str, &str)]) {
    let dir = ScratchDir::new(label);
    let mut calls = String::new();
    let mut lines = String::new();
    for (name, line, _) in cases {
        calls.push_str("    Resume(\"");
        calls.push_str(name);
        calls.push_str("\")\n");
        lines.push_str(name);
        lines.push(' ');
        lines.push_str(line);
        lines.push('\n');
    }
    fs::write(dir.join("seed"), LOCAL).expect("write the seed");
    for (name, ..) in cases {
        fs::write(dir.join(name), "").expect("write the local file");
    }
    let source = dir.join("main.bn");
    fs::write(
        &source,
        format!(
            r#"IMPORT BNWeb AS Web
IMPORT HOST.FileSystem AS FS

FUNCTION Seed(path AS STRING) AS VOID OR Error
    LET gone AS VOID OR Error = FS.DeleteFile(path)
    IF gone IS Error THEN
        RETURN gone
    END IF
    RETURN FS.Copy("seed", path)
END FUNCTION

FUNCTION Resume(name AS STRING) AS VOID
    IF Seed(name) IS Error THEN
        PRINT name, "not seeded"
        RETURN
    END IF
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.DownloadResume("http://127.0.0.1:{port}/" + name, name, {maximum})
    IF reply IS Error THEN
        PRINT name, reply.Code = Web.HTTP_FAILED, reply.Code = Web.BODY_TOO_LARGE
    ELSE
        PRINT name, "saved"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
{calls}END FUNCTION
"#
        ),
    )
    .expect("write main.bn");
    assert_outputs(label, WEB.run_three_modes_in(&dir, label, &source), &lines);
    for (name, _, left) in cases {
        let found = fs::read_to_string(dir.join(name)).expect("the local file");
        assert_eq!(&found, left, "{name}");
    }
}

#[test]
fn the_part_that_follows_is_joined_and_a_whole_file_replaces() {
    let port = serve(&[
        ("next", 206, "bytes 8-11/12", "IJKL"),
        ("unknown-total", 206, "bytes 8-11/*", "IJKL"),
        ("whole", 200, "", WHOLE),
    ]);
    resume(
        "web-resume-joined",
        port,
        100,
        &[
            ("next", "saved", WHOLE),
            ("unknown-total", "saved", WHOLE),
            ("whole", "saved", WHOLE),
        ],
    );
}

#[test]
fn any_other_part_is_refused_and_the_file_stays() {
    let port = serve(&[
        ("start", 206, "bytes 0-3/12", "ABCD"),
        ("later", 206, "bytes 9-11/12", "JKL"),
        ("absent", 206, "", "IJKL"),
        ("length", 206, "bytes 8-11/12", "IJ"),
        ("short", 206, "bytes 8-9/12", "IJ"),
        ("beyond", 206, "bytes 8-11/10", "IJKL"),
        ("unit", 206, "lines 8-11/12", "IJKL"),
        ("sign", 206, "bytes +8-11/12", "IJKL"),
        ("huge", 206, "bytes 8-99999999999999999999/12", "IJKL"),
    ]);
    let refused = "TRUE FALSE";
    resume(
        "web-resume-refused",
        port,
        100,
        &[
            ("start", refused, LOCAL),
            ("later", refused, LOCAL),
            ("absent", refused, LOCAL),
            ("length", refused, LOCAL),
            ("short", refused, LOCAL),
            ("beyond", refused, LOCAL),
            ("unit", refused, LOCAL),
            ("sign", refused, LOCAL),
            ("huge", refused, LOCAL),
        ],
    );
}

#[test]
fn a_file_over_the_maximum_stays() {
    let port = serve(&[("whole", 200, "", "new")]);
    resume(
        "web-resume-maximum",
        port,
        LOCAL.len() - 1,
        &[("whole", "FALSE TRUE", LOCAL)],
    );
}
