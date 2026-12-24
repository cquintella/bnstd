// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Every line of `language/0.7/bndispatch.md` that states a rule is named by a
//! `Contract:` comment of a `contract_*` test, and every such comment names a
//! line that exists.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "reads the contract of this library"
)]

use std::collections::BTreeSet;
use std::path::PathBuf;

const SUITES: [&str; 7] = [
    include_str!("contract_await.rs"),
    include_str!("contract_queue.rs"),
    include_str!("contract_sync.rs"),
    include_str!("contract_sharing.rs"),
    include_str!("contract_errors.rs"),
    include_str!("contract_memory.rs"),
    include_str!("contract_trap.rs"),
];

/// The words of a paragraph that name it.
const PARAGRAPH_WORDS: usize = 5;

/// The name of each rule: the first cell of a table row, the bold label of a
/// list item, or the first words of a paragraph.
fn rules(contract: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut lines = contract.lines().peekable();
    let mut fenced = false;
    let mut continues = false;
    while let Some(line) = lines.next() {
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.starts_with('#') || line.is_empty() {
            continues = false;
            continue;
        }
        if let Some(row) = line.strip_prefix("| ") {
            let header = lines.peek().is_some_and(|next| next.starts_with("| ---"));
            if !header && !row.starts_with("---") {
                let cell = row.split(" | ").next().unwrap_or(row);
                found.insert(cell.trim().to_owned());
            }
            continue;
        }
        if let Some(item) = line.strip_prefix("- **") {
            found.insert(item.split("**").next().unwrap_or(item).to_owned());
            continues = true;
            continue;
        }
        if !continues {
            let words: Vec<&str> = line.split_whitespace().take(PARAGRAPH_WORDS).collect();
            found.insert(words.join(" "));
        }
        continues = true;
    }
    found
}

#[test]
fn every_line_of_the_contract_has_a_test() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../language/0.7/bndispatch.md");
    let rules = rules(&std::fs::read_to_string(path).expect("read bndispatch.md"));
    let named: BTreeSet<String> = SUITES
        .iter()
        .flat_map(|suite| suite.lines())
        .filter_map(|line| line.trim().strip_prefix("/// Contract: "))
        .map(str::to_owned)
        .collect();
    let missing: Vec<_> = rules.difference(&named).collect();
    let unknown: Vec<_> = named.difference(&rules).collect();
    assert!(missing.is_empty(), "rules without a test: {missing:#?}");
    assert!(unknown.is_empty(), "tests of no rule: {unknown:#?}");
}
