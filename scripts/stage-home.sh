#!/usr/bin/env bash
# Stage modules from explicit core and library roots into an installed home.
set -euo pipefail
usage() {
    cat <<'EOF'
Usage: stage-home.sh <core-root> <destination-home>
Install the built standard library modules and archives below share/bn.
A refresh preserves the existing installation until staging succeeds.
Example: bash scripts/stage-home.sh ../basicnext ./target/staged-home
EOF
}
if [ "${1:-}" = "--help" ]; then
    usage
    exit 0
fi
if [ "$#" -ne 2 ]; then
    usage >&2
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
    message=${message//\{searched\}/$4}
    printf '%s\n' "$message" >&2
}
invalid_destination() {
    printf 'Invalid standard library staging destination: %s\n' "$destination" >&2
    exit 2
}
[ -n "$destination" ] || invalid_destination
# The canonical form of a Windows path: \\?\C:\home.
case $destination in
    '\\?\'[A-Za-z]:*) destination=${destination#'\\?\'} ;;
esac
case $destination in
    '\'*) invalid_destination ;;
    [A-Za-z]:[\\/]*)
        command -v cygpath >/dev/null || invalid_destination
        destination=$(cygpath -u -- "$destination") || invalid_destination
        ;;
    [A-Za-z]:*|//*) invalid_destination ;;
    /*) ;;
    *) destination="$(pwd -P)/$destination" ;;
esac

# Reject aliases and parent traversal before creating any staging files.
rest=${destination#/}
resolved=""
while [ -n "$rest" ]; do
    component=${rest%%/*}
    case $rest in
        */*) rest=${rest#*/} ;;
        *) rest="" ;;
    esac
    case $component in
        ""|.) continue ;;
        ..) invalid_destination ;;
    esac
    resolved="$resolved/$component"
    [ ! -L "$resolved" ] || invalid_destination
done
[ -n "$resolved" ] || invalid_destination
destination=$resolved
share="$destination/share"
installed="$share/bn"
for directory in "$destination" "$share" "$installed"; do
    [ ! -L "$directory" ] || invalid_destination
    if [ -e "$directory" ] && [ ! -d "$directory" ]; then
        invalid_destination
    fi
done

# Validate every descriptor and archive before creating or modifying the home.
for descriptor in "$library_root"/modules/bn/*.binding; do
    [ -f "$descriptor" ] || continue
    archive=$(awk -F '\t' '$1 == "archive" { print $2 }' "$descriptor")
    case $archive in
        ''|*[!A-Za-z0-9_]*)
            archive_error msg.native_archive_invalid "$archive" "" ""
            exit 2
            ;;
    esac
    file_name=$(archive_file "$archive")
    if [ ! -f "$archive_root/debug/$file_name" ]; then
        setting=$(printf '%s' "$archive" | LC_ALL=C tr '[:lower:]' '[:upper:]')_LIB
        archive_error msg.native_archive_missing "$archive" "$setting" "$archive_root/debug/$file_name"
        exit 2
    fi
done
for extra_archive in bn_crypto bn_compress bn_sqlite bn_data bn_math bn_dispatch bn_ffi; do
    file_name=$(archive_file "$extra_archive")
    if [ ! -f "$archive_root/debug/$file_name" ]; then
        setting=$(printf '%s' "$extra_archive" | LC_ALL=C tr '[:lower:]' '[:upper:]')_LIB
        archive_error msg.native_archive_missing "$extra_archive" "$setting" "$archive_root/debug/$file_name"
        exit 2
    fi
done
mkdir -p "$share"
lock="$share/.bn-stage.lock"
work=""
cleanup() {
    local status=$?
    if [ -n "$work" ]; then
        if [ -d "$work/previous" ] && [ ! -e "$installed" ] && [ ! -L "$installed" ]; then
            mv "$work/previous" "$installed" || { [ -d "$lock" ] && rmdir "$lock"; return "$status"; }
        fi
        # Preserve the backup if publication lost a race with another writer.
        if [ ! -d "$work/previous" ] || [ "$status" -eq 0 ]; then
            rm -rf -- "$work"
        fi
    fi
    [ -d "$lock" ] && rmdir "$lock"
}
mkdir "$lock"
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

work=$(mktemp -d "$share/.bn-stage.XXXXXXXX")
staged="$work/new"
mkdir -p "$staged"
if [ -d "$installed" ]; then
    foreign_entry=$(find "$installed" ! -type f ! -type d -print -quit) || invalid_destination
    [ -z "$foreign_entry" ] || invalid_destination
    cp -pR "$installed/." "$staged/"
fi
mkdir -p "$staged/modules/bn"
for file in "$core_root"/modules/bn/*; do
    [ -f "$file" ] || continue
    cp "$file" "$staged/modules/bn/"
done
cp "$library_root"/modules/bn/*.bn "$staged/modules/bn/"
for descriptor in "$library_root"/modules/bn/*.binding; do
    [ -f "$descriptor" ] || continue
    archive=$(awk -F '\t' '$1 == "archive" { print $2 }' "$descriptor")
    file_name=$(archive_file "$archive")
    mkdir -p "$staged/lib"
    cp "$archive_root/debug/$file_name" "$staged/lib/"
    cp "$descriptor" "$staged/modules/bn/"
done
for extra_archive in bn_crypto bn_compress bn_sqlite bn_data bn_math bn_dispatch bn_ffi bn_std; do
    file_name=$(archive_file "$extra_archive")
    if [ -f "$archive_root/debug/$file_name" ]; then
        mkdir -p "$staged/lib"
        cp "$archive_root/debug/$file_name" "$staged/lib/"
    fi
done

# These files are regenerated by staging and are obsolete for source BNJson.
rm -f -- "$staged/modules/bn/BNJson.binding" "$staged/lib/$(archive_file bn_json)"
marker=$(mktemp "$staged/.bn-publish.XXXXXXXX")
if [ -d "$installed" ]; then
    mv "$installed" "$work/previous"
fi
[ ! -e "$installed" ] && [ ! -L "$installed" ] || invalid_destination
# A rename into a newly created directory must not count as publication.
mv -n "$staged" "$installed"
published="$installed/${marker##*/}"
[ -f "$published" ] || invalid_destination
rm -f -- "$published"
