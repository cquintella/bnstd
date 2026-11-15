use std::{
    fs,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The production Rust sources under `directories`: test files and the
/// `#[cfg(test)]` tail of a file are skipped.
fn sources(directories: &[&str]) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for directory in directories {
        collect(&root().join(directory), &mut files);
    }
    files.sort();
    files
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            if name == "tests.rs" || name.ends_with("_tests.rs") {
                return None;
            }
            let text = fs::read_to_string(&path).ok()?;
            let production = text
                .find("\n#[cfg(test)]")
                .map_or(text.as_str(), |end| &text[..end]);
            let relative = path
                .strip_prefix(root())
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            Some((relative, production.to_string()))
        })
        .collect()
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "tests") {
                continue;
            }
            collect(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

/// The `BNWeb` adapters: the interpreter provider and the C ABI of the
/// native side. They convert handles and values; the transfer rules live in
/// the provider core (`libraries/bn_web/src/web`, `http`).
const WEB_ADAPTERS: &[&str] = &[
    "libraries/bn_lib_web/src",
    "libraries/bn_web/src/web_abi",
    "libraries/bn_web/src/web_abi.rs",
];

/// Marks of a transfer rule written in an adapter: a multipart body, a
/// header merge, a `maximum` comparison, a form file read, a default policy.
const WEB_RULE_MARKERS: &[&str] = &[
    "Content-Disposition",
    "multipart/form-data",
    "eq_ignore_ascii_case(\"content-type\")",
    "maximum > 0",
    "> maximum",
    "read_form_file",
    "EgressPolicy::default()",
];

/// `path: marker` for every rule marker in the given sources.
fn web_rules_in(files: &[(String, String)]) -> Vec<String> {
    files
        .iter()
        .flat_map(|(path, text)| {
            WEB_RULE_MARKERS
                .iter()
                .filter(|marker| text.contains(**marker))
                .map(move |marker| format!("{path}: {marker}"))
        })
        .collect()
}

/// Sources of directories and single files alike.
fn adapter_sources(entries: &[&str]) -> Vec<(String, String)> {
    let (files, directories): (Vec<&str>, Vec<&str>) = entries.iter().partition(|entry| {
        Path::new(entry)
            .extension()
            .is_some_and(|extension| extension == "rs")
    });
    let mut found = sources(&directories);
    for file in files {
        let path = root().join(file);
        let text = fs::read_to_string(&path).expect("read an adapter source");
        let end = text.find("#[cfg(test)]\nmod ").unwrap_or(text.len());
        found.push(((*file).to_owned(), text[..end].to_owned()));
    }
    found
}

#[test]
fn web_adapters_hold_no_transfer_rule() {
    let found = web_rules_in(&adapter_sources(WEB_ADAPTERS));
    assert_eq!(
        found,
        Vec::<String>::new(),
        "a transfer rule in a BNWeb adapter; move it to the provider core"
    );
}

#[test]
fn a_planted_transfer_rule_in_an_adapter_is_found() {
    let files = vec![(
        "planted.rs".to_owned(),
        "let part = \"Content-Disposition: form-data\";\nif body.len() > maximum {}\n".to_owned(),
    )];
    assert_eq!(
        web_rules_in(&files),
        ["planted.rs: Content-Disposition", "planted.rs: > maximum"]
    );
}
