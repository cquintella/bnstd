use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{
        Condvar, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use serde_json::json;
static UNIQUE_ID: AtomicU64 = AtomicU64::new(0);

/// `path` without the `\\?\` that `canonicalize` puts before a Windows path. A
/// script that Git Bash runs receives such a path without its backslashes.
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_str().and_then(|text| text.strip_prefix(r"\\?\"));
    text.map(PathBuf::from).unwrap_or(path)
}

#[derive(Debug)]
pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn new(label: &str) -> io::Result<Self> {
        // Canonical: staging refuses a destination that crosses a symbolic
        // link, and the macOS temporary folder is reached through one.
        let root = plain(env::temp_dir().canonicalize()?);
        loop {
            let id = UNIQUE_ID.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("basicnext-{label}-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn join(&self, path: impl AsRef<Path>) -> PathBuf {
        self.path.join(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug)]
pub struct ProcessOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    pub failure_artifact: Option<PathBuf>,
}

impl ProcessOutput {
    pub fn accept_expected_status(&mut self) {
        if let Some(path) = self.failure_artifact.take() {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn run(
    command: &mut Command,
    input: Option<&[u8]>,
    timeout: Duration,
) -> io::Result<ProcessOutput> {
    let command_line: Vec<String> = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|item| item.to_string_lossy().into_owned())
        .collect();

    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    if input.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }

    let mut child = command.spawn()?;
    let mut stdout = child
        .stdout
        .take()
        .expect("stdout is piped before spawning the child");
    let mut stderr = child
        .stderr
        .take()
        .expect("stderr is piped before spawning the child");
    let stdout_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let stderr_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).map(|_| bytes)
    });

    if let Some(bytes) = input {
        let mut stdin = child
            .stdin
            .take()
            .expect("stdin is piped when input bytes are provided");
        stdin.write_all(bytes)?;
    }

    let deadline = std::time::Instant::now() + timeout;
    let wake = Condvar::new();
    let lock = Mutex::new(());
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break None;
        }
        let guard = lock
            .lock()
            .map_err(|_| io::Error::other("wait lock poisoned"))?;
        drop(
            wake.wait_timeout(guard, remaining.min(Duration::from_millis(20)))
                .map_err(|_| io::Error::other("wait lock poisoned"))?,
        );
    };
    let (status, timed_out) = if let Some(status) = status {
        (status, false)
    } else {
        child.kill()?;
        (child.wait()?, true)
    };
    let stdout = stdout_reader
        .join()
        .map_err(|_| io::Error::other("stdout reader thread panicked"))??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| io::Error::other("stderr reader thread panicked"))??;

    let failure_artifact = if timed_out || !status.success() {
        Some(retain_failure(
            &command_line,
            status,
            timed_out,
            timeout,
            &stdout,
            &stderr,
        )?)
    } else {
        None
    };

    Ok(ProcessOutput {
        status,
        stdout,
        stderr,
        timed_out,
        failure_artifact,
    })
}

fn retain_failure(
    command: &[String],
    status: ExitStatus,
    timed_out: bool,
    timeout: Duration,
    stdout: &[u8],
    stderr: &[u8],
) -> io::Result<PathBuf> {
    let directory = env::var_os("BN_FAILURE_ARTIFACT_DIR")
        .map_or_else(|| workspace_root().join("target/bn-diff"), PathBuf::from);
    fs::create_dir_all(&directory)?;
    let id = UNIQUE_ID.fetch_add(1, Ordering::Relaxed);
    let path = directory.join(format!("bn-diff-{}-{id}.json", std::process::id()));
    let report = json!({
        "command": command,
        "status": if timed_out { "timeout" } else { "failed" },
        "returncode": status.code(),
        "timeout_ms": timeout.as_millis(),
        "stdout": String::from_utf8_lossy(stdout),
        "stderr": String::from_utf8_lossy(stderr),
    });
    fs::write(&path, serde_json::to_vec_pretty(&report)?)?;
    Ok(path)
}

pub fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// `bni` or `bnc` (`prerequisites::executable`).
pub fn executable_path(name: &str) -> PathBuf {
    if name == "bni" {
        return PathBuf::from(env!("CARGO_BIN_EXE_bni-stdlib"));
    }
    env::var_os("BN_COMPILER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            workspace_root()
                .join("../basicnext/target/debug")
                .join(format!("{name}{}", env::consts::EXE_SUFFIX))
        })
}

/// A runtime archive (`prerequisites::archive`).
pub fn runtime_archive(library: &str) -> PathBuf {
    let file_name = if cfg!(windows) {
        format!("{library}.lib")
    } else {
        format!("lib{library}.a")
    };
    workspace_root()
        .join("../basicnext/target/debug")
        .join(file_name)
}

pub(super) fn bash_program() -> PathBuf {
    if !cfg!(windows) {
        return PathBuf::from("bash");
    }
    let on_path = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|directory| {
            !directory
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("system32")
        })
        .map(|directory| directory.join("bash.exe"))
        .find(|candidate| candidate.is_file());
    on_path
        .or_else(|| {
            let output = Command::new("git").arg("--exec-path").output().ok()?;
            let exec_path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
            let git_bash = exec_path.ancestors().nth(3)?.join("bin").join("bash.exe");
            git_bash.is_file().then_some(git_bash)
        })
        .unwrap_or_else(|| PathBuf::from("bash"))
}

fn path_stamp(path: &Path) -> String {
    match fs::metadata(path) {
        Ok(meta) => {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            format!("{}:{modified}:{}", path.display(), meta.len())
        }
        Err(_) => format!("{}:missing", path.display()),
    }
}

