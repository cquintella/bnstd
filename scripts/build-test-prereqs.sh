#!/usr/bin/env bash
# Build the core tools and the externally owned standard distribution.
set -euo pipefail
library_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
core_root=$(cd "$library_root/../basicnext" && pwd)
(cd "$core_root" && bash scripts/build-test-prereqs.sh "$@")
(cd "$library_root" && cargo build --locked -p bn_web -p bn_log -p bn_crypto -p bn_json -p bn_compress -p bn_sqlite -p bn_data -p bn_math -p bn_dispatch -p bn_ffi -p bn_std -p bnstandardlibs "$@")
