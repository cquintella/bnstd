// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! End-to-end parity tests for pure Basic Next `BNLog` across `bni` and both `bnc` modes.

use std::error::Error;
use std::fs;
use std::io::{BufRead as _, BufReader};
use std::net::{TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

type TestResult = Result<(), Box<dyn Error>>;

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new(label: &str) -> Result<Self, Box<dyn Error>> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("bn-log-pure-{label}-{}-{id}", std::process::id()));
        drop(fs::remove_dir_all(&path));
        fs::create_dir_all(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}

fn bnstd_root() -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    base.canonicalize().unwrap_or(base)
}

fn basicnext_root() -> PathBuf {
    bnstd_root()
        .parent()
        .map_or_else(|| PathBuf::from("../basicnext"), |p| p.join("basicnext"))
}

fn bni_bin() -> Result<PathBuf, Box<dyn Error>> {
    let bin = basicnext_root()
        .join("target/debug")
        .join(format!("bni{}", std::env::consts::EXE_SUFFIX));
    if !bin.is_file() {
        return Err(format!(
            "bni binary missing at {} (run basicnext/scripts/build-test-prereqs.sh)",
            bin.display()
        )
        .into());
    }
    Ok(bin)
}

fn bnc_bin() -> Result<PathBuf, Box<dyn Error>> {
    let bin = basicnext_root()
        .join("target/debug")
        .join(format!("bnc{}", std::env::consts::EXE_SUFFIX));
    if !bin.is_file() {
        return Err(format!(
            "bnc binary missing at {} (run basicnext/scripts/build-test-prereqs.sh)",
            bin.display()
        )
        .into());
    }
    Ok(bin)
}

fn bn_rt_archive() -> Result<PathBuf, Box<dyn Error>> {
    let name = if cfg!(windows) {
        "bn_rt.lib"
    } else {
        "libbn_rt.a"
    };
    let archive = basicnext_root().join("target/debug").join(name);
    if !archive.is_file() {
        return Err(format!(
            "bn_rt archive missing at {} (run basicnext/scripts/build-test-prereqs.sh)",
            archive.display()
        )
        .into());
    }
    Ok(archive)
}

fn modules_dir() -> PathBuf {
    bnstd_root().join("modules/bn")
}

fn escape_bn_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "\\\\")
}

fn run_bni_prog(source: &Path, envs: &[(&str, &str)]) -> Result<Output, Box<dyn Error>> {
    let mut cmd = Command::new(bni_bin()?);
    cmd.arg("run")
        .arg("--no-log")
        .arg("--module-path")
        .arg(modules_dir())
        .arg(source)
        .env_remove("BN_HOME")
        .env_remove("BN_LIBRARY_PATH")
        .env_remove("BN_HOST_CONFIG");
    for (key, value) in envs {
        cmd.env(key, value);
    }
    Ok(cmd.output()?)
}

fn compile_bnc_prog(source: &Path, out: &Path, dynamic: bool) -> Result<Output, Box<dyn Error>> {
    let mut compiler = Command::new(bnc_bin()?);
    if dynamic {
        compiler.arg("--dynamic-libraries");
    }
    Ok(compiler
        .arg("--no-log")
        .arg("--module-path")
        .arg(modules_dir())
        .arg(source)
        .arg("-o")
        .arg(out)
        .env("BN_RT_LIB", bn_rt_archive()?)
        .env_remove("BN_HOME")
        .env_remove("BN_LIBRARY_PATH")
        .env_remove("BN_HOST_CONFIG")
        .output()?)
}

fn run_exe(exe: &Path, cwd: &Path, envs: &[(&str, &str)]) -> Result<Output, Box<dyn Error>> {
    let mut cmd = Command::new(exe);
    cmd.current_dir(cwd)
        .env_remove("BN_HOME")
        .env_remove("BN_LIBRARY_PATH")
        .env_remove("BN_HOST_CONFIG");
    for (key, value) in envs {
        cmd.env(key, value);
    }
    Ok(cmd.output()?)
}

struct BackendOutputs {
    bni_stdout: String,
    bni_stderr: String,
    bnc_stdout: String,
    bnc_stderr: String,
    dynamic_stdout: String,
    dynamic_stderr: String,
}

