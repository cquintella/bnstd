// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use bn_provider_test::{
    ScratchDir, compile_bnc_dynamic, compile_bnc_static, run_bni, run_executable,
};
use std::fs;
use std::io::Read;
use std::net::{TcpListener, UdpSocket};
use std::thread;
use std::time::Duration;

const PROGRAM: &str = r#"IMPORT BNLog AS Log

FUNCTION Start() AS VOID
    LET log AS Log.Logger = Log.Logger.ToPipe("app", "host", Log.FORMAT_SYSLOG, Log.PIPE_STDOUT)
    LET newline AS STRING OR Error = CHAR(10)
    IF newline IS Error THEN
        RETURN
    END IF
    LET failure AS Error = NEW Error("APP.Store", 42, "put\"\\]", "line" + newline + "break", "private")
    log.LogError(Log.Level.DEBUG, failure)
    log.LogError(Log.Level.ERROR, failure)
    LET options AS VOID OR Error = log.SetSyslogOptions(16, 32473, FALSE)
    IF options IS Error THEN
        PRINT options
        RETURN
    END IF
    log.LogError(Log.Level.ERROR, failure)
    LET bad AS VOID OR Error = log.SetSyslogOptions(24, 0, TRUE)
    IF bad IS Error THEN
        PRINT bad.Domain, bad.Code, bad.Operation
    END IF
    LET badPen AS VOID OR Error = log.SetSyslogOptions(1, -1, TRUE)
    IF badPen IS Error THEN
        PRINT badPen.Domain, badPen.Code, badPen.Operation
    END IF
    log.Info("plain")
    log.SetSyslogOptions(16, 32473, TRUE)
    log.LogError(Log.Level.ERROR, failure)
    LET big AS STRING = "😀"
    WHILE SIZEOF(big) < 131072
        big = big + big
    END WHILE
    LET large AS Error = NEW Error(big, 7, big, big, big)
    log.LogError(Log.Level.ERROR, large)
    log.Close()
    log.LogError(Log.Level.ERROR, failure)
    LET apache AS Log.Logger = Log.Logger.ToPipe("app", "host", Log.FORMAT_APACHE, Log.PIPE_STDOUT)
    apache.LogError(Log.Level.ERROR, failure)
    LET file AS Log.Logger OR Error = Log.Logger.ToFile("app", "host", Log.FORMAT_SYSLOG, "error.log")
    IF file IS Error THEN
        PRINT file
        RETURN
    END IF
    file.SetSyslogOptions(23, 0, TRUE)
    file.LogError(Log.Level.ERROR, failure)
    file.Close()
    LET closed AS VOID OR Error = file.LogError(Log.Level.ERROR, failure)
    IF closed IS Error THEN
        PRINT closed.Domain
    END IF
END FUNCTION
"#;

