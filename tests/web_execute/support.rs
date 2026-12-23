// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::Stdio,
    sync::mpsc,
    thread::JoinHandle,
    time::Duration,
};

#[path = "../web_support/mod.rs"]
#[allow(dead_code)]
pub(crate) mod web_support;

pub(crate) use web_support::TestDir;

/// How long a program may run before the test fails.
pub(crate) const PROGRAM_TIMEOUT: Duration = Duration::from_secs(60);

/// A program that `bni` refused or stopped with a diagnostic.
#[derive(Debug)]
pub(crate) struct Failure {
    /// The diagnostic's code, or the whole standard error without one.
    pub(crate) code: String,
    pub(crate) stderr: String,
}

/// The exit code and standard output of a program, or its diagnostic.
pub(crate) type Outcome = Result<(u8, Vec<u8>), Failure>;

/// A running program: joins to its outcome.
pub(crate) type Execution = JoinHandle<Outcome>;

fn outcome(status: std::process::ExitStatus, stdout: Vec<u8>, stderr: &[u8]) -> Outcome {
    let stderr = String::from_utf8_lossy(stderr).into_owned();
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    if let Some(rest) = stderr.split("error[").nth(1)
        && let Some((name, _)) = rest.split_once(']')
    {
        return Err(Failure {
            code: name.to_owned(),
            stderr,
        });
    }
    match code {
        Some(code) => Ok((code, stdout)),
        None => Err(Failure {
            code: stderr.clone(),
            stderr,
        }),
    }
}

/// Starts `path` under the `bni` of the distribution, which loads the native
/// providers from its native home. Each message sent is written to the
/// program's input; dropping the sender closes it.
pub(crate) fn spawn_program(path: &Path, arguments: &[&str]) -> (mpsc::Sender<Vec<u8>>, Execution) {
    let mut child = web_support::bni()
        .arg("run")
        .arg(path)
        .arg("--")
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start bni");
    let (input, receiver) = mpsc::channel::<Vec<u8>>();
    let mut stdin = child.stdin.take().expect("program input");
    std::thread::spawn(move || {
        for message in receiver {
            if stdin.write_all(&message).is_err() {
                break;
            }
        }
    });
    let execution = std::thread::spawn(move || {
        let output = child.wait_with_output().expect("wait for bni");
        outcome(output.status, output.stdout, &output.stderr)
    });
    (input, execution)
}

pub(crate) fn run(source_text: &str, input: &str) -> Result<(u8, String), Failure> {
    let dir = TestDir::new("bnweb-runtime").expect("create temp dir");
    let path = dir.join("main.bn");
    fs::write(&path, source_text).expect("write temporary source");
    let output = web_support::run(
        web_support::bni().arg("run").arg(&path),
        Some(input.as_bytes()),
        PROGRAM_TIMEOUT,
    )
    .expect("run bni");
    assert!(!output.timed_out, "the program did not finish in time");
    outcome(output.status, output.stdout, &output.stderr)
        .map(|(code, stdout)| (code, String::from_utf8(stdout).expect("UTF-8 output")))
}

pub(crate) fn bn_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\")
}

/// One HTTP/1.1 exchange with `Connection: close`: the status line, the
/// `set-cookie` values and the body.
pub(crate) fn http_exchange(port: u16, request: &str) -> (String, Vec<String>, String) {
    let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
    client.write_all(request.as_bytes()).expect("write request");
    let mut raw = String::new();
    client.read_to_string(&mut raw).expect("read response");
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_str(), ""));
    let mut lines = head.lines();
    let status = lines.next().unwrap_or_default().to_owned();
    let cookies = lines
        .filter_map(|line| line.split_once(": "))
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, value)| value.to_owned())
        .collect();
    (status, cookies, body.to_owned())
}

/// A BNWeb program listening on a free loopback port, stopped by a line on
/// its input.
pub(crate) struct Served {
    pub(crate) port: u16,
    pub(crate) input: mpsc::Sender<Vec<u8>>,
    pub(crate) execution: Execution,
}

