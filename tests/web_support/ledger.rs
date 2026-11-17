use std::{collections::BTreeSet, fs, path::Path, process::Command};

pub fn check(target: &str) {
    let ledger = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../basicnext/tests/migration-ledger.csv"),
    )
    .expect("migration ledger");
    #[allow(unused_mut)]
    let mut expected: BTreeSet<_> = ledger
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split("\",\"").collect();
            (fields.len() >= 7 && fields[4] == target).then(|| fields[5].to_owned())
        })
        .collect();
    #[cfg(not(unix))]
    expected.retain(|name| {
        !name.contains(
            "web_static_policy::a_static_mount_refuses_a_fifo_and_paths_outside_the_read_root",
        ) && !name
            .contains("crypto_handle_release::a_compiled_loop_of_crypto_handles_keeps_memory_flat")
            && !name.contains(
                "compress_policy::bncompress_never_writes_through_a_symlink_on_both_backends",
            )
            && !name.contains(
                "library_handle_release::a_compiled_loop_of_library_handles_keeps_memory_flat",
            )
    });
    let output = Command::new(std::env::current_exe().expect("test executable"))
        .args(["--list", "--format", "terse"])
        .output()
        .expect("list tests");
    assert!(output.status.success());
    let actual: BTreeSet<_> = String::from_utf8(output.stdout)
        .expect("UTF-8 test list")
        .lines()
        .filter_map(|line| line.strip_suffix(": test"))
        .filter(|name| *name != "migrated_tests_match_the_ledger")
        .map(|name| format!("bnstandardlibs::test/{target}::{name}"))
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(actual, expected, "migrated test identity drift");
}
