//! Run an original core example against the staged full distribution over HTTP.

#[path = "../web_support/mod.rs"]
#[allow(dead_code)]
mod web_support;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);
const SHUTDOWN_POLL_INTERVAL: Duration = Duration::from_millis(10);

pub(crate) struct Served {
    pub(crate) port: u16,
    child: Option<Child>,
    output: Option<JoinHandle<String>>,
    _directory: web_support::TestDir,
}

impl Served {
    pub(crate) fn start(path: &str, arguments: &[&str]) -> Option<Self> {
        let probe = match std::net::TcpListener::bind("127.0.0.1:0") {
            Ok(listener) => listener,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return None,
            Err(error) => panic!("bind loopback probe: {error}"),
        };
        let port = probe.local_addr().expect("probe address").port();
        drop(probe);
        if let Err(error) = std::net::TcpStream::connect(("127.0.0.1", port))
            && error.kind() == std::io::ErrorKind::PermissionDenied
        {
            return None;
        }
        let library = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let core = library
            .parent()
            .expect("workspace parent")
            .join("basicnext");
        let directory = web_support::TestDir::new("users-api").expect("fresh test directory");
        let home = directory.join("home");
        let staged = Command::new("bash")
            .current_dir(&library)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .arg("scripts/stage-home.sh")
            .arg(&core)
            .arg(&home)
            .output()
            .expect("stage the full distribution");
        assert!(
            staged.status.success(),
            "{}",
            String::from_utf8_lossy(&staged.stderr)
        );
        let source_path = if library.join(path).exists() {
            library.join(path)
        } else {
            core.join(path)
        };
        let mut child = Command::new(env!("CARGO_BIN_EXE_bni-stdlib"))
            .current_dir(directory.path())
            .env("BN_HOME", &home)
            .arg("run")
            .arg(source_path)
            .arg("--")
            .arg(port.to_string())
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run the original example in the external interpreter");
        let stdout = child.stdout.take().expect("captured stdout");
        let (ready, readiness) = mpsc::sync_channel(1);
        let output = std::thread::spawn(move || {
            let mut captured = String::new();
            for line in BufReader::new(stdout).lines() {
                let line = line.expect("read example stdout");
                if line.starts_with("listening on 127.0.0.1:") {
                    let _ = ready.try_send(());
                }
                captured.push_str(&line);
                captured.push('\n');
            }
            captured
        });
        let mut served = Self {
            port,
            child: Some(child),
            output: Some(output),
            _directory: directory,
        };
        if let Err(error) = readiness.recv_timeout(START_TIMEOUT) {
            let _ = served.child.as_mut().expect("running child").kill();
            let (_, output) = served.stop();
            panic!("example did not announce readiness: {error}: {output}");
        }
        Some(served)
    }

    pub(crate) fn stop(mut self) -> (i32, String) {
        let child = self.child.as_mut().expect("running child");
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(b"\n");
        }
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        let (_tick, timer) = mpsc::channel::<()>();
        while child.try_wait().expect("check example shutdown").is_none() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                child.kill().expect("terminate stuck example");
                break;
            }
            let _ = timer.recv_timeout(remaining.min(SHUTDOWN_POLL_INTERVAL));
        }
        let mut child = self.child.take().expect("running child");
        let stderr = child.stderr.take();
        let result = child.wait_with_output().expect("wait for example shutdown");
        let reader = self.output.take().expect("output reader");
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        while !reader.is_finished() && Instant::now() < deadline {
            let _ = timer.recv_timeout(SHUTDOWN_POLL_INTERVAL);
        }
        assert!(reader.is_finished(), "stdout reader did not finish");
        let mut output = reader.join().expect("stdout reader");
        if let Some(stderr) = stderr {
            let (sender, receiver) = mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let mut text = String::new();
                let _ = BufReader::new(stderr).read_to_string(&mut text);
                let _ = sender.send(text);
            });
            output.push_str(
                &receiver
                    .recv_timeout(SHUTDOWN_TIMEOUT)
                    .expect("stderr reader did not finish"),
            );
        }
        (result.status.code().unwrap_or(1), output)
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(output) = self.output.take() {
            let _ = output.join();
        }
    }
}

pub(crate) fn http_exchange(port: u16, request: &str) -> (String, Vec<String>, String) {
    let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
    client
        .set_read_timeout(Some(REQUEST_TIMEOUT))
        .expect("read deadline");
    client
        .set_write_timeout(Some(REQUEST_TIMEOUT))
        .expect("write deadline");
    client.write_all(request.as_bytes()).expect("write request");
    let mut raw = String::new();
    client.read_to_string(&mut raw).unwrap_or_else(|error| {
        panic!("read response: {error}; request: {request}; received: {raw}")
    });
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn stopping_a_stuck_server_finishes_within_the_deadline() {
        let directory = web_support::TestDir::new("stop-stuck").expect("fresh directory");
        let child = Command::new("sh")
            .args(["-c", "exec sleep 4"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start a real stuck process");
        let served = Served {
            port: 0,
            child: Some(child),
            output: Some(std::thread::spawn(String::new)),
            _directory: directory,
        };
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(served.stop());
        });
        let (status, _) = receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("shutdown must be bounded");
        assert_ne!(status, 0, "a stuck child must be terminated");
    }
}
