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
mkdir -p "$destination/share/bn/modules/bn"
cp "$core_root"/modules/bn/* "$destination/share/bn/modules/bn/"
cp "$library_root"/modules/bn/*.bn "$destination/share/bn/modules/bn/"
