#!/usr/bin/env bash
# Build the core tools and the externally owned standard distribution.
set -euo pipefail
usage() {
    cat <<'HELP'
Usage: build-test-prereqs.sh [cargo build options]
Build what the bnstd test suite runs: the core tools (bni, bnc, bn_rt), the
static archive and the shared object of every library, and the bni of this
distribution. The shared objects are copied to the native home of that bni,
<target>/debug/lib/<os>-<arch>/, where it loads them from.
Example: bash scripts/build-test-prereqs.sh
HELP
}
if [ "${1:-}" = "--help" ]; then
    usage
    exit 0
fi
library_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
core_root=$(cd "$library_root/../basicnext" && pwd)
(cd "$core_root" && bash scripts/build-test-prereqs.sh "$@")
packages=(bn_web bn_crypto bn_compress bn_sqlite bn_data bn_math bn_string bn_dispatch bn_ffi)
build=()
for package in "${packages[@]}"; do
    build+=(-p "$package")
done
(cd "$library_root" && cargo build --locked "${build[@]}" -p bn_std -p bnstandardlibs "$@")

case $(uname -s) in
    Darwin) os=macos prefix=lib suffix=.dylib ;;
    MINGW*|MSYS*|CYGWIN*) os=windows prefix="" suffix=.dll ;;
    *) os=linux prefix=lib suffix=.so ;;
esac
case $(uname -m) in
    arm64|aarch64) arch=aarch64 ;;
    *) arch=x86_64 ;;
esac
output="${CARGO_TARGET_DIR:-"$library_root/target"}/debug"
native_home="$output/lib/$os-$arch"
mkdir -p "$native_home"
chmod go-w "$output" "$output/lib" "$native_home"
for package in "${packages[@]}"; do
    # Copied under another name and renamed: a running program keeps the
    # object it mapped.
    staged="$native_home/.$package.$$"
    cp "$output/$prefix$package$suffix" "$staged"
    chmod go-w "$staged"
    mv -f "$staged" "$native_home/$prefix$package$suffix"
done
