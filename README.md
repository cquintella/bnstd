# Basic Next standard libraries

This repository holds the extracted Basic Next standard-library modules (`modules/bn/*.bn`), their native ABI binding descriptors (`modules/bn/*.binding`), and their isolated Rust provider libraries (`libraries/`).

Repository: https://github.com/cquintella/bnstd (renamed from `bnstandardlibs` on 2026-12-11; the Cargo package keeps the name `bnstandardlibs`).

## Normative contracts

Each library's API and behaviour are a versioned contract owned by this repository: `language/0.7/<library>.md` is its normative home, and `modules/bn/<Library>.bn` its module. The Basic Next language specification (`basicnext/language/0.7/`) defines syntax, types, execution and native-library integration; it cites these contracts only for integration, and a library contract never defines a core-language rule.

## `BNString` (ABI 0 / `binding 2`)

`BNString` is the reference migrated standard library on the Basic Next 0.7 native library ABI (`binding 2`, `abi 0`, `HOST.NativeHandle`):

- `modules/bn/BNString.bn` and `modules/bn/BNString.binding`: public Basic Next contract (`String`, `Tokenizer`, `Chunker`, `ToNumber`) backed by bodyless native members and `ALLOCATION_TOO_LARGE` stop declarations.
- `libraries/bn_core_string`: pure safe Rust core (`#![forbid(unsafe_code)]`, zero `basicnext` dependencies) implementing immutable UTF-8 strings, bounded 16 MiB operations, linear-time tokenization, the pieces of a text (for `Chunker`, and for `Data.Chunks` of `bn_data`), and strict decimal literal parsing (`ToNumber` returning `INTEGER`, `INT64`, `FLOAT`, or `NA`).
- `libraries/bn_string`: isolated `rlib` / `staticlib` / `cdylib` ABI-0 provider (`bn_string_library_info` + C ABI exports) with zero runtime dependencies on `basicnext/` and zero `bn_rt_*` symbols; every `STRING` allocation and ARC handle passes through `bn_host_v1`.

## `BNLog` (pure Basic Next)

`BNLog` is implemented in pure Basic Next (`modules/bn/BNLog.bn`, contract `language/0.7/bnlog.md`) over `HOST.Clock`, `HOST.FileSystem`, `HOST.Net`, and standard streams (`PRINT`/`EPRINT`):

- Supports the 8 standard RFC 5424 levels (`Level.EMERG`..`Level.DEBUG`), `FORMAT_SYSLOG` (RFC 5424), and `FORMAT_APACHE` (Apache Combined Log Format with query/fragment URL redaction).
- Destinations: `Logger.ToFile` (regular files and named pipes), `Logger.ToPipe` (`PIPE_STDOUT`/`PIPE_STDERR`), `Logger.ToSyslogUDP`, and `Logger.ToSyslogTCP`.
- The pure-BN parity suite lives in `libraries/bn_provider_test/tests/log_pure.rs`.

## `BNPallet` and `BNGraphics` (pure Basic Next)

`BNPallet` (`modules/bn/BNPallet.bn`, contract `language/0.7/bnpallet.md`) is a source-only module exporting the 148 CSS Color Module Level 4 named sRGB colors as `UINT32` (`0x00RRGGBB`) constants, directly compatible with `HOST.Console` color methods (`Cls(color)`, `SetForeground(color)`, `PrintAt(col, row, text, color)`). `BNGraphics` (`modules/bn/BNGraphics.bn`, contract `language/0.7/bngraphics.md`) imports and re-exports `BNPallet` as `Color` (`EXPORT IMPORT BNPallet AS Color`).

## `BNMath`

`BNMath` lives in `modules/bn/BNMath.bn` and `libraries/bn_math`. Classic `VAL(text AS STRING) AS FLOAT` moved to the Basic Next language core (alongside `STR` and `LEN`) and is no longer exported by `BNMath`.

## What the libraries use of the core

This repository uses the Basic Next core and the core never uses this repository. Every crate and every path of the core used here is a row of `inventory/core-surface.tsv`, and `tests/core_surface.rs` refuses any other:

- a library that speaks through the library ABI (`bn_web`, `bn_data`, ...) uses the ABI only: no crate of the core at run time;
- a pure `bn_core_*` crate may use the crates listed as `pure`;
- the tools that generate the ABI at build time (`build`), `bni-stdlib` (`distribution`) and the tests (`test`, `path`) have rows of their own.

## Building and testing

Build the core prerequisites from the sibling `basicnext/` checkout first:

```sh
(cd ../basicnext && bash scripts/build-test-prereqs.sh)
```

Build and test the isolated `BNString`, pure-BN `BNLog`, and `BNPallet`/`BNGraphics` suites:

```sh
cargo build -p bn_string
cargo build -p bn_string --release
cargo test -p bn_core_string -p bn_string -p bn_provider_test --test log_pure
cargo test -p bn_string --release --test performance
bash scripts/test-pallet.sh
```

## Staging and inventory

Stage module files with `bash scripts/stage-home.sh <core-root> <home>`. It combines remaining core modules and extracted source modules under `share/bn/modules/bn`; set `BN_HOME` to that home when running examples. For dynamically loaded native providers (`bni run` and `bnc --dynamic-libraries`), place the built shared object under an authorized `<root>/<os>-<arch>/` directory listed in `host.libraries.native_roots` in `bnconfig.toml`.

`inventory/members.tsv` tracks declarations still in the core; `inventory/migrated-members.tsv` tracks extracted declarations. `inventory/assets.txt` records the original asset paths for migration tracing.
