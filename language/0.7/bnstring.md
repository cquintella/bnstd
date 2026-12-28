# BNString standard library

## Status

Official standard library module (`modules/bn/BNString.bn` and
`modules/bn/BNString.binding` in the `bnstd` repository). Implemented on the
Basic Next 0.7 native library ABI (`binding 2`, `EXTENDS HOST.NativeHandle`,
`bn_host_v1` string and ARC services, isolated from `bn_rt`) (BDFL decision,
2026-12-07). Primary `STRING` remains unchanged.

`ToLower` / `ToUpper` (module functions and `S.String` methods) use **Unicode
case mapping** (Rust `str::to_lowercase` /
`str::to_uppercase`). Not ASCII-only. Mapping can change scalar length (e.g.
`ß` → `SS`). Not locale-tailored (no Turkish dotted-I rules beyond Unicode
default).

Operations that produce a new string or convert back to primary `STRING`
(`CONSTRUCTOR`, `Concat`, `ToLower`, `ToUpper`, `ToString`, and the module
functions `ToLower` and `ToUpper`) enforce the host
string allocation bound (`16 MiB`) and stop the program at the call site with
`ALLOCATION_TOO_LARGE` when exceeded (BDFL decision, 2026-12-07).

`CharAt` outside the text (a negative index, or one from the length on) stops
the program at the call with `INDEX_OUT_OF_BOUNDS`, which names the index and
the length, as `s[i]` does; it has no `NULL` result (BDFL decision,
2026-12-26). `Next` returns `EOF` only after the tokenizer has no more fields.
A native provider failure in either operation stops execution at the call with
the applicable diagnostic, `ALLOCATION_TOO_LARGE` when the host refuses the
text; it never becomes a value. If creating a token fails, the tokenizer cursor
remains at that token (BDFL decision, 2026-12-10).

Nothing here replaces core `STRING` indexing/`LEN`, core `VAL`, or core `STR`.

## Access

```basic
IMPORT BNString AS S

LET s AS S.String = NEW S.String("hello")
LET tok AS S.Tokenizer OR NULL = s.Tokenizer(",")
LET n AS INTEGER OR INT64 OR FLOAT OR NA = S.ToNumber("10.0")
LET low AS STRING = S.ToLower("ÁGUA")
```

Logical import name: `BNString`. Path is not used in source.

## Module functions

| Function | Meaning |
| --- | --- |
| `S.ToNumber(text AS STRING) AS INTEGER OR INT64 OR FLOAT OR NA` | Strict decimal numeric literal parse (BDFL decision, 2026-12-07) |
| `S.ToLower(text AS STRING) AS STRING` | Unicode lowercase of `text` (BDFL decision, 2026-12-10) |
| `S.ToUpper(text AS STRING) AS STRING` | Unicode uppercase of `text` (BDFL decision, 2026-12-10) |

### `ToNumber` rules (BDFL decision, 2026-12-07)

`BNString.ToNumber(text)` and `S.String.ToNumber()` parse a strict decimal
numeric literal without automatic whitespace trimming (call `s.Trim().ToNumber()`
when leading/trailing whitespace should be ignored):

- Optional leading `+` or `-`, followed by ASCII digits (`0`–`9`).
- **Integer literal** (no `.` and no `e`/`E`):
  - Fits signed 32-bit (`-2147483648` to `2147483647`) → `INTEGER` (`INT32`).
  - Outside `INT32` and fits signed 64-bit (`-9223372036854775808` to
    `9223372036854775807`) → `INT64`.
  - Overflow beyond `INT64` → `NA`.
- **Floating-point literal** (contains `.` followed by one or more ASCII digits,
  and/or `e`/`E` with optional `+`/`-` followed by one or more ASCII digits,
  with at least one digit before `.` or `e`/`E`):
  - Yields a finite IEEE 754 `FLOAT64` → `FLOAT`.
  - Overflow to `INF`/`-INF` → `NA`.
- Anything else — empty string, whitespace, trailing characters (`"12abc"`),
  comma decimal separator (`"3,14"`), `NAN`, `INF`, base prefixes (`0x`/`0b`/`0o`),
  underscores (`_`), bare `.5` or `1.` — returns `NA`.

## Types