fn run_both_with_env(
    source_text: &str,
    envs: &[(&str, &str)],
    name: &str,
) -> Result<(String, String), Box<dyn Error>> {
    let out = run_both_backends(source_text, envs, name)?;
    assert_eq!(
        out.bnc_stdout, out.bni_stdout,
        "stdout mismatch between bni and bnc for {name}"
    );
    assert_eq!(
        out.bnc_stderr, out.bni_stderr,
        "stderr mismatch between bni and bnc for {name}"
    );
    Ok((out.bni_stdout, out.bni_stderr))
}

fn run_both_backends(
    source_text: &str,
    envs: &[(&str, &str)],
    name: &str,
) -> Result<BackendOutputs, Box<dyn Error>> {
    let dir = ScratchDir::new(name)?;
    let source_path = dir.join("main.bn");
    fs::write(&source_path, source_text)?;

    let interp = run_bni_prog(&source_path, envs)?;
    assert!(
        interp.status.success(),
        "bni failed ({:?}):\nstdout:\n{}\nstderr:\n{}",
        interp.status.code(),
        String::from_utf8_lossy(&interp.stdout),
        String::from_utf8_lossy(&interp.stderr)
    );

    let bin = dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let compiled_build = compile_bnc_prog(&source_path, &bin, false)?;
    assert!(
        compiled_build.status.success(),
        "bnc compile failed:\n{}",
        String::from_utf8_lossy(&compiled_build.stderr)
    );
    let native = run_exe(&bin, dir.path(), envs)?;
    assert!(
        native.status.success(),
        "bnc binary failed ({:?}):\nstdout:\n{}\nstderr:\n{}",
        native.status.code(),
        String::from_utf8_lossy(&native.stdout),
        String::from_utf8_lossy(&native.stderr)
    );
    let dynamic = dir.join(format!("dynamic{}", std::env::consts::EXE_SUFFIX));
    let build = compile_bnc_prog(&source_path, &dynamic, true)?;
    assert!(
        build.status.success(),
        "dynamic bnc: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let output = run_exe(&dynamic, dir.path(), envs)?;
    assert!(
        output.status.success(),
        "dynamic executable: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    if name != "log-pipe" {
        assert_eq!(output.stdout, interp.stdout, "{name} dynamic stdout");
        assert_eq!(output.stderr, interp.stderr, "{name} dynamic stderr");
    }
    Ok(BackendOutputs {
        bni_stdout: String::from_utf8_lossy(&interp.stdout).into_owned(),
        bni_stderr: String::from_utf8_lossy(&interp.stderr).into_owned(),
        bnc_stdout: String::from_utf8_lossy(&native.stdout).into_owned(),
        bnc_stderr: String::from_utf8_lossy(&native.stderr).into_owned(),
        dynamic_stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        dynamic_stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

#[test]
fn log_core_1_format_syslog() -> TestResult {
    let long_app = "a".repeat(49);
    let max_app = "a".repeat(48);
    let long_host = "h".repeat(256);
    let max_host = "h".repeat(255);
    let over_msg = "m".repeat(70_000);
    let fraction = "1".repeat(65_536);

    let source = format!(
        r#"IMPORT BNLog AS Log

FUNCTION Ch(code AS INTEGER) AS STRING
    LET res AS STRING OR Error = CHAR(code)
    IF res IS STRING THEN
        RETURN res
    END IF
    RETURN ""
END FUNCTION

FUNCTION Start() AS VOID
    PRINT Log.FormatSyslog(Log.Level.EMERG, "2026-10-08T09:05:03.250Z", "web01", "app", "emerg")
    PRINT Log.FormatSyslog(Log.Level.ALERT, "2026-10-08T09:05:03.250Z", "web01", "app", "alert")
    PRINT Log.FormatSyslog(Log.Level.CRIT, "2026-10-08T09:05:03.250Z", "web01", "app", "crit")
    PRINT Log.FormatSyslog(Log.Level.ERROR, "2026-10-08T09:05:03.250Z", "web01", "app", "err")
    PRINT Log.FormatSyslog(Log.Level.WARN, "2026-10-08T09:05:03.250Z", "web01", "app", "warn")
    PRINT Log.FormatSyslog(Log.Level.NOTICE, "2026-10-08T09:05:03.250Z", "web01", "app", "notice")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-10-08T09:05:03.250Z", "web01", "app", "info")
    PRINT Log.FormatSyslog(Log.Level.DEBUG, "2026-10-08T09:05:03.250Z", "web01", "app", "debug")
    PRINT Log.FormatSyslog(-5, "2026-10-08 09:05:03Z", "", "my app", "a" + Ch(10) + "b" + Ch(9) + "c" + Ch(27) + "d")
    PRINT Log.FormatSyslog(99, "not-a-time", "bad host", "{long_app}", "hi")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-02-29T00:00:00Z", "{long_host}", "{max_app}", "bad-leap")
    LET maxOk AS STRING = Log.FormatSyslog(Log.Level.INFO, "2024-02-29T00:00:00+02:00", "{max_host}", "{max_app}", "leap")
    PRINT LEN(maxOk) > 300
    LET capped AS STRING = Log.FormatSyslog(Log.Level.INFO, "2026-10-08T09:05:03Z", "web01", "app", "{over_msg}")
    PRINT SIZEOF(capped) <= 65536
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-10-08t09:05:03z", "web01", "app", "case")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-10-08T09:05:03.1234567Z", "web01", "app", "fraction")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-10-08T09:05:03.{fraction}Z", "web01", "app", "bound")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-10-08T09:05:03.123456Z", "web01", "app", "valid")
END FUNCTION
"#
    );

    let expected = format!(
        "<8>1 2026-10-08T09:05:03.250Z web01 app - - - emerg\n\
         <9>1 2026-10-08T09:05:03.250Z web01 app - - - alert\n\
         <10>1 2026-10-08T09:05:03.250Z web01 app - - - crit\n\
         <11>1 2026-10-08T09:05:03.250Z web01 app - - - err\n\
         <12>1 2026-10-08T09:05:03.250Z web01 app - - - warn\n\
         <13>1 2026-10-08T09:05:03.250Z web01 app - - - notice\n\
         <14>1 2026-10-08T09:05:03.250Z web01 app - - - info\n\
         <15>1 2026-10-08T09:05:03.250Z web01 app - - - debug\n\
         <8>1 - - - - - - a b c?d\n\
         <15>1 - - - - - - hi\n\
         <14>1 - - {max_app} - - - bad-leap\n\
         TRUE\n\
         TRUE\n\
         <14>1 - web01 app - - - case\n\
         <14>1 - web01 app - - - fraction\n\
         <14>1 - web01 app - - - bound\n\
         <14>1 2026-10-08T09:05:03.123456Z web01 app - - - valid\n"
    );

    let (stdout, stderr) = run_both_with_env(&source, &[], "format-syslog")?;
    assert!(stderr.is_empty(), "unexpected stderr: {stderr}");
    assert_eq!(stdout, expected, "FormatSyslog output mismatch");
    Ok(())
}

#[test]
fn log_core_1_format_apache() -> TestResult {
    let source = r#"IMPORT BNLog AS Log

FUNCTION Ch(code AS INTEGER) AS STRING
    LET res AS STRING OR Error = CHAR(code)
    IF res IS STRING THEN
        RETURN res
    END IF
    RETURN ""
END FUNCTION

FUNCTION Start() AS VOID
    LET req AS Log.Apache
    req.remote = "203.0.113.7"
    req.method = "GET"
    req.path = "/items?token=secret#frag"
    req.protocol = "HTTP/1.1"
    req.status = 200
    req.bytes = 512
    req.referrer = "https://ex.test/page?q=1#sec"
    req.agent = "agent \"7\" \\ " + Ch(7)
    PRINT Log.FormatApache("2026-10-08T06:05:03-03:00", req)

    LET fragOnly AS Log.Apache
    fragOnly.remote = "1.2.3.4 - admin" + Ch(9)
    fragOnly.method = "POST"
    fragOnly.path = "/callback#access_token=s3cret"
    fragOnly.protocol = "HTTP/1.1"
    fragOnly.status = 302
    fragOnly.bytes = 64
    fragOnly.referrer = "https://ex.test/#id_token=jwt999"
    fragOnly.agent = "UA"
    PRINT Log.FormatApache("2026-01-01T01:00:00+02:00", fragOnly)

    LET empty AS Log.Apache
    PRINT Log.FormatApache("2026-10-08 09:05:03Z", empty)
END FUNCTION
"#;

    let expected = concat!(
        "203.0.113.7 - - [08/Oct/2026:09:05:03 +0000] \"GET /items HTTP/1.1\" 200 512 \"https://ex.test/page\" \"agent \\\"7\\\" \\\\ \\x07\"\n",
        "1.2.3.4?-?admin? - - [31/Dec/2025:23:00:00 +0000] \"POST /callback HTTP/1.1\" 302 64 \"https://ex.test/\" \"UA\"\n",
        "- - - [-] \"-\" - - \"-\" \"-\"\n",
    );

    let (stdout, stderr) = run_both_with_env(source, &[], "format-apache")?;
    assert!(stderr.is_empty(), "unexpected stderr: {stderr}");
    assert_eq!(stdout, expected, "FormatApache output mismatch");
    Ok(())
}

fn run_single_backend(
    backend: &str,
    source_text: &str,
    dir: &ScratchDir,
) -> Result<Output, Box<dyn Error>> {
    let source_path = dir.join("main.bn");
    fs::write(&source_path, source_text)?;
    let out = if backend == "bni" {
        run_bni_prog(&source_path, &[])?
    } else {
        let bin = dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
        let build = compile_bnc_prog(&source_path, &bin, backend == "dynamic bnc")?;
        assert!(
            build.status.success(),
            "bnc failed: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        run_exe(&bin, dir.path(), &[])?
    };
    assert!(
        out.status.success(),
        "{backend} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(out)
}

fn verify_net_policy_deny(factory_call: &str, label: &str) -> TestResult {
    let deny_source = format!(
        r#"IMPORT BNLog AS Log
IMPORT HOST.Net AS Net

FUNCTION Start() AS VOID
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        PRINT addr.Code = Net.POLICY_DENIED
        RETURN
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, 514)
    IF ep IS Error THEN
        PRINT ep.Code = Net.POLICY_DENIED
        RETURN
    END IF
    LET made AS Log.Logger OR Error = {factory_call}
    IF made IS Error THEN
        PRINT made.Code = Net.POLICY_DENIED
    END IF
END FUNCTION
"#
    );
    let deny_dir = ScratchDir::new(&format!("{label}-cfg"))?;
    let cfg_path = deny_dir.join("net-deny.toml");
    fs::write(&cfg_path, "[host.net]\nmode = \"deny\"\n")?;
    let cfg_str = cfg_path.to_str().ok_or("non-utf8 config path")?;
    let (stdout, _) = run_both_with_env(&deny_source, &[("BN_HOST_CONFIG", cfg_str)], label)?;
    assert_eq!(stdout, "TRUE\n", "{label} policy deny output");
    Ok(())
}

fn verify_file_policy_deny() -> TestResult {
    let dir = ScratchDir::new("log-file-policy")?;
    let target_esc = escape_bn_path(&dir.join("blocked.log"));
    let policy_source = format!(
        r#"IMPORT BNLog AS Log
IMPORT HOST.FileSystem AS FS

FUNCTION Start() AS VOID
    LET l AS Log.Logger OR Error = Log.Logger.ToFile("svc", "h", Log.FORMAT_SYSLOG, "{target_esc}")
    IF l IS Error THEN
        PRINT l.Code = FS.POLICY_DENIED
    ELSE
        PRINT "unexpected-ok"
    END IF
END FUNCTION
"#
    );
    for mode in ["deny", "read-only"] {
        let cfg_path = dir.join(format!("fs-{mode}.toml"));
        fs::write(&cfg_path, format!("[host.filesystem]\nmode = \"{mode}\"\n"))?;
        let cfg_str = cfg_path.to_str().ok_or("non-utf8 config path")?;
        let (stdout, _) = run_both_with_env(
            &policy_source,
            &[("BN_HOST_CONFIG", cfg_str)],
            "log-file-policy",
        )?;
        assert_eq!(stdout, "TRUE\n", "policy mode={mode}");
    }
    Ok(())
}

#[test]
fn log_core_1_to_file() -> TestResult {
    for backend in ["bni", "bnc", "dynamic bnc"] {
        let dir = ScratchDir::new("log-file")?;
        let syslog_path = dir.join("app.log");
        let apache_path = dir.join("access.log");
        let syslog_esc = escape_bn_path(&syslog_path);
        let apache_esc = escape_bn_path(&apache_path);

        let source = format!(
            r#"IMPORT BNLog AS Log
IMPORT HOST.FileSystem AS FS

FUNCTION Start() AS VOID
    LET l1 AS Log.Logger OR Error = Log.Logger.ToFile("svc", "host01", Log.FORMAT_SYSLOG, "{syslog_esc}")
    IF l1 IS Error THEN
        PRINT "open-syslog-err", l1.Code
        RETURN
    END IF
    LET logger AS Log.Logger = l1
    logger.SetLevel(Log.Level.WARN)
    LET w1 AS VOID OR Error = logger.Info("filtered-out")
    LET w2 AS VOID OR Error = logger.Warn("kept-warn")
    logger.SetLevel(99)
    LET w3 AS VOID OR Error = logger.Debug("kept-debug")
    LET c1 AS VOID OR Error = logger.Close()
    LET c2 AS VOID OR Error = logger.Close()
    LET afterClose AS VOID OR Error = logger.Error("after-close")
    PRINT w1 IS Error, w2 IS Error, w3 IS Error, c1 IS Error, c2 IS Error
    IF afterClose IS Error THEN
        PRINT "closed", afterClose.Code = FS.CLOSED
    END IF

    LET l2 AS Log.Logger OR Error = Log.Logger.ToFile("web", "host01", Log.FORMAT_APACHE, "{apache_esc}")
    IF l2 IS Error THEN
        PRINT "open-apache-err", l2.Code
        RETURN
    END IF
    LET alog AS Log.Logger = l2
    LET noopLevel AS VOID OR Error = alog.Info("ignored-on-apache")
    LET req AS Log.Apache
    req.remote = "127.0.0.1"
    req.method = "GET"
    req.path = "/login#token=secret"
    req.protocol = "HTTP/1.1"
    req.status = 200
    req.bytes = 123
    LET acc AS VOID OR Error = alog.Access(req)
    LET ac AS VOID OR Error = alog.Close()
    PRINT noopLevel IS Error, acc IS Error, ac IS Error
END FUNCTION
"#
        );

        let out = run_single_backend(backend, &source, &dir)?;
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "FALSE FALSE FALSE FALSE FALSE\nclosed TRUE\nFALSE FALSE FALSE\n",
            "{backend} stdout mismatch"
        );

        let syslog_contents = fs::read_to_string(&syslog_path)?;
        let lines: Vec<&str> = syslog_contents.lines().collect();
        assert_eq!(lines.len(), 2, "{backend}: {syslog_contents}");
        assert!(
            lines[0].starts_with("<12>1 ") && lines[0].ends_with(" host01 svc - - - kept-warn"),
            "{backend}: unexpected first line: {}",
            lines[0]
        );
        assert!(
            lines[1].starts_with("<15>1 ") && lines[1].ends_with(" host01 svc - - - kept-debug"),
            "{backend}: unexpected second line: {}",
            lines[1]
        );

        let apache_contents = fs::read_to_string(&apache_path)?;
        let apache_lines: Vec<&str> = apache_contents.lines().collect();
        assert_eq!(apache_lines.len(), 1, "{backend}: {apache_contents}");
        assert!(
            apache_lines[0].contains("\"GET /login HTTP/1.1\" 200 123")
                && !apache_contents.contains("secret")
                && !apache_contents.contains("ignored-on-apache"),
            "{backend}: unexpected apache contents: {apache_contents}"
        );
    }

    verify_file_policy_deny()
}

#[test]
fn log_core_1_to_pipe() -> TestResult {
    let source = r#"IMPORT BNLog AS Log

FUNCTION Start() AS VOID
    LET outLog AS Log.Logger = Log.Logger.ToPipe("pipe", "box1", Log.FORMAT_SYSLOG, Log.PIPE_STDOUT)
    LET errLog AS Log.Logger = Log.Logger.ToPipe("pipe", "box1", Log.FORMAT_SYSLOG, Log.PIPE_STDERR)
    outLog.SetLevel(Log.Level.WARN)
    outLog.Info("skip-out")
    outLog.Warn("hello-stdout")
    errLog.Error("hello-stderr")
    outLog.Close()
    outLog.Error("after-close-suppressed")
END FUNCTION
"#;

    let out = run_both_backends(source, &[], "log-pipe")?;
    for (backend, stdout, stderr) in [
        ("bni", out.bni_stdout, out.bni_stderr),
        ("bnc", out.bnc_stdout, out.bnc_stderr),
        ("dynamic bnc", out.dynamic_stdout, out.dynamic_stderr),
    ] {
        assert!(
            stdout.starts_with("<12>1 ")
                && stdout.ends_with(" box1 pipe - - - hello-stdout\n")
                && !stdout.contains("skip-out")
                && !stdout.contains("after-close-suppressed"),
            "{backend} unexpected stdout: {stdout}"
        );
        assert!(
            stderr.starts_with("<11>1 ") && stderr.ends_with(" box1 pipe - - - hello-stderr\n"),
            "{backend} unexpected stderr: {stderr}"
        );
    }
    Ok(())
}

#[test]
fn log_core_1_to_syslog_udp() -> TestResult {
    for backend in ["bni", "bnc", "dynamic bnc"] {
        let server = UdpSocket::bind("127.0.0.1:0")?;
        server.set_read_timeout(Some(Duration::from_secs(5)))?;
        let port = server.local_addr()?.port();

        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || -> Result<(), String> {
            let mut buf = [0u8; 4096];
            let (n, _) = server
                .recv_from(&mut buf)
                .map_err(|err| format!("recv_from: {err}"))?;
            let text = String::from_utf8(
                buf.get(..n)
                    .ok_or_else(|| "udp length out of bounds".to_owned())?
                    .to_vec(),
            )
            .map_err(|err| format!("utf8: {err}"))?;
            tx.send(text).map_err(|err| format!("send: {err}"))?;
            Ok(())
        });

        let dir = ScratchDir::new("log-udp")?;
        let source = format!(
            r#"IMPORT BNLog AS Log
IMPORT HOST.Net AS Net

FUNCTION Start() AS VOID
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        PRINT "addr-err"
        RETURN
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {port})
    IF ep IS Error THEN
        PRINT "ep-err"
        RETURN
    END IF
    LET made AS Log.Logger OR Error = Log.Logger.ToSyslogUDP("udpapp", "edge01", ep)
    IF made IS Error THEN
        PRINT "open-err", made.Code
        RETURN
    END IF
    LET logger AS Log.Logger = made
    LET w AS VOID OR Error = logger.Notice("ação unicode")
    LET c1 AS VOID OR Error = logger.Close()
    LET c2 AS VOID OR Error = logger.Close()
    LET late AS VOID OR Error = logger.Error("late")
    PRINT w IS Error, c1 IS Error, c2 IS Error
    IF late IS Error THEN
        PRINT late.Code = Net.CLOSED
    END IF
END FUNCTION
"#
        );
        let out = run_single_backend(backend, &source, &dir)?;
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "FALSE FALSE FALSE\nTRUE\n",
            "{backend} stdout mismatch"
        );
        let received = rx.recv_timeout(Duration::from_secs(5))?;
        let thread_res = handle
            .join()
            .map_err(|_| "udp receiver thread panicked".to_owned())?;
        assert!(thread_res.is_ok(), "udp thread error: {thread_res:?}");
        assert!(
            received.starts_with("<13>1 ")
                && received.ends_with(" edge01 udpapp - - - ação unicode"),
            "{backend} unexpected udp payload: {received}"
        );
    }

    verify_net_policy_deny(
        "Log.Logger.ToSyslogUDP(\"udpapp\", \"edge01\", ep)",
        "log-udp-deny",
    )
}