#[test]
fn log_error_writes_bounded_syslog_records_to_a_real_pipe() {
    let dir = ScratchDir::new("log-error");
    let config = dir.join("bnconfig.toml");
    fs::write(&config, "").expect("write host configuration");
    let source = dir.join("main.bn");
    fs::write(&source, PROGRAM).expect("write program");
    let static_exe = dir.join(format!("static{}", std::env::consts::EXE_SUFFIX));
    let dynamic_exe = dir.join(format!("dynamic{}", std::env::consts::EXE_SUFFIX));
    for (mode, result) in [
        (
            "static",
            compile_bnc_static(&source, &static_exe, dir.path()),
        ),
        ("dynamic", compile_bnc_dynamic(&source, &dynamic_exe)),
    ] {
        assert!(
            result.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    for mode in ["bni", "static", "dynamic"] {
        let runtime = ScratchDir::new(mode);
        let result = match mode {
            "bni" => run_bni(&source, runtime.path(), &config),
            "static" => run_executable(&static_exe, runtime.path(), Some(&config)),
            _ => run_executable(&dynamic_exe, runtime.path(), Some(&config)),
        };
        let file = fs::read_to_string(runtime.join("error.log")).expect("read the real file sink");
        let file = file.trim_end_matches(['\r', '\n']);
        assert!(
            file.starts_with("<187>1 ") && file.ends_with(" host app - APP.Store.42 - line break"),
            "{mode}: {file}"
        );
        assert_eq!(file.lines().count(), 1, "{mode} file records");
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stdout = String::from_utf8(result.stdout).expect("valid UTF-8");
        let lines = stdout.lines().collect::<Vec<_>>();
        let [
            default,
            structured,
            invalid,
            invalid_pen,
            plain,
            disclosed,
            bounded,
            closed,
        ] = lines.as_slice()
        else {
            panic!("{mode}: expected exactly eight lines, got {}", lines.len());
        };
        assert_eq!(*closed, "HOST.FileSystem", "{mode} closed file");
        let validation_error = "BNLog 1 BNLog.Logger.SetSyslogOptions";
        assert_eq!(*invalid, validation_error, "{mode}");
        assert_eq!(*invalid_pen, validation_error, "{mode}");
        assert!(
            default.starts_with("<11>1 ")
                && default.ends_with(" host app - APP.Store.42 - line break"),
            "{mode}: {default}"
        );
        let fields = r#"[error@32473 domain="APP.Store" code="42" operation="put\"\\\]""#;
        assert!(
            structured.starts_with("<131>1 ")
                && structured.ends_with(&format!(" host app - APP.Store.42 {fields}] line break")),
            "{mode}: {structured}"
        );
        assert!(
            plain.starts_with("<134>1 ") && plain.ends_with(" host app - - - plain"),
            "{mode}: {plain}"
        );
        assert!(
            disclosed.ends_with(&format!(r#"{fields} cause="private"] line break"#)),
            "{mode}: {disclosed}"
        );
        let prefix = format!(" host app - {}.7 ", "_".repeat(30));
        let emoji = "😀".repeat(256);
        let data = format!(
            r#"[error@32473 domain="{emoji}" code="7" operation="{emoji}" cause="{emoji}"] "#
        );
        let tail = bounded.split_once(&prefix).expect("bounded MSGID").1;
        let message = tail.strip_prefix(&data).expect("complete structured data");
        assert!(
            (65_533..=65_536).contains(&bounded.len()),
            "{mode}: {} bytes",
            bounded.len()
        );
        assert!(
            message.chars().all(|ch| ch == '😀'),
            "{mode}: complete message scalars"
        );
    }
}

fn net_program(udp_port: u16, tcp_port: u16) -> String {
    format!(
        r#"IMPORT BNLog AS Log
IMPORT HOST.Net AS Net

FUNCTION Start() AS VOID
    // Facility 0 valid, -1 invalid, and rejected SetSyslogOptions keeps prior includeCause.
    LET pipe AS Log.Logger = Log.Logger.ToPipe("app", "host", Log.FORMAT_SYSLOG, Log.PIPE_STDOUT)
    LET ok0 AS VOID OR Error = pipe.SetSyslogOptions(0, 32473, TRUE)
    PRINT ok0 IS Error
    LET badNeg AS VOID OR Error = pipe.SetSyslogOptions(-1, 999, FALSE)
    PRINT badNeg IS Error
    LET ctrl AS STRING OR Error = CHAR(7)
    IF ctrl IS Error THEN
        RETURN
    END IF
    LET failure AS Error = NEW Error("D\"\\]" + ctrl, 5, "op", "msg", "secret\"\\]" + ctrl)
    pipe.LogError(Log.Level.ERROR, failure)

    // SyslogTimestamp RFC 5424 boundaries: 6 vs 7 fractional digits, case, leap years.
    PRINT Log.FormatSyslog(Log.Level.INFO, "2024-02-29T12:00:00.123456+00:00", "h", "a", "m")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2024-02-29T12:00:00.1234567+00:00", "h", "a", "m")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-02-29T12:00:00Z", "h", "a", "m")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-02-28t12:00:00Z", "h", "a", "m")
    PRINT Log.FormatSyslog(Log.Level.INFO, "2026-02-28T12:00:00z", "h", "a", "m")

    // LogError over real UDP and TCP sinks.
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        RETURN
    END IF
    LET udpEp AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {udp_port})
    IF udpEp IS Error THEN
        RETURN
    END IF
    LET udpLog AS Log.Logger OR Error = Log.Logger.ToSyslogUDP("app", "host", udpEp)
    IF udpLog IS Error THEN
        RETURN
    END IF
    udpLog.SetSyslogOptions(0, 32473, TRUE)
    udpLog.LogError(Log.Level.ERROR, failure)
    udpLog.Close()

    LET tcpEp AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {tcp_port})
    IF tcpEp IS Error THEN
        RETURN
    END IF
    LET tcpLog AS Log.Logger OR Error = Log.Logger.ToSyslogTCP("app", "host", tcpEp, 2000)
    IF tcpLog IS Error THEN
        RETURN
    END IF
    tcpLog.SetSyslogOptions(0, 32473, FALSE)
    tcpLog.LogError(Log.Level.ERROR, failure)
    tcpLog.Close()
END FUNCTION
"#
    )
}

#[test]
fn log_error_over_udp_tcp_options_rollback_and_timestamp_edges() {
    let dir = ScratchDir::new("log-error-net");
    let config = dir.join("bnconfig.toml");
    fs::write(&config, "").expect("write host configuration");

    let udp = UdpSocket::bind("127.0.0.1:0").expect("bind udp listener");
    udp.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set udp timeout");
    let udp_port = udp.local_addr().expect("udp addr").port();

    let tcp = TcpListener::bind("127.0.0.1:0").expect("bind tcp listener");
    let tcp_port = tcp.local_addr().expect("tcp addr").port();

    let program = net_program(udp_port, tcp_port);

    let source = dir.join("main.bn");
    fs::write(&source, &program).expect("write program");
    let static_exe = dir.join(format!("static{}", std::env::consts::EXE_SUFFIX));
    let dynamic_exe = dir.join(format!("dynamic{}", std::env::consts::EXE_SUFFIX));
    for (mode, result) in [
        (
            "static",
            compile_bnc_static(&source, &static_exe, dir.path()),
        ),
        ("dynamic", compile_bnc_dynamic(&source, &dynamic_exe)),
    ] {
        assert!(
            result.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    for mode in ["bni", "static", "dynamic"] {
        let runtime = ScratchDir::new(mode);
        let tcp_accept = tcp.try_clone().expect("clone tcp listener");
        let reader = thread::spawn(move || {
            let (mut stream, _) = tcp_accept.accept().expect("accept tcp");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("set tcp read timeout");
            let mut text = String::new();
            stream.read_to_string(&mut text).expect("read tcp line");
            text
        });
        let result = match mode {
            "bni" => run_bni(&source, runtime.path(), &config),
            "static" => run_executable(&static_exe, runtime.path(), Some(&config)),
            _ => run_executable(&dynamic_exe, runtime.path(), Some(&config)),
        };
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let mut udp_buf = [0_u8; 4096];
        let (udp_len, _) = udp.recv_from(&mut udp_buf).expect("recv udp");
        let udp_line = std::str::from_utf8(&udp_buf[..udp_len]).expect("udp utf8");
        let tcp_line = reader.join().expect("tcp thread");

        let stdout = String::from_utf8(result.stdout).expect("stdout utf8");
        let lines = stdout.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), 8, "{mode}: {stdout}");
        assert_eq!(lines[0], "FALSE", "{mode} facility 0 accepted");
        assert_eq!(lines[1], "TRUE", "{mode} facility -1 rejected");
        let expected_sd_with_cause =
            r#"[error@32473 domain="D\"\\\]?" code="5" operation="op" cause="secret\"\\\]?"] msg"#;
        let expected_sd_no_cause = r#"[error@32473 domain="D\"\\\]?" code="5" operation="op"] msg"#;
        assert!(
            lines[2].starts_with("<3>1 ") && lines[2].ends_with(expected_sd_with_cause),
            "{mode} pipe: {}",
            lines[2]
        );
        assert_eq!(
            lines[3], "<14>1 2024-02-29T12:00:00.123456+00:00 h a - - - m",
            "{mode} valid 32-byte leap timestamp"
        );
        assert_eq!(
            lines[4], "<14>1 - h a - - - m",
            "{mode} 7 frac digits rejected"
        );
        assert_eq!(
            lines[5], "<14>1 - h a - - - m",
            "{mode} non-leap Feb 29 rejected"
        );
        assert_eq!(
            lines[6], "<14>1 - h a - - - m",
            "{mode} lowercase t rejected"
        );
        assert_eq!(
            lines[7], "<14>1 - h a - - - m",
            "{mode} lowercase z rejected"
        );
        assert!(
            udp_line.starts_with("<3>1 ") && udp_line.ends_with(expected_sd_with_cause),
            "{mode} udp: {udp_line}"
        );
        assert!(
            tcp_line.starts_with("<3>1 ")
                && tcp_line.ends_with(&format!("{expected_sd_no_cause}\n")),
            "{mode} tcp: {tcp_line}"
        );
    }
}

/// The largest payload of an IPv4 UDP datagram.
const UDP_PAYLOAD_MAX: usize = 65_507;
/// The cap of a serialized line at every other destination.
const LINE_MAX: usize = 65_536;
const SYSLOG_HEADER: &str = "<14>1 ";
/// The buffers of a system may hold megabytes, written by an unoptimized `bni`.
const STALL_TIMEOUT: Duration = Duration::from_secs(180);

/// Each connection fills until a write fails. The program then tells the
/// receiver over UDP to read, and retries a short record until it is sent.
fn stalled_receiver_program(udp_port: u16, tcp_port: u16) -> String {
    format!(
        r#"IMPORT BNLog AS Log
IMPORT HOST.Net AS Net

FUNCTION Repeat(text AS STRING, doublings AS INTEGER) AS STRING
    LET result AS STRING = text
    FOR i = 1 TO doublings
        result = result + result
    END FOR
    RETURN result
END FUNCTION

FUNCTION Start() AS VOID
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        RETURN
    END IF
    LET udpEp AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {udp_port})
    IF udpEp IS Error THEN
        RETURN
    END IF
    LET tcpEp AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {tcp_port})
    IF tcpEp IS Error THEN
        RETURN
    END IF
    LET signal AS Log.Logger OR Error = Log.Logger.ToSyslogUDP("app", "host", udpEp)
    IF signal IS Error THEN
        RETURN
    END IF
    LET big AS STRING = Repeat("x", 17)
    LET oversized AS VOID OR Error = signal.Info(big)
    PRINT oversized IS Error

    LET log AS Log.Logger OR Error = Log.Logger.ToSyslogTCP("app", "host", tcpEp, 200)
    IF log IS Error THEN
        RETURN
    END IF
    // Four bytes for each scalar fill the buffers of the system with less work.
    LET wide AS STRING = Repeat("😀", 14)
    LET stalled AS BOOLEAN = FALSE
    LET records AS INTEGER = 0
    WHILE NOT stalled AND records < 1000
        LET written AS VOID OR Error = log.Info(wide)
        stalled = written IS Error
        records = records + 1
    END WHILE
    PRINT stalled
    signal.Info("stalled")
    LET sent AS BOOLEAN = FALSE
    LET tries AS INTEGER = 0
    WHILE NOT sent AND tries < 1000
        LET retried AS VOID OR Error = log.Info("after")
        sent = NOT (retried IS Error)
        tries = tries + 1
    END WHILE
    PRINT sent
    log.Info("last")
    log.Close()
    signal.Close()
END FUNCTION
"#
    )
}

