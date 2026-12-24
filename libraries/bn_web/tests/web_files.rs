// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-FILES-1 (B3) acceptance tests: `Client.PutFile*`, `Client.Download*`,
//! `DownloadReplace*`, `DownloadResume*`, and `DownloadDecoded*` including
//! `ALREADY_EXISTS`, HTTP error cleanup (no partial file left), and `HOST.FileSystem`
//! enforcement across `bni`, static `bnc`, and `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test creates temporary fixtures and runs scripted HTTP/1.1 server"
)]

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::thread;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn escape_bn(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn spawn_files_server(expected_requests: usize) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind files server");
    let port = listener.local_addr().expect("addr").port();
    let gzip_payload = bn_core_compress::gzip(b"decoded-download-ok").expect("gzip");

    let handle = thread::spawn(move || {
        for _ in 0..expected_requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("GET");
            let target = parts.next().unwrap_or("/");
            let req_body = req.split("\r\n\r\n").nth(1).unwrap_or("");
            match (method, target) {
                ("PUT", "/upload") => {
                    let body = format!("got:{req_body}");
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    drop(stream.write_all(resp.as_bytes()));
                }
                ("GET", "/file") => {
                    drop(stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nfirst-copy",
                    ));
                }
                ("GET", "/file-v2") => {
                    drop(stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\nsecond-copy",
                    ));
                }
                ("GET", "/resume") => {
                    let has_range = req
                        .lines()
                        .any(|l| l.to_ascii_lowercase().starts_with("range: bytes=5-"));
                    if has_range {
                        drop(stream.write_all(
                            b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 5-9/10\r\nContent-Length: 5\r\nConnection: close\r\n\r\nWORLD",
                        ));
                    } else {
                        drop(stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nHELLOWORLD",
                        ));
                    }
                }
                ("GET", "/gzip") => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        gzip_payload.len()
                    );
                    drop(stream.write_all(hdr.as_bytes()));
                    drop(stream.write_all(&gzip_payload));
                }
                ("GET", "/fail-500") => {
                    drop(stream.write_all(
                        b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\nConnection: close\r\n\r\nboom",
                    ));
                }
                _ => {
                    drop(stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    ));
                }
            }
            drop(stream.flush());
        }
    });
    (port, handle)
}

