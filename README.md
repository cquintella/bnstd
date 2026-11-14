# Basic Next standard libraries

This repository starts the extraction of the standard libraries from the
language core. BNString is implemented entirely in Basic Next and lives in
`modules/bn/BNString.bn`. Native code is reserved for integration or a measured
need; current native implementations are inventoried before migration.

The transitional `bni-stdlib` binary builds against a sibling `basicnext`
checkout and supplies its ABI-backed libraries through the public driver
composition interface. Other native libraries still live in the core workspace;
their internal dependencies are not a stable public SDK.

Build the core prerequisites from its checkout with
`bash scripts/build-test-prereqs.sh`, then run `cargo test --locked` here.
Tests include an independently composed BNLog call, a core-only Cargo graph,
source ownership and BNString interpreted/native execution from an installed
home. Tests require the core's `bnc` and runtime archive; `BN_COMPILER` overrides
the compiler path when required.

Stage an installation with `bash scripts/stage-home.sh <core-root> <home>`.
It combines remaining core modules and extracted source modules under
`share/bn/modules/bn`; set `BN_HOME` to that home when running examples.
The stage operation handles module files only; it is not a complete installer
for native libraries or runtime archives.

`inventory/members.tsv` tracks declarations still in the core;
`inventory/migrated-members.tsv` tracks extracted declarations. Their tests
cover the entire current standard-module surface across both repositories.
`inventory/assets.txt` records the original asset paths for migration tracing.
