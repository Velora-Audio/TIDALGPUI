> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 2 Report — Tokens do TIDAL

**Status:** DONE
**Commit:** `91dd3b6 feat(app): tokens do TIDAL` (main)

## What I implemented

Pure-Rust design tokens (no GPUI dependency), values taken verbatim from `task-2-brief.md` (sourced from `tidal-ui-spec.md` §1, §2, §11).

- `crates/app/src/theme/mod.rs` — contains only `pub mod tokens;`.
- `crates/app/src/theme/tokens.rs` — starts with `#![allow(dead_code)]`:
  - `color` (36 consts, `u32` as `0xRRGGBBAA`) + `pub const fn alpha(c: u32) -> f32` = `(c & 0xff) as f32 / 255.0`.
  - `radius` (9 `f32`), `space::SCALE: [f32; 12]`.
  - `typography`: `FAMILY = "Hanken Grotesk"`, `pub struct TextStyle { size, line_height, weight, uppercase, letter_spacing }`, and 13 consts written as full struct literals (letter_spacing `0.0` where the brief gives none).
  - `layout` (10 `f32`), `motion`: `pub struct Bezier(pub f32, pub f32, pub f32, pub f32)`, `ENTER/EXIT/MOVE/PANEL`, `ENTER_MS: [u64;3]`, `EXIT_MS: [u64;3]`, `PANEL_MS`, `HOVER_MS`, `CARD_OVERLAY_MS`.
  - `pub const DISABLED_OPACITY: f32 = 0.4` (top level, as in the brief).
- `crates/app/src/main.rs` — added `mod theme;` (2 lines: blank line + mod line).

Note: I also derived `Debug, Clone, Copy, PartialEq` on `TextStyle` and `Bezier`. The brief specifies only the fields; these derives don't change any value and make the types usable in later theme/UI tasks. Flagged as the sole deviation from a literal reading of the brief.

## TDD evidence

**RED** — tests written first (the exact test code from the brief), before implementing:
```
$ nix develop -c cargo test -p tidalgpui tokens
error[E0433]: cannot find module or crate `color` in this scope   (x6)
error[E0433]: cannot find module or crate `layout` in this scope  (x2)
error[E0433]: cannot find module or crate `typography` in this scope
error: could not compile `tidalgpui` (bin "tidalgpui" test) due to 10 previous errors
```

**GREEN** — after writing the constants:
```
$ nix develop -c cargo test -p tidalgpui tokens
running 2 tests
test theme::tokens::tests::alpha_tokens_match_spec ... ok
test theme::tokens::tests::layout_matches_spec ... ok
test result: ok. 2 passed; 0 failed
```
Zero dead_code warnings (all suppressed by the file-level allow).

## check.sh

```
$ nix develop -c scripts/check.sh   # captured via pipefail
EXIT=0
13 x "test result: ok";  no error/warning lines
```
(fmt --check, clippy --workspace --all-targets -D warnings, cargo test --workspace)

## Files changed

| File | Change |
|---|---|
| `crates/app/src/main.rs` | +2 (`mod theme;`) |
| `crates/app/src/theme/mod.rs` | new (1 line) |
| `crates/app/src/theme/tokens.rs` | new (239 lines) |

## Self-review

Mechanical check against the brief (script parsing every `` `NAME VALUE` `` backticked pair in the brief's Interfaces line): **36/36 numeric tokens match verbatim, 0 mismatches.** Const counts match: 36 color, 9 radius, 10 layout, 13 text styles, 4 beziers, 5 motion durations. Test code is byte-identical to the brief. Commit is a single atomic commit on main; `cargo fmt` run before committing.

Harness note: the `#![allow(dead_code)]` line was dropped during my initial full-file write and restored; the file now begins with the inner attribute, followed by the `//!` module doc (valid order).

## Concerns

- Only deviation: extra `#derive`s on `TextStyle`/`Bezier` (no values changed).
- Commit message used is the brief's Step 5 string `feat(app): tokens do TIDAL` The task description's `tokens do TIDAL` was a
typo; the brief's Step 5 string was used.
- `#![allow(dead_code)]` must be removed in T3/T4 once the constants are consumed, otherwise dead-code drift becomes invisible.
