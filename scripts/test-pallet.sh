#!/usr/bin/env bash
# End-to-end parity verification for BNPallet, BNGraphics.Color, and HOST.Console.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: test-pallet.sh [--core <basicnext-dir>] [--help]

Verifies the source-only BNPallet and BNGraphics modules against both bni and bnc:
  1. Confirms BNPallet.bn exports 148 UINT32 constants, that each has its row in
     language/0.7/bnpallet.md with the same hexadecimal and decimal value, and
     that neither BNPallet nor BNGraphics ships a native .binding file.
  2. Confirms BNGraphics.bn re-exports BNPallet via `EXPORT IMPORT BNPallet AS Color`.
  3. Runs tests/fixtures/bngraphics.bn on both bni and bnc and checks identical output.
  4. Runs a BNPallet + BNGraphics.Color + HOST.Console program (Cls, SetForeground,
     PrintAt, Flush, ReadAt, HideCursor, and exit restore) on both bni and bnc.

Options:
  --core <dir>   Path to the basicnext repository (default: ../basicnext from bnstd).
  -h, --help     Show this help message and exit.

Examples:
  bash bnstd/scripts/test-pallet.sh
  bash bnstd/scripts/test-pallet.sh --core basicnext
EOF
}

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
BNSTD_ROOT=$(cd "$SCRIPT_DIR/.." && pwd)
CORE_ROOT=$(cd "$BNSTD_ROOT/../basicnext" && pwd)

while [ "$#" -gt 0 ]; do
    case "$1" in
        --core)
            shift
            if [ "$#" -eq 0 ]; then
                echo "test-pallet.sh: --core requires a path" >&2
                exit 2
            fi
            CORE_ROOT=$(cd "$1" && pwd)
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "test-pallet.sh: unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
    shift
done

BNI="$CORE_ROOT/target/debug/bni"
BNC="$CORE_ROOT/target/debug/bnc"
BN_RT_LIB="$CORE_ROOT/target/debug/libbn_rt.a"

if [ ! -x "$BNI" ] || [ ! -x "$BNC" ] || [ ! -f "$BN_RT_LIB" ]; then
    echo "test-pallet.sh: missing bni/bnc/libbn_rt.a in $CORE_ROOT/target/debug (run basicnext/scripts/build-test-prereqs.sh first)" >&2
    exit 2
fi

HOME_DIR=$(mktemp -d "${TMPDIR:-/tmp}/bnpallet-verify.XXXXXX")
trap 'rm -rf "$HOME_DIR"' EXIT

mkdir -p "$HOME_DIR/share/bn/modules/bn"
cp "$BNSTD_ROOT/modules/bn/BNPallet.bn" "$BNSTD_ROOT/modules/bn/BNGraphics.bn" "$HOME_DIR/share/bn/modules/bn/"

test ! -f "$BNSTD_ROOT/modules/bn/BNPallet.binding"
test ! -f "$BNSTD_ROOT/modules/bn/BNGraphics.binding"

awk '/^EXPORT CONST /{print $3}' "$BNSTD_ROOT/modules/bn/BNPallet.bn" > "$HOME_DIR/mod_consts.txt"
count=$(wc -l < "$HOME_DIR/mod_consts.txt" | tr -d ' ')
if [ "$count" -ne 148 ]; then
    echo "test-pallet.sh: expected 148 constants in BNPallet.bn, found $count" >&2
    exit 1
fi
# Every row of the table of the contract is the constant of the module: name,
# order, hexadecimal value and the decimal computed from it.
CONTRACT="$BNSTD_ROOT/language/0.7/bnpallet.md"
while read -r _ _ name _ _ _ hex; do
    printf '| `%s` | `%s` | %d |\n' "$name" "$hex" "$((hex))"
done < <(grep '^EXPORT CONST ' "$BNSTD_ROOT/modules/bn/BNPallet.bn") > "$HOME_DIR/expected_rows.txt"
grep '^| `' "$CONTRACT" > "$HOME_DIR/contract_rows.txt"
if ! diff "$HOME_DIR/contract_rows.txt" "$HOME_DIR/expected_rows.txt"; then
    echo "test-pallet.sh: the table of $CONTRACT (<) differs from BNPallet.bn (>)" >&2
    exit 1
fi
grep -Fxq 'EXPORT IMPORT BNPallet AS Color' "$BNSTD_ROOT/modules/bn/BNGraphics.bn"

BN_HOME="$HOME_DIR" "$BNI" run "$BNSTD_ROOT/tests/fixtures/bngraphics.bn" > "$HOME_DIR/bni_gfx.out" 2> "$HOME_DIR/bni_gfx.err"
if [ -s "$HOME_DIR/bni_gfx.err" ]; then
    echo "test-pallet.sh: unexpected bni stderr on bngraphics.bn:" >&2
    cat "$HOME_DIR/bni_gfx.err" >&2
    exit 1