fn distribution_stamp() -> String {
    let mut parts = vec![
        path_stamp(&executable_path("bni")),
        path_stamp(&executable_path("bnc")),
    ];
    let std_archive = if cfg!(windows) {
        workspace_root().join("target/debug/bn_std.lib")
    } else {
        workspace_root().join("target/debug/libbn_std.a")
    };
    parts.push(path_stamp(&std_archive));
    if let Ok(entries) = fs::read_dir(workspace_root().join("modules/bn")) {
        let mut names: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        names.sort();
        for p in names {
            parts.push(path_stamp(&p));
        }
    }
    parts.join("\n")
}

fn staged_home() -> &'static PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let target_dir = workspace_root().join("target");
        fs::create_dir_all(&target_dir).expect("create target dir");
        let directory = target_dir.join("test-staged-home");
        let lock_dir = target_dir.join("test-staged-home.lock");
        while fs::create_dir(&lock_dir).is_err() {
            thread::sleep(Duration::from_millis(25));
        }
        struct LockGuard(PathBuf);
        impl Drop for LockGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir(&self.0);
            }
        }
        let _guard = LockGuard(lock_dir);

        let stamp = distribution_stamp();
        let stamp_file = directory.join(".stamp");
        if directory.is_dir() && fs::read_to_string(&stamp_file).ok().as_deref() == Some(&stamp) {
            return directory;
        }

        let staging = target_dir.join(format!("test-staged-home-staging-{}", std::process::id()));
        let _ = fs::remove_dir_all(&staging);
        let script = workspace_root().join("scripts/stage-home.sh");
        let core = workspace_root().join("../basicnext");
        let status = Command::new(bash_program())
            .arg(script.to_string_lossy().replace('\\', "/"))
            .arg(core.to_string_lossy().replace('\\', "/"))
            .arg(staging.to_string_lossy().replace('\\', "/"))
            .status()
            .expect("stage distribution");
        assert!(status.success(), "staging distribution failed");
        let _ = fs::remove_dir_all(&directory);
        fs::rename(&staging, &directory).expect("activate staged home");
        fs::write(&stamp_file, &stamp).expect("write staged home stamp");
        directory
    })
}

pub fn bni() -> Command {
    let mut command = Command::new(executable_path("bni"));
    command.env("BN_HOME", staged_home());
    command
}

pub fn bnc() -> Command {
    let mut command = Command::new(executable_path("bnc"));
    command.env("BN_HOME", staged_home());
    command
}

pub fn compile_native(source: impl AsRef<Path>, directory: &TestDir) -> PathBuf {
    let artifact = directory.join(format!("program{}", env::consts::EXE_SUFFIX));
    let output = run(
        bnc().current_dir(directory.path()).args([
            source.as_ref().as_os_str(),
            "-o".as_ref(),
            artifact.as_os_str(),
        ]),
        None,
        Duration::from_secs(30),
    )
    .expect("run bnc");
    assert!(
        output.status.success(),
        "bnc failed for {}:\n{}",
        source.as_ref().display(),
        String::from_utf8_lossy(&output.stderr)
    );
    artifact
}

/// Runs `source` (either a `.bn` path relative to `workspace_root()` or inline
/// BN source text) on both `bni` and `bnc`, checks identical `stdout`/`stderr`
/// (and that both exit 0 with zero live ARC/library handles at exit), and
/// optionally checks `stdout` against `expected`.
pub fn dual_parity(source: &str, expected: Option<&str>) {
    let dir = TestDir::new("dual-parity").expect("create parity dir");
    let source_path = {
        let candidate = workspace_root().join(source);
        if candidate.is_file() {
            candidate
        } else {
            let inline_path = dir.join("main.bn");
            fs::write(&inline_path, source).expect("write inline parity source");
            inline_path
        }
    };
    let interpreted = run(
        bni().args(["run".as_ref(), source_path.as_os_str()]),
        None,
        Duration::from_secs(30),
    )
    .expect("run bni");
    assert!(
        interpreted.status.success(),
        "bni failed for {source} (status {:?}):\n{}",
        interpreted.status.code(),
        String::from_utf8_lossy(&interpreted.stderr)
    );
    let artifact = compile_native(&source_path, &dir);
    let compiled = run(&mut Command::new(&artifact), None, Duration::from_secs(30))
        .expect("run compiled artifact");
    assert!(
        compiled.status.success(),
        "bnc failed for {source} (status {:?}):\n{}",
        compiled.status.code(),
        String::from_utf8_lossy(&compiled.stderr)
    );
    assert_eq!(
        compiled.stdout, interpreted.stdout,
        "stdout mismatch for {source}"
    );
    assert_eq!(
        compiled.stderr, interpreted.stderr,
        "stderr mismatch for {source}"
    );
    let interp_err = String::from_utf8_lossy(&interpreted.stderr);
    let comp_err = String::from_utf8_lossy(&compiled.stderr);
    assert!(
        !interp_err.contains("INVALID_IR") && !comp_err.contains("INVALID_IR"),
        "live handle / ARC invariant failure at exit for {source}"
    );
    if let Some(expected_stdout) = expected {
        assert_eq!(
            String::from_utf8_lossy(&interpreted.stdout),
            expected_stdout,
            "unexpected stdout for {source}"
        );
    }
}

#[macro_export]
macro_rules! assert_dual_parity {
    ($source:expr, $expected:expr $(,)?) => {
        $crate::support::dual_parity($source, Some($expected))
    };
    ($source:expr $(,)?) => {
        $crate::support::dual_parity($source, None)
    };
}

/// Runs git in `directory` with a fixed identity and no signing, so tests
/// can commit in scratch repositories; panics when git fails.
pub fn git(directory: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .current_dir(directory)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(arguments)
        .output()
        .expect("run git");
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
}
