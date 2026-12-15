# BNGraphics standard library

## Status

Official standard module.
Source of truth: `modules/bn/BNGraphics.bn` in the `bnstd` repository.
Installed as `share/bn/modules/bn/BNGraphics.bn` under the configured home.
Implemented in Basic Next as a source-only module — no native archive required.

Since `(BDFL decision, 2026-12-15)`, the 148 CSS Color Module Level 4 named sRGB constants live in [`BNPallet`](bnpallet.md) (`modules/bn/BNPallet.bn`), and `BNGraphics` imports and re-exports them as `Color` (`EXPORT IMPORT BNPallet AS Color`).

## Access

```basic
IMPORT BNGraphics AS Graphics

FUNCTION Start() AS VOID
    PRINT Graphics.Color.BLUE, Graphics.Color.RED, Graphics.Color.REBECCAPURPLE
END FUNCTION
```

Logical import name: `BNGraphics`. Path is not used in source.

## Re-exported Colors

`BNGraphics` re-exports every `UINT32` (`0x00RRGGBB`) constant from [`BNPallet`](bnpallet.md) under the namespace `BNGraphics.Color`. Programs that only need named color constants (for example with `HOST.Console`) should import `BNPallet` directly.
