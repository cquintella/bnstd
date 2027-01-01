// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! SDK isolation and symbol-boundary gate for `bn_math`.

use std::fs;

#[allow(dead_code, reason = "shared integration harness")]
mod harness;

const REQUIRED_EXPORTS: &[&str] = &[
    "bn_math_library_info",
    "bn_math_abs",
    "bn_math_acos",
    "bn_math_asin",
    "bn_math_atan",
    "bn_math_atan2",
    "bn_math_ceil",
    "bn_math_cos",
    "bn_math_exp",
    "bn_math_floor",
    "bn_math_fma",
    "bn_math_hypot",
    "bn_math_log",
    "bn_math_log2",
    "bn_math_log10",
    "bn_math_max",
    "bn_math_min",
    "bn_math_pow",
    "bn_math_round",
    "bn_math_sign",
    "bn_math_sin",
    "bn_math_sqrt",
    "bn_math_student_t",
    "bn_math_student_t_pvalue",
    "bn_math_student_t_quantile",
    "bn_math_tan",
    "bn_math_todate",
    "bn_math_tohour",
    "bn_math_totime",
    "bn_math_totimestamp",
    "bn_math_toweekday",
    "bn_math_trunc",
    "bn_math_erf",
    "bn_math_exponential",
    "bn_math_log_sum_exp",
    "bn_math_layer_norm_sizes",
    "bn_math_multiply_rows",
    "bn_math_mat_mul_sizes",
    "bn_math_mean_pool_sizes",
    "bn_math_gelu",
    "bn_math_sigmoid",
    "bn_math_tanh",
    "bn_math_correlation",
    "bn_math_covariance",
    "bn_math_cosine_similarity",
    "bn_math_dot",
    "bn_math_euclidean_distance",
    "bn_math_norm",
    "bn_math_kurtosis",
    "bn_math_mean",
    "bn_math_median",
    "bn_math_mode",
    "bn_math_p_kurtosis",
    "bn_math_p_skewness",
    "bn_math_p_stdev",
    "bn_math_p_variance",
    "bn_math_product",
    "bn_math_quantile",
    "bn_math_quartile1",
    "bn_math_quartile3",
    "bn_math_range",
    "bn_math_skewness",
    "bn_math_stdev",
    "bn_math_sum",
    "bn_math_variance",
    "bn_math_abs_byte",
    "bn_math_abs_float32",
    "bn_math_abs_float64",
    "bn_math_abs_int8",
    "bn_math_abs_int16",
    "bn_math_abs_int32",
    "bn_math_abs_int64",
    "bn_math_abs_uint16",
    "bn_math_abs_uint32",
    "bn_math_abs_uint64",
    "bn_math_max_byte",
    "bn_math_max_byte_vector",
    "bn_math_max_float32",
    "bn_math_max_float32_vector",
    "bn_math_max_float64",
    "bn_math_max_float64_vector",
    "bn_math_max_int8",
    "bn_math_max_int8_vector",
    "bn_math_max_int16",
    "bn_math_max_int16_vector",
    "bn_math_max_int32",
    "bn_math_max_int32_vector",
    "bn_math_max_int64",
    "bn_math_max_int64_vector",
    "bn_math_max_uint16",
    "bn_math_max_uint16_vector",
    "bn_math_max_uint32",
    "bn_math_max_uint32_vector",
    "bn_math_max_uint64",
    "bn_math_max_uint64_vector",
    "bn_math_min_byte",
    "bn_math_min_byte_vector",
    "bn_math_min_float32",
    "bn_math_min_float32_vector",
    "bn_math_min_float64",
    "bn_math_min_float64_vector",
    "bn_math_min_int8",
    "bn_math_min_int8_vector",
    "bn_math_min_int16",
    "bn_math_min_int16_vector",
    "bn_math_min_int32",
    "bn_math_min_int32_vector",
    "bn_math_min_int64",
    "bn_math_min_int64_vector",
    "bn_math_min_uint16",
    "bn_math_min_uint16_vector",
    "bn_math_min_uint32",
    "bn_math_min_uint32_vector",
    "bn_math_min_uint64",
    "bn_math_min_uint64_vector",
    "bn_math_sign_byte",
    "bn_math_sign_float32",
    "bn_math_sign_float64",
    "bn_math_sign_int8",
    "bn_math_sign_int16",
    "bn_math_sign_int32",
    "bn_math_sign_int64",
    "bn_math_sign_uint16",
    "bn_math_sign_uint32",
    "bn_math_sign_uint64",
    "bn_math_acos_float32",
    "bn_math_asin_float32",
    "bn_math_atan_float32",
    "bn_math_atan2_float32",
    "bn_math_ceil_float32",
    "bn_math_cos_float32",
    "bn_math_erf_float32",
    "bn_math_exp_float32",
    "bn_math_floor_float32",
    "bn_math_fma_float32",
    "bn_math_gelu_float32",
    "bn_math_hypot_float32",
    "bn_math_log_float32",
    "bn_math_log2_float32",
    "bn_math_log10_float32",
    "bn_math_pow_float32",
    "bn_math_round_float32",
    "bn_math_sigmoid_float32",
    "bn_math_sin_float32",
    "bn_math_sqrt_float32",
    "bn_math_student_t_float32",
    "bn_math_student_t_pvalue_float32",
    "bn_math_student_t_quantile_float32",
    "bn_math_tan_float32",
    "bn_math_tanh_float32",
    "bn_math_trunc_float32",
];

