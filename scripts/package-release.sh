#!/usr/bin/env bash
# Build the release package of the standard libraries for one platform.
set -euo pipefail
usage() {
    cat <<'HELP'
Usage: package-release.sh [--target <triple>] [--core <root>] [--no-build] [--debug] <output>
       package-release.sh --sums <output>
Build the release package of this platform into the directory <output>:
bnstd-<os>-<arch>.tar.gz. The core's installers unpack it over a prefix:

  share/bn/modules/bn/   the modules and their binding descriptors
  share/bn/lib/          the static archive of each provider, for bnc
  lib/<os>-<arch>/       the shared object of each provider, for bni and
                         for bnc --dynamic-libraries
  share/bn/licenses/     the licenses of the code of others: the Rust packages in
                         Cargo.lock, the standard library of Rust and the code
                         kept in the sources
  share/bn/bnstd.release the version, the version of the core it was built
                         with, and the files of the package

Nothing is published: the script only writes the package.

  --target <triple>  build for this Rust target; the host's by default
  --core <root>      the Basic Next core; ../basicnext by default
  --no-build         package what a previous build left
  --debug            the debug build, to try the package itself
  --sums <output>    write <output>/SHA256SUMS of the packages there, and stop

Examples:
  bash scripts/package-release.sh dist
  bash scripts/package-release.sh --target x86_64-apple-darwin dist
  bash scripts/package-release.sh --sums dist
HELP
}
fail() {
    printf 'package-release: %s\n' "$1" >&2
    exit "${2:-1}"
}
sha256() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1"
    else
        shasum -a 256 "$1"
    fi | awk '{ print tolower($1) }'
}
# The value of `version` in the section $2 of the manifest $1.
version_of() {
    awk -v section="[$2]" '
        /^\[/ { inside = ($0 == section) }
        inside && /^version = "/ { split($0, part, "\""); print part[2]; exit }
    ' "$1"
}
# The value of the record $2 of the descriptor $1.
record_of() {
    awk -F '\t' -v key="$2" '$1 == key { sub(/\r$/, "", $2); print $2; exit }' "$1"
}

library_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
core_root="$library_root/../basicnext"
target=""
build=1
profile=release
sums=0
output=""
while [ "$#" -gt 0 ]; do
    case $1 in
        --help|-h) usage; exit 0 ;;
        --target) [ "$#" -ge 2 ] || fail "--target needs a triple" 2; target=$2; shift 2 ;;
        --core) [ "$#" -ge 2 ] || fail "--core needs a directory" 2; core_root=$2; shift 2 ;;
        --no-build) build=0; shift ;;
        --debug) profile=debug; shift ;;
        --sums) sums=1; shift ;;
        -*) fail "unknown option '$1'" 2 ;;
        *) [ -z "$output" ] || fail "one output directory is expected" 2; output=$1; shift ;;
    esac
done
[ -n "$output" ] || { usage >&2; exit 2; }
mkdir -p "$output"
output=$(cd "$output" && pwd)

if [ "$sums" -eq 1 ]; then
    : > "$output/SHA256SUMS.new"
    for package in "$output"/bnstd-*.tar.gz; do
        [ -f "$package" ] || fail "no package in $output"
        printf '%s  %s\n' "$(sha256 "$package")" "${package##*/}" >> "$output/SHA256SUMS.new"
    done
    mv -f "$output/SHA256SUMS.new" "$output/SHA256SUMS"
    exit 0
fi

triple=${target:-$(rustc -vV | sed -n "s/^host: //p" | tr -d "\r")}
case $triple in
    *-apple-darwin) os=macos prefix=lib shared=.dylib static=.a ;;
    *-windows-msvc) os=windows prefix="" shared=.dll static=.lib ;;
    *-linux-gnu) os=linux prefix=lib shared=.so static=.a ;;
    *) fail "no release is built for $triple" ;;
esac
arch=${triple%%-*}

version=$(version_of "$library_root/Cargo.toml" package)
core=$(version_of "$core_root/Cargo.toml" workspace.package)
[ -n "$version" ] && [ -n "$core" ] || fail "the version of the libraries or of the core is missing"

# Every provider has a descriptor, which names its archive.
archives=()
for descriptor in "$library_root"/modules/bn/*.binding; do
    archive=$(record_of "$descriptor" archive)
    case $archive in
        ''|*[!A-Za-z0-9_]*) fail "no archive in $descriptor" ;;
    esac
    archives+=("$archive")
done

if [ "$build" -eq 1 ]; then
    packages=()
    [ "$profile" = debug ] || packages+=(--release)
    [ -z "$target" ] || packages+=(--target "$target")
    for archive in "${archives[@]}"; do
        packages+=(-p "$archive")
    done
    (cd "$library_root" && cargo build --locked "${packages[@]}")
fi

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
built="${CARGO_TARGET_DIR:-"$library_root/target"}${target:+/$target}/$profile"
modules="$work/share/bn/modules/bn"
static_home="$work/share/bn/lib"
native_home="$work/lib/$os-$arch"
licenses="$work/share/bn/licenses"
mkdir -p "$modules" "$static_home" "$native_home" "$licenses"
cp "$library_root"/modules/bn/*.bn "$library_root"/modules/bn/*.binding "$modules/"
for archive in "${archives[@]}"; do
    for file in "$prefix$archive$static" "$prefix$archive$shared"; do
        [ -f "$built/$file" ] || fail "missing $built/$file"
    done
    cp "$built/$prefix$archive$static" "$static_home/"
    cp "$built/$prefix$archive$shared" "$native_home/"
done
# The code of others kept in this repository, and compiled into BNSqlite.
kept="$library_root/libraries/bn_core_sqlite/vendor/sqlite-vector"
cp "$kept/LICENSE.md" "$licenses/sqlite-vector.txt"
cp "$kept/fp16/LICENSE" "$licenses/fp16.txt"
# The Rust packages compiled into the providers; one without a text stops here.
bash "$core_root/scripts/third-party-licenses.sh" --kept "$library_root/licenses" \
    "$library_root/Cargo.lock" "$licenses/bnstd-rust-crates.txt" >&2
# And the standard library of Rust, which no Cargo.lock names.
bash "$core_root/scripts/third-party-licenses.sh" --rust-library "$licenses/bnstd-rust-library.txt" >&2
find "$work" -type d -exec chmod 755 {} +
find "$work" -type f -exec chmod 644 {} +

release="$work/share/bn/bnstd.release"
files=$(cd "$work" && find lib share -type f | LC_ALL=C sort)
{
    printf "version\t%s\ncore\t%s\n" "$version" "$core"
    printf '%s\n' "$files" | sed 's/^/file	/'
} > "$release"
chmod 644 "$release"
name="bnstd-$os-$arch.tar.gz"
# macOS would add its attribute files.
(cd "$work" && COPYFILE_DISABLE=1 tar -czf "package.tar.gz" lib share)
mv -f "$work/package.tar.gz" "$output/$name"
printf '%s\n' "$output/$name"
