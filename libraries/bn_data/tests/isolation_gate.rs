// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! SDK isolation and symbol-boundary gate for `bn_data`: the provider
//! exports exactly what `BNData.binding` declares, and nothing it holds
//! reaches the core runtime.

use std::fs;

use bn_ir::binding::{HandleBinding, MemberBinding};
use bn_provider_test::{Provider, assert_no_host_owned_symbols, bnstd_root, defined_exports};

const DATA: Provider = Provider::new("bn_data");
const LIBRARY_INFO: &str = "bn_data_library_info";

/// The symbols the resolved descriptor asks of the provider: every native
/// member and every handle destructor.
fn declared_symbols() -> Vec<String> {
    let modules = bnstd_root().join("modules/bn");
    let table = bn_thunk_build::read_resolved_table(
        &modules.join("BNData.binding"),
        &modules.join("BNData.bn"),
    )
    .unwrap_or_else(|error| unreachable!("resolve BNData descriptor: {error}"));
    let mut declared: Vec<String> = table
        .members
        .values()
        .filter_map(|member| match member {
            MemberBinding::Native(native) => Some(native.symbol.clone()),
            MemberBinding::Body => None,
        })
        .collect();
    for HandleBinding::Arc { destructor } in table.handles.values() {
        declared.push(destructor.clone());
    }
    declared.sort_unstable();
    declared.dedup();
    declared
}

#[test]
fn runtime_dependencies_stay_inside_bnstd_and_the_agreed_core_crates() {
    let manifest = fs::read_to_string(bnstd_root().join("libraries/bn_data/Cargo.toml"))
        .unwrap_or_else(|error| unreachable!("read bn_data/Cargo.toml: {error}"));
    let runtime_section = manifest
        .split("[dependencies]")
        .nth(1)
        .and_then(|rest| rest.split('[').next())
        .unwrap_or_default();
    for line in runtime_section.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let dep = trimmed.split('=').next().map(str::trim).unwrap_or_default();
        assert!(
            matches!(dep, "bn_core_data" | "bn_core_math" | "bn_provider_abi"),
            "bn_data runtime dependency `{dep}` violates SDK isolation"
        );
    }
}

#[test]
fn artifacts_have_zero_host_owned_symbols_and_export_every_declared_symbol() {
    let declared = declared_symbols();
    let (static_lib, shared_lib) = DATA.ensure_built();
    for (label, path, is_archive) in [
        ("staticlib", &static_lib, true),
        ("cdylib", &shared_lib, false),
    ] {
        assert_no_host_owned_symbols(label, path, is_archive);
        let exported = defined_exports(path, is_archive);
        for required in declared.iter().map(String::as_str).chain([LIBRARY_INFO]) {
            assert!(
                exported.iter().any(|symbol| symbol == required),
                "{label} ({}) missing required export `{required}`",
                path.display()
            );
        }
    }
}

#[test]
fn the_shared_object_exports_the_declared_symbols_and_nothing_else_of_its_own() {
    let declared = declared_symbols();
    let (_, shared_lib) = DATA.ensure_built();
    let mut own: Vec<String> = defined_exports(&shared_lib, false)
        .into_iter()
        .filter(|symbol| symbol.starts_with("bn_data_") && symbol != LIBRARY_INFO)
        .collect();
    own.sort_unstable();
    own.dedup();
    assert_eq!(own, declared, "bn_data exports and BNData.binding differ");
}