#[allow(
    clippy::too_many_lines,
    reason = "integration test exercises PutFile, Download, DownloadReplace, DownloadResume, DownloadDecoded, and error cleanup"
)]
#[test]
fn bn_web_download_and_put_file_work_in_all_three_modes() {
    // 7 requests per mode * 3 modes = 21.
    let (port, server) = spawn_files_server(21);
    let label = "web-files-transfer";
    let dir = ScratchDir::new(label);
    let upload_src = dir.join("upload.txt");
    fs::write(&upload_src, "upload-payload").expect("write upload.txt");

    // Each mode writes into its own filenames inside `dir` (overwritten via Replace or clean).
    // Because all 3 modes run in the same `dir`, the BN program cleans up or uses Replace after testing ALREADY_EXISTS.
    let dl_path = dir.join("dl.txt");
    let resume_path = dir.join("resume.txt");
    let decoded_path = dir.join("decoded.txt");
    let failed_path = dir.join("must-not-exist.txt");

    let upload_bn = escape_bn(&upload_src);
    let dl_bn = escape_bn(&dl_path);
    let resume_bn = escape_bn(&resume_path);
    let decoded_bn = escape_bn(&decoded_path);
    let failed_bn = escape_bn(&failed_path);

    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.FileSystem AS FS

FUNCTION ReadFileText(path AS STRING) AS STRING OR Error
    LET f AS FS.File OR Error = FS.Open(path, FS.READ)
    IF f IS Error THEN
        RETURN f
    END IF
    LET text AS STRING OR Error = f.ReadAll()
    IF f.Close() IS Error THEN
        RETURN text
    END IF
    RETURN text
END FUNCTION

FUNCTION WriteFileText(path AS STRING, text AS STRING) AS VOID OR Error
    LET f AS FS.File OR Error = FS.Open(path, FS.WRITE)
    IF f IS Error THEN
        RETURN f
    END IF
    LET wr AS VOID OR Error = f.Write(text)
    IF f.Close() IS Error THEN
        RETURN wr
    END IF
    RETURN wr
END FUNCTION

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()

    LET putRep AS Web.ClientReply OR Error = client.PutFile("http://127.0.0.1:{port}/upload", "{upload_bn}", "text/plain", 1024)
    IF putRep IS Error THEN
        PRINT "put_err"
        STOP 1
    END IF
    LET putBody AS STRING OR Error = putRep.BodyText(1024)
    IF putBody IS Error THEN
        PRINT "put_body_err"
        STOP 1
    END IF
    PRINT "put", putBody

    LET exDl AS BOOLEAN OR Error = FS.Exists("{dl_bn}")
    IF NOT (exDl IS Error) THEN
        IF exDl THEN
            IF FS.DeleteFile("{dl_bn}") IS Error THEN
                PRINT "rm1_err"
            END IF
        END IF
    END IF
    LET exDec AS BOOLEAN OR Error = FS.Exists("{decoded_bn}")
    IF NOT (exDec IS Error) THEN
        IF exDec THEN
            IF FS.DeleteFile("{decoded_bn}") IS Error THEN
                PRINT "rm2_err"
            END IF
        END IF
    END IF

    LET d1 AS Web.ClientReply OR Error = client.Download("http://127.0.0.1:{port}/file", "{dl_bn}", 1024)
    IF d1 IS Error THEN
        PRINT "d1_err"
        STOP 1
    END IF
    LET d1Text AS STRING OR Error = ReadFileText("{dl_bn}")
    IF d1Text IS Error THEN
        PRINT "d1_read_err"
        STOP 1
    END IF
    PRINT "dl", d1Text

    LET dDup AS Web.ClientReply OR Error = client.Download("http://127.0.0.1:{port}/file", "{dl_bn}", 1024)
    IF dDup IS Error THEN
        PRINT "dup_code", dDup.Code
    ELSE
        PRINT "dup_unexpected_ok"
    END IF

    LET dRep AS Web.ClientReply OR Error = client.DownloadReplace("http://127.0.0.1:{port}/file-v2", "{dl_bn}", 1024)
    IF dRep IS Error THEN
        PRINT "drep_err"
        STOP 1
    END IF
    LET dRepText AS STRING OR Error = ReadFileText("{dl_bn}")
    IF dRepText IS Error THEN
        PRINT "drep_read_err"
        STOP 1
    END IF
    PRINT "replace", dRepText

    IF WriteFileText("{resume_bn}", "HELLO") IS Error THEN
        PRINT "seed_resume_err"
        STOP 1
    END IF
    LET dRes AS Web.ClientReply OR Error = client.DownloadResume("http://127.0.0.1:{port}/resume", "{resume_bn}", 1024)
    IF dRes IS Error THEN
        PRINT "dres_err"
        STOP 1
    END IF
    LET dResText AS STRING OR Error = ReadFileText("{resume_bn}")
    IF dResText IS Error THEN
        PRINT "dres_read_err"
        STOP 1
    END IF
    PRINT "resume", dRes.Status(), dResText

    LET dDec AS Web.ClientReply OR Error = client.DownloadDecoded("http://127.0.0.1:{port}/gzip", "{decoded_bn}", 1024)
    IF dDec IS Error THEN
        PRINT "ddec_err"
        STOP 1
    END IF
    LET dDecText AS STRING OR Error = ReadFileText("{decoded_bn}")
    IF dDecText IS Error THEN
        PRINT "ddec_read_err"
        STOP 1
    END IF
    PRINT "decoded", dDecText

    LET dFail AS Web.ClientReply OR Error = client.Download("http://127.0.0.1:{port}/fail-500", "{failed_bn}", 1024)
    IF dFail IS Error THEN
        LET exFail AS BOOLEAN OR Error = FS.Exists("{failed_bn}")
        IF exFail IS Error THEN
            PRINT "fail_exists_err"
        ELSE
            PRINT "fail_code", dFail.Code, exFail
        END IF
    ELSE
        PRINT "fail_unexpected_ok"
    END IF
END FUNCTION
"#
    );

    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "put got:upload-payload\ndl first-copy\ndup_code 11\nreplace second-copy\nresume 206 HELLOWORLD\ndecoded decoded-download-ok\nfail_code 10 FALSE\n",
    );
    server.join().expect("files server");
}