#[test]
fn log_core_1_to_syslog_tcp() -> TestResult {
    for backend in ["bni", "bnc", "dynamic bnc"] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();

        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || -> Result<(), String> {
            let (stream, _) = listener
                .accept()
                .map_err(|err| format!("accept tcp: {err}"))?;
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .map_err(|err| format!("set_read_timeout: {err}"))?;
            let mut reader = BufReader::new(stream);
            let mut lines = Vec::new();
            let mut line = String::new();
            while reader
                .read_line(&mut line)
                .map_err(|err| format!("read_line: {err}"))?
                > 0
            {
                lines.push(line.trim_end_matches('\n').to_owned());
                line.clear();
            }
            tx.send(lines).map_err(|err| format!("send: {err}"))?;
            Ok(())
        });

        let dir = ScratchDir::new("log-tcp")?;
        let source = format!(
            r#"IMPORT BNLog AS Log
IMPORT HOST.Net AS Net

FUNCTION Start() AS VOID
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        PRINT "addr-err"
        RETURN
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {port})
    IF ep IS Error THEN
        PRINT "ep-err"
        RETURN
    END IF
    LET made AS Log.Logger OR Error = Log.Logger.ToSyslogTCP("tcpapp", "core01", ep, 2000)
    IF made IS Error THEN
        PRINT "open-err", made.Code
        RETURN
    END IF
    LET logger AS Log.Logger = made
    LET w AS VOID OR Error = logger.Crit("tcp-ação")
    LET c1 AS VOID OR Error = logger.Close()
    LET c2 AS VOID OR Error = logger.Close()
    LET late AS VOID OR Error = logger.Error("late")
    PRINT w IS Error, c1 IS Error, c2 IS Error
    IF late IS Error THEN
        PRINT late.Code = Net.CLOSED
    END IF
