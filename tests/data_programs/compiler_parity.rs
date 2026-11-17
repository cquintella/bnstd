use super::support::{TestDir, bni, compile_native, run, workspace_root};
use std::fs;
use std::process::Command;
use std::time::Duration;

const PROCESS_TIMEOUT: Duration = Duration::from_secs(30);

fn valid_fixture(name: &str) -> std::path::PathBuf {
    workspace_root().join("tests/fixtures").join(name)
}

fn execute(mut command: Command, input: Option<&[u8]>) -> super::support::ProcessOutput {
    run(&mut command, input, PROCESS_TIMEOUT).expect("run child process")
}

fn execute_artifact(
    artifact: &std::path::Path,
    args: &[&str],
    input: Option<&[u8]>,
) -> super::support::ProcessOutput {
    let mut command = Command::new(artifact);
    command.args(args);
    execute(command, input)
}

fn interpret(source: &std::path::Path, input: Option<&[u8]>) -> super::support::ProcessOutput {
    let mut command = bni();
    command.args(["run".as_ref(), source.as_os_str()]);
    execute(command, input)
}

fn assert_success(output: &super::support::ProcessOutput, context: &str) {
    assert!(
        output.status.success(),
        "{context}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn csv_audit_cases_match_native_and_interpreter() {
    let path = valid_fixture("build-csv-audit.bn");
    let directory = TestDir::new("csv-audit").expect("create CSV directory");
    let artifact = compile_native(&path, &directory);
    let csv = directory.join("data.csv");
    let cases: [(&str, &str, &[u8]); 7] = [
        ("\"é,quoted\",\n", "no-header", "1 2\né,quoted\n".as_bytes()),
        ("", "no-header", b"0 0\n"),
        ("Column1,b\n", "header", b"0 2\n"),
        ("a,b\n1\n", "header", b"csv-error\n"),
        ("a,b\n1,2,3\n", "header", b"csv-error\n"),
        ("a,a\n1,2\n", "header", b"csv-error\n"),
        ("a\n\"unfinished", "header", b"csv-error\n"),
    ];
    for (content, mode, expected) in cases {
        fs::write(&csv, content).expect("write CSV fixture");
        let interpreted = execute(
            {
                let mut cmd = bni();
                cmd.args(["run"]).arg(&path).arg("--").arg(&csv).arg(mode);
                cmd
            },
            None,
        );
        let compiled = execute_artifact(
            &artifact,
            &[csv.to_str().expect("UTF-8 CSV path"), mode],
            None,
        );
        assert_success(&interpreted, content);
        assert_success(&compiled, content);
        assert_eq!(interpreted.stdout, expected, "{content:?}");
        assert_eq!(compiled.stdout, expected, "{content:?}");
    }
}

#[test]
fn slice_rejects_huge_counts_without_materializing_indices() {
    let path = valid_fixture("build-slice-audit.bn");
    let directory = TestDir::new("slice-audit").expect("create slice directory");
    let artifact = compile_native(&path, &directory);
    let interpreted = interpret(&path, None);
    let compiled = execute_artifact(&artifact, &[], None);
    for output in [&interpreted, &compiled] {
        assert_success(output, "slice audit");
        assert_eq!(output.stdout, b"TRUE\nTRUE\n20\n");
    }
}