| Type | Role |
| --- | --- |
| `S.String` | ARC-managed native handle (`EXTENDS HOST.NativeHandle`) over an immutable UTF-8 string |
| `S.Tokenizer` | ARC-managed native handle (`EXTENDS HOST.NativeHandle`) iterating over separator-delimited fields (`Next` → `STRING OR EOF`) |
| `S.Chunker` | ARC-managed native handle (`EXTENDS HOST.NativeHandle`) that cuts a text into pieces that overlap (`Next` → `STRING OR EOF`) (BDFL decision, 2026-12-26) |

## `S.String` methods

| Method | Meaning |
| --- | --- |
| `CONSTRUCTOR(s AS STRING)` | Store `s` |
| `Len() AS INTEGER` | Count of Unicode scalar values (`LEN(value)`) |
| `Length() AS INTEGER` | Synonym of `Len()` |
| `IsEmpty() AS BOOLEAN` | `TRUE` exactly when the stored string has no Unicode scalar values |
| `ToLower() AS S.String` | Unicode lowercase (renamed from `LowCaps`, BDFL decision, 2026-12-10) |
| `ToUpper() AS S.String` | Unicode uppercase (renamed from `HiCaps`, BDFL decision, 2026-12-10) |
| `CharAt(i AS INTEGER) AS STRING` | One scalar at 0-based `i`; stops with `INDEX_OUT_OF_BOUNDS` outside the text |
| `Concat(other AS STRING) AS S.String` | New `S.String` with `value + other` |
| `Contains(needle AS STRING) AS BOOLEAN` | Substring test (`""` is always `TRUE`) |
| `IndexOf(needle AS STRING) AS INTEGER OR NA` | First 0-based scalar index (`""` → `0`), or `NA` |
| `Trim() AS S.String` | Strip ASCII space/tab/LF/CR (codes 32/9/10/13) |
| `Tokenizer(sep AS STRING) AS S.Tokenizer OR NULL` | Field iterator sharing the underlying text; empty `sep` → `NULL` |
| `ToNumber() AS INTEGER OR INT64 OR FLOAT OR NA` | Strict decimal literal parse of the wrapped string |
| `ToString() AS STRING` | Underlying primary `STRING` |

## `S.Tokenizer`

| API | Meaning |
| --- | --- |
| `Tokenizer.New(text, sep) AS Tokenizer OR NULL` | Empty `sep` → `NULL` (fail-closed) |
| `Next() AS STRING OR EOF` | Next field; trailing separator yields one final `""` then `EOF`; empty `sep` from direct `NEW` yields `EOF` immediately |
| `Reset() AS VOID` | Rewind |

Preferred over Split→`STRING[]`.

## `S.Chunker`

A search over documents works on pieces of a text, not on the whole text. A
`Chunker` gives them in order (BDFL decision, 2026-12-26):

```basic
LET pieces AS S.Chunker OR NULL = S.Chunker.New("One. Two. Three.", 10, 0)
IF pieces IS S.Chunker THEN
    PRINT pieces.Next()        // "One. Two. "
    PRINT pieces.Next()        // "Three."
END IF
```

| API | Meaning |
| --- | --- |
| `Chunker.New(text AS STRING, size AS INTEGER, overlap AS INTEGER) AS Chunker OR NULL` | `size < 1`, `overlap < 0` or `overlap >= size` → `NULL` |
| `Next() AS STRING OR EOF` | Next piece, then `EOF`; an empty text yields `EOF` immediately |
| `Position() AS INTEGER` | 0-based index, in `text`, of the first character of the last piece; `0` before the first `Next`, and unchanged by `EOF` |

A character is a Unicode scalar value, as in `LEN`. The rules of a piece:

- It has from 1 to `size` characters, and never part of a character.
- Each piece after the first begins with the last `overlap` characters of the
  one before it. Without them, the pieces joined are `text` exactly: no
  character is trimmed or changed.
- When the rest of the text fits in `size`, it is the last piece.
- Otherwise the piece ends at the last paragraph end inside its `size`
  characters; with none, at the last sentence end; with none, after the last
  white space; with none, after `size` characters.
- An end that leaves nothing after the overlap does not count: each piece has at
  least one character the pieces before it do not have.

White space is what `Trim` strips: space, tab, LF and CR. A paragraph ends after
the second of two line ends in a row (LF or CR LF). A sentence ends after the
white space that follows `.`, `!`, `?` or `…`; an abbreviation such as `Dr. `
ends one too.

If the host refuses the text of a piece, `Next` stops the program with
`ALLOCATION_TOO_LARGE` and the next `Next` gives that piece, as in `Tokenizer`.

## Tour

`examples/bnstring_tour.bn` — `IMPORT BNString` smoke test (`bni run` and `bnc`).
