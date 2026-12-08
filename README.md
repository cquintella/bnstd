# Basic Next standard libraries

This repository holds the extracted Basic Next standard-library modules (`modules/bn/*.bn`), their native ABI binding descriptors (`modules/bn/*.binding`), and their isolated Rust provider libraries (`libraries/`).

## `BNString` (ABI 0 / `binding 2`)

`BNString` is the reference migrated standard library on the Basic Next 0.7 native library ABI (`binding 2`, `abi 0`, `HOST.NativeHandle`):

- `modules/bn/BNString.bn` and `modules/bn/BNString.binding`: public Basic Next contract (`String`, `Tokenizer`, `ToNumber`) backed by bodyless native members and `ALLOCATION_TOO_LARGE` stop declarations.
- `libraries/bn_core_string`: pure safe Rust core (`#![forbid(unsafe_code)]`, zero `basicnext` dependencies) implementing immutable UTF-8 strings, bounded 16 MiB operations, linear-time tokenization, and strict decimal literal parsing (`ToNumber` returning `INTEGER`, `INT64`, `FLOAT`, or `NA`).
- `libraries/bn_string`: isolated `rlib` / `staticlib` / `cdylib` ABI-0 provider (`bn_string_library_info` + C ABI exports) with zero runtime dependencies on `basicnext/` and zero `bn_rt_*` symbols; every `STRING` allocation and ARC handle passes through `bn_host_v1`.

## `BNMath`

`BNMath` lives in `modules/bn/BNMath.bn` and `libraries/bn_math`. Classic `VAL(text AS STRING) AS FLOAT` moved to the Basic Next language core (alongside `STR` and `LEN`) and is no longer exported by `BNMath`.

## Building and testing

Build the core prerequisites from the sibling `basicnext/` checkout first:

```sh
(cd ../basicnext && bash scripts/build-test-prereqs.sh)
```

Build and test the isolated `BNString` crates (debug + release `staticlib` and `cdylib`, isolation gate, 3-mode parity across `bni`, static `bnc`, and `bnc --dynamic-libraries`, dynamic loader security checks, and linear-time performance checks):

```sh
cargo build -p bn_string
cargo build -p bn_string --release
cargo test -p bn_core_string -p bn_string
cargo test -p bn_string --release --test performance
```

## Staging and inventory

Stage module files with `bash scripts/stage-home.sh <core-root> <home>`. It combines remaining core modules and extracted source modules under `share/bn/modules/bn`; set `BN_HOME` to that home when running examples. For dynamically loaded native providers (`bni run` and `bnc --dynamic-libraries`), place the built shared object under an authorized `<root>/<os>-<arch>/` directory listed in `host.libraries.native_roots` in `bnconfig.toml`.

`inventory/members.tsv` tracks declarations still in the core; `inventory/migrated-members.tsv` tracks extracted declarations. `inventory/assets.txt` records the original asset paths for migration tracing.
