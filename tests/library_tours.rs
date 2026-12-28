// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Every example of the repository runs in a test: the tours of the libraries
//! written in Basic Next run here, in the three modes, and the table below
//! names the test of each other example.

#![allow(clippy::expect_used, unreachable_pub, reason = "integration tests")]

use bn_provider_test::{
    Provider, ScratchDir, assert_outputs, bn_rt_archive, bnc_bin, bni_bin, bnstd_root,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const EXAMPLES: &str = "examples";
/// The programs of `examples` and the file whose test runs each one.
const TESTED: [(&str, &str); 12] = [
    ("bncrypto_tour.bn", "tests/crypto_programs/crypto_tour.rs"),
    ("bndata_search.bn", "tests/library_tours.rs"),
    ("bndata_search_http.bn", "tests/library_tours.rs"),
    ("bnlog_tour.bn", "tests/library_tours.rs"),
    ("bnmath_embedding.bn", "libraries/bn_math/tests/layers.rs"),
    ("bnmath_tour.bn", "libraries/bn_math/tests/parity.rs"),
    ("bnpallet_console_tour.bn", "tests/library_tours.rs"),
    ("bnstring_tour.bn", "libraries/bn_string/tests/parity.rs"),
    ("bnweb/https_private_ca.bn", "tests/web_extraction.rs"),
    ("bnweb/users_api.bn", "tests/users_api.rs"),
    (
        "serialization/main.bn",
        "libraries/bn_provider_test/tests/json_source_only.rs",
    ),
    ("sqlite.bn", "tests/sqlite_programs/parity.rs"),
];
const ENTRY: &str = "FUNCTION Start(";
/// In two pieces, or this file would hold the mark itself.
const IGNORED: &str = concat!("#[", "ignore");

/// What the BNLog tour prints, with each digit of a time as `0`.
const LOG_TOUR: &str = "\
=== BNLog tour: SYSLOG to stdout pipe ===
<14>1 0000-00-00T00:00:00.000Z local tour - - - hello-pipe
<12>1 0000-00-00T00:00:00.000Z local tour - - - warn-pipe
=== BNLog tour: APACHE access log to a file ===
PASS  apache line logged
PASS  BNLog tour complete
";
/// Before the time of a SYSLOG line: the priority and the version.
const SYSLOG_VERSION: &str = ">1 ";

#[test]
fn the_search_example_reopens_its_database_in_every_mode() {
    let name = "bndata_search.bn";
    let source = bnstd_root().join(EXAMPLES).join(name);
    let scratch = ScratchDir::new("bndata-search-example");
    let sqlite = Provider::new("bn_sqlite").with_companions(&["bn_data", "bn_string"]);
    assert_outputs(
        name,
        sqlite.run_three_modes_with_arguments(&scratch, name, &source, &["notes.sqlite"]),
        "One. \n",
    );
}

#[test]
fn the_http_search_example_requires_a_model_server_url() {
    let name = "bndata_search_http.bn";
    let source = bnstd_root().join(EXAMPLES).join(name);
    let scratch = ScratchDir::new("bndata-search-http-example");
    let client = Provider::new("bn_web").with_companions(&[
        "bn_data",
        "bn_string",
        "bn_crypto",
        "bn_dispatch",
    ]);
    let (bni, compiled, dynamic) = client.run_three_modes_in(&scratch, name, &source);
    for output in [bni, compiled, dynamic] {
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(
            String::from_utf8(output.stdout)
                .expect("UTF-8 usage")
                .replace("\r\n", "\n"),
            "Usage: bndata_search_http <embeddings URL>\n",
        );
        assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    }
}

/// The commands that run `example` from `scratch`: `bni`, and the programs that
/// `bnc` builds with the libraries linked in and loaded.
fn three_modes(example: &str, scratch: &ScratchDir) -> [(&'static str, Command); 3] {
    let modules = bnstd_root().join("modules/bn");
    let source = bnstd_root().join(EXAMPLES).join(example);
    let mut interpreter = Command::new(bni_bin());
    interpreter
        .args(["run", "--module-path"])
        .arg(&modules)
        .arg(&source);
    let native = |name: &str, options: &[&str]| {
        let program = scratch.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let built = Command::new(bnc_bin())
            .current_dir(scratch.path())
            .env_remove("BN_LIBRARY_PATH")
            .env("BN_RT_LIB", bn_rt_archive())
            .arg("--module-path")
            .arg(&modules)
            .args(options)
            .arg(&source)
            .arg("-o")
            .arg(&program)
            .output()
            .expect("run bnc");
        assert!(
            built.status.success(),
            "{example} {name}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        Command::new(program)
    };
    let mut modes = [
        ("bni", interpreter),
        ("bnc static", native("static", &[])),
        ("bnc dynamic", native("dynamic", &["--dynamic-libraries"])),
    ];
    for (_, command) in &mut modes {
        command
            .current_dir(scratch.path())
            .env_remove("BN_LIBRARY_PATH");
    }
    modes
}

/// `text` with the digits of the time of each SYSLOG line as `0`.
fn without_times(text: &str) -> String {
    let mut lines = String::new();
    for line in text.lines() {
        if let Some((head, rest)) = line.split_once(SYSLOG_VERSION)
            && let Some((time, message)) = rest.split_once(' ')
        {
            let time = time.replace(|digit: char| digit.is_ascii_digit(), "0");
            lines.push_str(&format!("{head}{SYSLOG_VERSION}{time} {message}\n"));
        } else {
            lines.push_str(line);
            lines.push('\n');
        }
    }
    lines
}

#[test]
fn the_bnlog_tour_writes_its_records_in_the_three_modes() {
    let scratch = ScratchDir::new("bnlog-tour");
    for (mode, mut command) in three_modes("bnlog_tour.bn", &scratch) {
        let output = command.output().expect("run the tour");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{mode}: {stderr}");
        assert!(stderr.is_empty(), "{mode}: {stderr}");
        let stdout = String::from_utf8(output.stdout).expect("UTF-8 output");
        assert_eq!(without_times(&stdout), LOG_TOUR, "{mode}");
    }
}

#[cfg(unix)]
#[path = "../../basicnext/tests/support/pty.rs"]
mod pty;

#[cfg(unix)]
mod console {
    use super::{ScratchDir, pty, three_modes};
    use std::io::Read as _;
    use std::os::unix::io::AsRawFd as _;
    use std::process::{Command, Stdio};

    const ROWS: u16 = 24;
    const COLUMNS: u16 = 80;
    /// The screen the tour paints: the banner in the middle of row 2, then what
    /// the terminal answers, each text in its color of the 256.
    const SCREEN: &str = concat!(
        "\x1b[?25l\x1b[48;5;17m\x1b[2J\x1b[H\x1b[38;5;231m",
        "\x1b[38;5;220m\x1b[2;29HBNPallet + HOST.Console\x1b[38;5;231m",
        "\x1b[38;5;51m\x1b[4;2HWindow: 80x24 | Colors: 256\x1b[38;5;231m",
        "\x1b[38;5;120m\x1b[5;2HRe-exported color match: TRUE\x1b[38;5;231m",
        "\x1b[38;5;226m\x1b[7;2HReadAt banner start: B\x1b[38;5;231m",
        "\x1b[?25h\r\n\x1b[0m",
    );

    #[allow(unsafe_code, reason = "sets the size of a terminal")]
    fn on_a_terminal(mut command: Command) -> (bool, String) {
        let (mut master, slave) = pty::open_pair();
        let size = libc::winsize {
            ws_row: ROWS,
            ws_col: COLUMNS,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: an open terminal and an initialized size.
        let set = unsafe { libc::ioctl(slave.as_raw_fd(), libc::TIOCSWINSZ, &raw const size) };
        assert_eq!(set, 0, "TIOCSWINSZ: {}", std::io::Error::last_os_error());
        command
            .env("TERM", "xterm-256color")
            .env_remove("COLORTERM")
            .env_remove("NO_COLOR")
            .stdin(Stdio::from(slave.try_clone().expect("clone the slave")))
            .stdout(Stdio::from(slave))
            .stderr(Stdio::inherit());
        let mut child = command.spawn().expect("run the tour on a terminal");
        // The last copies of the slave are the child's: the read ends with it.
        drop(command);
        let mut screen = Vec::new();
        let mut buffer = [0_u8; 4096];
        // Linux answers EIO when the terminal closes, macOS the end of the file.
        while let Ok(read @ 1..) = master.read(&mut buffer) {
            screen.extend_from_slice(buffer.get(..read).expect("the bytes read"));
        }
        let ended = child.wait().expect("wait for the tour").success();
        (ended, String::from_utf8(screen).expect("UTF-8 output"))
    }

    #[test]
    fn the_bnpallet_tour_paints_the_same_screen_in_the_three_modes() {
        let scratch = ScratchDir::new("bnpallet-tour");
        for (mode, command) in three_modes("bnpallet_console_tour.bn", &scratch) {
            let (ended, screen) = on_a_terminal(command);
            assert!(ended, "{mode}: {screen:?}");
            assert_eq!(screen, SCREEN, "{mode}");
        }
    }
}

fn programs(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).expect("read the examples") {
        let path = entry.expect("read an entry").path();
        if path.is_dir() {
            programs(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "bn")
            && fs::read_to_string(&path)
                .expect("read an example")
                .contains(ENTRY)
        {
            found.push(path);
        }
    }
}

#[test]
fn every_example_has_a_test_that_runs() {
    let root = bnstd_root().join(EXAMPLES);
    let mut found = Vec::new();
    programs(&root, &mut found);
    let found: BTreeSet<String> = found
        .iter()
        .map(|path| {
            let name = path.strip_prefix(&root).expect("an example");
            name.to_string_lossy().replace('\\', "/")
        })
        .collect();
    let tested: BTreeSet<String> = TESTED.iter().map(|(name, _)| (*name).to_owned()).collect();
    assert_eq!(found, tested, "the examples, and those with a test");
    for (example, test) in TESTED {
        let text = fs::read_to_string(bnstd_root().join(test)).expect("read a test");
        let folder = example.trim_end_matches("/main.bn");
        assert!(text.contains(folder), "{test} does not run {example}");
        assert!(
            !text.contains(IGNORED),
            "{test}: a test left out by default does not run {example}"
        );
    }
}