#[test]
fn runtime_manifests_stay_isolated_from_basicnext_internals() {
    let root = harness::bnstd_root();
    let core_manifest = fs::read_to_string(root.join("libraries/bn_core_math/Cargo.toml"))
        .unwrap_or_else(|e| unreachable!("read bn_core_math/Cargo.toml: {e}"));
    let core_dependencies: Vec<&str> = core_manifest
        .lines()
        .filter(|line| line.contains("basicnext"))
        .collect();
    assert_eq!(
        core_dependencies,
        [r#"bn_core_text = { path = "../../../basicnext/crates/bn_core_text" }"#],
        "bn_core_math may depend only on the owner of civil time"
    );
    let core_lib = fs::read_to_string(root.join("libraries/bn_core_math/src/lib.rs"))
        .unwrap_or_else(|e| unreachable!("read bn_core_math/src/lib.rs: {e}"));
    assert!(
        core_lib.contains("#![forbid(unsafe_code)]"),
        "bn_core_math must forbid unsafe_code"
    );

    let provider_manifest = fs::read_to_string(root.join("libraries/bn_math/Cargo.toml"))
        .unwrap_or_else(|e| unreachable!("read bn_math/Cargo.toml: {e}"));
    let runtime_section = provider_manifest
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
            matches!(dep, "bn_core_math" | "bn_provider_abi"),
            "bn_math runtime dependency `{dep}` violates SDK isolation"
        );
    }
    let abi_manifest = fs::read_to_string(root.join("libraries/bn_provider_abi/Cargo.toml"))
        .unwrap_or_else(|e| unreachable!("read bn_provider_abi/Cargo.toml: {e}"));
    let core_dependencies: Vec<&str> = abi_manifest
        .lines()
        .filter(|line| line.contains("basicnext"))
        .collect();
    assert_eq!(
        core_dependencies,
        [r#"bn_abi_layout = { path = "../../../basicnext/crates/bn_abi_layout" }"#],
        "the shared provider ABI may depend only on the records of the library ABI"
    );
}

#[test]
fn bn_math_artifacts_have_zero_host_owned_symbols_and_all_exports() {
    let (static_lib, shared_lib) = harness::ensure_bn_math_built();
    for (label, path, is_archive) in [
        ("staticlib", &static_lib, true),
        ("cdylib", &shared_lib, false),
    ] {
        bn_provider_test::assert_no_host_owned_symbols(label, path, is_archive);
        let exported = bn_provider_test::defined_exports(path, is_archive);
        for required in REQUIRED_EXPORTS {
            assert!(
                exported.iter().any(|symbol| symbol == required),
                "{label} ({}) missing required export `{required}`",
                path.display()
            );
        }
    }
}

#[test]
fn every_native_member_of_the_resolved_descriptor_is_exported_and_nothing_else() {
    let modules = harness::bnstd_root().join("modules/bn");
    let table = bn_thunk_build::read_resolved_table(
        &modules.join("BNMath.binding"),
        &modules.join("BNMath.bn"),
    )
    .unwrap_or_else(|error| unreachable!("resolve BNMath descriptor: {error}"));
    let mut declared: Vec<&str> = table
        .members
        .values()
        .filter_map(|member| match member {
            bn_ir::binding::MemberBinding::Native(native) => Some(native.symbol.as_str()),
            bn_ir::binding::MemberBinding::Body => None,
        })
        .collect();
    declared.sort_unstable();
    let mut exported: Vec<&str> = REQUIRED_EXPORTS
        .iter()
        .copied()
        .filter(|symbol| *symbol != "bn_math_library_info")
        .collect();
    exported.sort_unstable();
    assert_eq!(
        declared, exported,
        "BNMath.binding native members and bn_math exports differ"
    );
}
