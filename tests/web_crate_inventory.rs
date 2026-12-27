use std::{collections::BTreeSet, fs, path::Path};

fn scan_crate_tests_in_dir(
    directory: &Path,
    crate_name: &str,
    found: &mut BTreeSet<(String, String)>,
) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if path.is_dir() {
            scan_crate_tests_in_dir(&path, crate_name, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let mut pending_test = false;
            let mut paren_bracket_depth: usize = 0;
            for line in content.lines() {
                let mut trimmed = line.trim();
                if let Some(after) = trimmed.strip_prefix("#[test]") {
                    pending_test = true;
                    trimmed = after.trim();
                } else if trimmed.contains("#[test]") {
                    pending_test = true;
                }
                if pending_test {
                    for c in trimmed.chars() {
                        if c == '[' || c == '(' {
                            paren_bracket_depth += 1;
                        } else if c == ']' || c == ')' {
                            paren_bracket_depth = paren_bracket_depth.saturating_sub(1);
                        }
                    }
                    if paren_bracket_depth > 0
                        || trimmed.starts_with('#')
                        || trimmed.starts_with(']')
                        || trimmed.starts_with(')')
                        || trimmed.ends_with(']')
                    {
                        continue;
                    }
                    if let Some(rest) = trimmed
                        .strip_prefix("fn ")
                        .or_else(|| trimmed.strip_prefix("async fn "))
                        .or_else(|| trimmed.strip_prefix("pub fn "))
                        .or_else(|| trimmed.strip_prefix("pub(crate) fn "))
                    {
                        let fn_name = rest
                            .split(|c: char| !c.is_alphanumeric() && c != '_')
                            .next()
                            .unwrap_or_default();
                        if !fn_name.is_empty() && fn_name != "refuse" {
                            found.insert((crate_name.to_owned(), fn_name.to_owned()));
                        }
                        pending_test = false;
                    } else if !trimmed.is_empty()
                        && !trimmed.starts_with("//")
                        && !trimmed.starts_with("/*")
                        && !trimmed.starts_with('*')
                    {
                        pending_test = false;
                    }
                }
            }
        }
    }
}

#[test]
fn moved_crate_tests_match_the_ledger() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ledger = fs::read_to_string(root.join("../basicnext/tests/migration-ledger.csv"))
        .expect("migration ledger");
    let mut expected = BTreeSet::new();
    for line in ledger.lines().skip(1) {
        let fields: Vec<_> = line.split("\",\"").collect();
        if fields.len() < 7 || fields[2] != "crate" || fields[4] != "external-crate" {
            continue;
        }
        let parts: Vec<_> = fields[5].split("::").collect();
        if parts[0] == "bn_web" {
            expected.insert((
                parts[0].to_owned(),
                parts.last().expect("test name").to_string(),
            ));
        }
    }
    let mut actual = BTreeSet::new();
    // The ledger names one crate; its logic and its ABI are two.
    scan_crate_tests_in_dir(&root.join("libraries/bn_core_web"), "bn_web", &mut actual);
    scan_crate_tests_in_dir(&root.join("libraries/bn_web"), "bn_web", &mut actual);
    assert!(!expected.is_empty(), "no external crate identities");
    assert_eq!(actual, expected, "external crate test identity drift");
}