impl Served {
    /// Runs `path` with the port, then `arguments`, as its arguments; `None` when this
    /// host forbids binding (sandbox).
    pub(crate) fn start(path: &str, arguments: &[&str]) -> Option<Self> {
        let probe = match std::net::TcpListener::bind("127.0.0.1:0") {
            Ok(listener) => listener,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return None,
            Err(error) => panic!("bind probe: {error}"),
        };
        let port = probe.local_addr().expect("probe address").port();
        drop(probe);
        let port_text = port.to_string();
        let mut program_arguments = vec![port_text.as_str()];
        program_arguments.extend_from_slice(arguments);
        let (input, execution) = spawn_program(Path::new(path), &program_arguments);
        let mut last_err = None;
        let ready = (0..500).any(
            |_| match std::net::TcpStream::connect(("127.0.0.1", port)) {
                Ok(_) => true,
                Err(error) => {
                    let is_perm = error.kind() == std::io::ErrorKind::PermissionDenied;
                    last_err = Some(error);
                    if is_perm {
                        return false;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    false
                }
            },
        );
        let served = Self {
            port,
            input,
            execution,
        };
        if !ready
            && last_err
                .as_ref()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied)
        {
            let _ = served.stop();
            return None;
        }
        assert!(
            ready,
            "the program did not listen on {port}: {:?}",
            served.stop()
        );
        Some(served)
    }

    /// Stops the program and returns its exit code and output.
    pub(crate) fn stop(self) -> (u8, String) {
        let _ = self.input.send(b"\n".to_vec());
        let (code, output) = self
            .execution
            .join()
            .expect("program thread")
            .expect("run the program");
        (code, String::from_utf8_lossy(&output).into_owned())
    }
}

/// A server whose `/slow` handler waits 300 ms; with a `queue` argument it
/// runs its handlers on a `Dispatch.Queue`. It prints the results of
/// `UseQueue` before and after `Start` (the second is refused).
pub(crate) const SLOW_SERVER: &str = r#"IMPORT BNWeb AS Web
IMPORT BNDispatch AS Dispatch
IMPORT BNMath AS M
IMPORT HOST.Net AS Net

FUNCTION Slow(request AS Web.Request, response AS Web.Response) AS VOID
    LET group AS Dispatch.Group OR Error = Dispatch.Group.New()
    IF group IS Dispatch.Group THEN
        group.Enter()
        LET waited AS VOID OR Error = group.Wait(300)
        IF waited IS Error THEN
            response.Write("waited")
        END IF
    END IF
END FUNCTION

FUNCTION Start() AS INTEGER
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(8)
    IF address IS Error OR queue IS Error THEN
        RETURN 1
    END IF
    LET endpoint AS Net.Endpoint OR Error = Net.Endpoint.Create(address, VAL(HOST.Args[1]) AS UINT16)
    IF endpoint IS Error THEN
        RETURN 1
    END IF
    LET server AS Web.Server = NEW Web.Server()
    LET parallel AS BOOLEAN = LEN(HOST.Args) > 2
    IF parallel THEN
        PRINT server.UseQueue(queue)
    END IF
    server.Route("GET", "/slow", Slow)
    PRINT server.Start(endpoint)
    IF parallel THEN
        PRINT server.UseQueue(queue)
    END IF
    LET line AS STRING OR EOF = INPUT()
    IF line IS STRING THEN
        server.Stop(5000)
    END IF
    RETURN 0
END FUNCTION
"#;

/// Sends `count` concurrent requests to `/slow`; the time they took and the
/// program's output, or `None` when this host forbids binding.
#[expect(
    clippy::unwrap_in_result,
    reason = "test helper: a failed set-up is a failed test"
)]
pub(crate) fn slow_requests(
    arguments: &[&str],
    count: usize,
) -> Option<(std::time::Duration, String)> {
    let dir = TestDir::new("bnweb-slow").expect("create temp dir");
    let path = dir.join("bnweb-slow.bn");
    fs::write(&path, SLOW_SERVER).expect("write the program");
    let served = Served::start(path.to_str().expect("utf-8 path"), arguments)?;
    let port = served.port;
    let started = std::time::Instant::now();
    let clients: Vec<_> = (0..count)
        .map(|_| {
            std::thread::spawn(move || {
                http_exchange(
                    port,
                    "GET /slow HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                )
            })
        })
        .collect();
    for client in clients {
        let answer = client.join().expect("client thread");
        assert!(answer.0.starts_with("HTTP/1.1 200"), "{answer:?}");
        assert_eq!(
            answer.2, "waited",
            "the served program answers after waiting"
        );
    }
    let elapsed = started.elapsed();
    let (code, output) = served.stop();
    assert_eq!(code, 0, "{output}");
    Some((elapsed, output))
}