fi
BN_HOME="$HOME_DIR" BN_RT_LIB="$BN_RT_LIB" "$BNC" "$BNSTD_ROOT/tests/fixtures/bngraphics.bn" -o "$HOME_DIR/gfx_bin" 2> "$HOME_DIR/bnc_gfx.err"
if [ -s "$HOME_DIR/bnc_gfx.err" ]; then
    echo "test-pallet.sh: unexpected bnc stderr on bngraphics.bn:" >&2
    cat "$HOME_DIR/bnc_gfx.err" >&2
    exit 1
fi
"$HOME_DIR/gfx_bin" > "$HOME_DIR/bnc_gfx.out"
diff -u "$HOME_DIR/bni_gfx.out" "$HOME_DIR/bnc_gfx.out"
if [ "$(cat "$HOME_DIR/bni_gfx.out")" != "255 16711680 6697881" ]; then
    echo "test-pallet.sh: unexpected bngraphics.bn output: $(cat "$HOME_DIR/bni_gfx.out")" >&2
    exit 1
fi

cat <<'EOF' > "$HOME_DIR/console_pallet.bn"
IMPORT BNPallet AS Color
IMPORT BNGraphics AS Graphics
IMPORT HOST.Console AS Console

FUNCTION Start() AS VOID
    Console.HideCursor()
    Console.Cls(Color.NAVY)
    Console.SetForeground(Graphics.Color.GOLD)
    Console.PrintAt(2, 2, "OK", Color.CORAL)
    Console.Flush()
    LET c1 AS STRING = Console.ReadAt(2, 2)
    LET c2 AS STRING = Console.ReadAt(3, 2)
    IF c1 = "O" AND c2 = "K" THEN
        PRINT "PALLET_CONSOLE_OK"
    ELSE
        PRINT "PALLET_CONSOLE_BAD"
    END IF
END FUNCTION
EOF

BN_HOME="$HOME_DIR" BN_RT_LIB="$BN_RT_LIB" "$BNC" "$HOME_DIR/console_pallet.bn" -o "$HOME_DIR/cp_bin" 2> "$HOME_DIR/bnc_cp.err"
if [ -s "$HOME_DIR/bnc_cp.err" ]; then
    echo "test-pallet.sh: unexpected bnc stderr on console_pallet.bn:" >&2
    cat "$HOME_DIR/bnc_cp.err" >&2
    exit 1
fi

# `script` refuses a standard input that is a socket, such as the one a runner gives.
if [ "$(uname -s)" = "Darwin" ]; then
    env -u NO_COLOR COLORTERM=truecolor TERM=xterm-256color BN_HOME="$HOME_DIR" \
        script -q /dev/null /bin/sh -c 'stty rows 24 cols 80 -echoctl 2>/dev/null; exec "$@"' -- \
        "$BNI" run "$HOME_DIR/console_pallet.bn" < /dev/null > "$HOME_DIR/bni_pty.out"
    env -u NO_COLOR COLORTERM=truecolor TERM=xterm-256color \
        script -q /dev/null /bin/sh -c 'stty rows 24 cols 80 -echoctl 2>/dev/null; exec "$@"' -- \
        "$HOME_DIR/cp_bin" < /dev/null > "$HOME_DIR/bnc_pty.out"
else
    q_bni=$(printf '%q' "$BNI")
    q_src=$(printf '%q' "$HOME_DIR/console_pallet.bn")
    q_bin=$(printf '%q' "$HOME_DIR/cp_bin")
    env -u NO_COLOR COLORTERM=truecolor TERM=xterm-256color BN_HOME="$HOME_DIR" \
        script -q -e -c "stty rows 24 cols 80 -echoctl 2>/dev/null; exec $q_bni run $q_src" /dev/null < /dev/null > "$HOME_DIR/bni_pty.out"
    env -u NO_COLOR COLORTERM=truecolor TERM=xterm-256color \
        script -q -e -c "stty rows 24 cols 80 -echoctl 2>/dev/null; exec $q_bin" /dev/null < /dev/null > "$HOME_DIR/bnc_pty.out"
fi

for out_file in "$HOME_DIR/bni_pty.out" "$HOME_DIR/bnc_pty.out"; do
    grep -Fq "PALLET_CONSOLE_OK" "$out_file"
    grep -Fq $'\x1b[48;2;0;0;128m' "$out_file"
    grep -Fq $'\x1b[38;2;255;215;0m' "$out_file"
    grep -Fq $'\x1b[38;2;255;127;80m' "$out_file"
    grep -Fq $'\x1b[?25h' "$out_file"
    grep -Fq $'\x1b[0m' "$out_file"
done

echo "BNPallet + BNGraphics.Color + HOST.Console parity passed (bni and bnc; 148 constants)"
