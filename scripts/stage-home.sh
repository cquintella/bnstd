#!/usr/bin/env bash
# Stage modules from explicit core and library roots into an installed home.
set -euo pipefail
if [ "$#" -ne 2 ]; then
    echo "usage: stage-home.sh <core-root> <destination-home>" >&2
    exit 2
fi
core_root=$1
destination=$2
library_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
archive_root=${CARGO_TARGET_DIR:-"$library_root/target"}
catalog="$core_root/share/bn/catalog/cli.txt"
archive_file() {
    case $(uname -s) in
        MINGW*|MSYS*|CYGWIN*) printf '%s.lib\n' "$1" ;;
        *) printf 'lib%s.a\n' "$1" ;;
    esac
}
archive_error() {
    local message
    message=$(sed -n "s/^$1 = //p" "$catalog")
    message=${message//\{archive\}/$2}
    message=${message//\{setting\}/$3}
    printf '%s\n' "$message" >&2
}
# Validate every descriptor and archive before creating or modifying the home.
for descriptor in "$library_root"/modules/bn/*.binding; do
    [ -f "$descriptor" ] || continue
    archive=$(awk -F '\t' '$1 == "archive" { print $2 }' "$descriptor")
    case $archive in
        ''|*[!A-Za-z0-9_]*)
            archive_error msg.native_archive_invalid "$archive" ""
            exit 2
            ;;
    esac
    file_name=$(archive_file "$archive")
    if [ ! -f "$archive_root/debug/$file_name" ]; then
        setting=$(printf '%s' "$archive" | LC_ALL=C tr '[:lower:]' '[:upper:]')_LIB
        archive_error msg.native_archive_missing "$archive" "$setting"
        exit 2
    fi
done
for extra_archive in bn_crypto bn_compress bn_sqlite bn_data bn_math bn_dispatch bn_ffi; do
    file_name=$(archive_file "$extra_archive")
    if [ ! -f "$archive_root/debug/$file_name" ]; then
        setting=$(printf '%s' "$extra_archive" | LC_ALL=C tr '[:lower:]' '[:upper:]')_LIB
        archive_error msg.native_archive_missing "$extra_archive" "$setting"
        exit 2
    fi
done
# Clean generated files retired by the move to source-only BNJson when
# refreshing a previously staged home.
rm -f -- "$destination/share/bn/modules/bn/BNJson.binding" \
    "$destination/share/bn/lib/$(archive_file bn_json)"
mkdir -p "$destination/share/bn/modules/bn"
for file in "$core_root"/modules/bn/*; do
    [ -f "$file" ] || continue
    cp "$file" "$destination/share/bn/modules/bn/"
done
cp "$library_root"/modules/bn/*.bn "$destination/share/bn/modules/bn/"
for descriptor in "$library_root"/modules/bn/*.binding; do
    [ -f "$descriptor" ] || continue
    archive=$(awk -F '\t' '$1 == "archive" { print $2 }' "$descriptor")
    file_name=$(archive_file "$archive")
    mkdir -p "$destination/share/bn/lib"
    cp "$archive_root/debug/$file_name" "$destination/share/bn/lib/"
    cp "$descriptor" "$destination/share/bn/modules/bn/"
done
for extra_archive in bn_crypto bn_compress bn_sqlite bn_data bn_math bn_dispatch bn_ffi bn_std; do
    file_name=$(archive_file "$extra_archive")
    if [ -f "$archive_root/debug/$file_name" ]; then
        mkdir -p "$destination/share/bn/lib"
        cp "$archive_root/debug/$file_name" "$destination/share/bn/lib/"
    fi
done