#[test]
fn a_syslog_record_stays_whole_in_a_datagram_and_after_a_failed_write() {
    let dir = ScratchDir::new("log-stalled");
    let config = dir.join("bnconfig.toml");
    fs::write(&config, "").expect("write host configuration");
    let udp = UdpSocket::bind("127.0.0.1:0").expect("bind udp listener");
    udp.set_read_timeout(Some(STALL_TIMEOUT))
        .expect("set udp timeout");
    let tcp = TcpListener::bind("127.0.0.1:0").expect("bind tcp listener");
    let source = dir.join("main.bn");
    let program = stalled_receiver_program(
        udp.local_addr().expect("udp addr").port(),
        tcp.local_addr().expect("tcp addr").port(),
    );
    fs::write(&source, program).expect("write program");
    let static_exe = dir.join(format!("static{}", std::env::consts::EXE_SUFFIX));
    let dynamic_exe = dir.join(format!("dynamic{}", std::env::consts::EXE_SUFFIX));
    for result in [
        compile_bnc_static(&source, &static_exe, dir.path()),
        compile_bnc_dynamic(&source, &dynamic_exe),
    ] {
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    for mode in ["bni", "static", "dynamic"] {
        let runtime = ScratchDir::new(mode);
        let listener = tcp.try_clone().expect("clone tcp listener");
        let datagrams = udp.try_clone().expect("clone udp socket");
        let receiver = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept tcp");
            stream
                .set_read_timeout(Some(STALL_TIMEOUT))
                .expect("set tcp read timeout");
            let mut buffer = vec![0_u8; LINE_MAX];
            let mut oversized = None;
            loop {
                let (length, _) = datagrams.recv_from(&mut buffer).expect("recv udp");
                if buffer[..length].ends_with(b" stalled") {
                    break;
                }
                oversized = Some(length);
            }
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).expect("read tcp records");
            // A write may stop inside a scalar.
            (oversized, String::from_utf8_lossy(&bytes).into_owned())
        });
        let result = match mode {
            "bni" => run_bni(&source, runtime.path(), &config),
            "static" => run_executable(&static_exe, runtime.path(), Some(&config)),
            _ => run_executable(&dynamic_exe, runtime.path(), Some(&config)),
        };
        let stdout = String::from_utf8(result.stdout).expect("stdout utf8");
        let [refused, stalled, sent] = stdout.lines().collect::<Vec<_>>()[..] else {
            panic!("{mode}: {stdout}");
        };
        assert_eq!([stalled, sent], ["TRUE", "TRUE"], "{mode}");
        let (oversized, text) = receiver.join().expect("receiver thread");

        // macOS allows a smaller datagram by default and refuses this one.
        if refused == "TRUE" {
            assert_eq!(
                std::env::consts::OS,
                "macos",
                "{mode}: the system refused it"
            );
            assert_eq!(oversized, None, "{mode}");
        } else {
            assert_eq!(oversized, Some(UDP_PAYLOAD_MAX), "{mode}");
        }

        let whole = |record: &str| (LINE_MAX - 3..=LINE_MAX).contains(&record.len());
        let records = text
            .lines()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>();
        for record in &records {
            assert!(record.starts_with(SYSLOG_HEADER), "{mode}: no header");
            assert_eq!(
                record.matches(SYSLOG_HEADER).count(),
                1,
                "{mode}: {} bytes hold more than one record",
                record.len()
            );
        }
        assert!(whole(records[0]), "{mode}: the cap over TCP");
        assert!(
            records[records.len() - 2].ends_with(" - - - after"),
            "{mode}"
        );
        assert!(
            records[records.len() - 1].ends_with(" - - - last"),
            "{mode}"
        );
        #[cfg(unix)]
        assert!(
            records
                .iter()
                .any(|record| record.contains('😀') && !whole(record)),
            "{mode}: no write stopped inside a record, so nothing was proved"
        );
    }
}