END FUNCTION
"#
        );
        let out = run_single_backend(backend, &source, &dir)?;
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "FALSE FALSE FALSE\nTRUE\n",
            "{backend} stdout mismatch"
        );
        let received = rx.recv_timeout(Duration::from_secs(5))?;
        let thread_res = handle
            .join()
            .map_err(|_| "tcp listener thread panicked".to_owned())?;
        assert!(thread_res.is_ok(), "tcp thread error: {thread_res:?}");
        assert_eq!(received.len(), 1, "{backend}: {received:?}");
        assert!(
            received[0].starts_with("<10>1 ")
                && received[0].ends_with(" core01 tcpapp - - - tcp-ação"),
            "{backend} unexpected tcp payload: {}",
            received[0]
        );
    }

    verify_net_policy_deny(
        "Log.Logger.ToSyslogTCP(\"tcpapp\", \"core01\", ep, 2000)",
        "log-tcp-deny",
    )
}

#[test]
fn record_bounds_preserve_complete_escapes_and_utf8_scalars() -> TestResult {
    let source = r#"IMPORT BNLog AS Log

FUNCTION Start() AS VOID
    LET req AS Log.Apache
    req.agent = "\""
    WHILE SIZEOF(req.agent) < 131072
        req.agent = req.agent + req.agent
    END WHILE
    LET line AS STRING = Log.FormatApache("invalid", req)
    PRINT SIZEOF(line), line[LEN(line) - 1]
    LET payload AS STRING = "😀"
    WHILE SIZEOF(payload) < 131072
        payload = payload + payload
    END WHILE
    LET syslog AS STRING = Log.FormatSyslog(Log.Level.INFO, "invalid", "host", "app", payload)
    PRINT SIZEOF(syslog), syslog[LEN(syslog) - 1]
END FUNCTION
"#;
    let (stdout, stderr) = run_both_with_env(source, &[], "record-bounds")?;
    assert!(stderr.is_empty(), "unexpected stderr: {stderr}");
    let apache_prefix = "- - - [-] \"-\" - - \"-\" \"";
    let syslog_prefix = "<14>1 - host app - - - ";
    let apache = apache_prefix.len() + (65_536 - apache_prefix.len()) / 2 * 2;
    let syslog = syslog_prefix.len() + (65_536 - syslog_prefix.len()) / 4 * 4;
    assert_eq!(
        stdout,
        format!("{apache} \"\n{syslog} 😀\n"),
        "bounded output"
    );
    Ok(())
}
