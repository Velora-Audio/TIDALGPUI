> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 1 — Report: `model`: janelas de lista, shelves e vídeo

## Status: DONE_WITH_CONCERNS

Commit: `60b9191 feat(model): janelas de lista, shelves e vídeo` (on `main`, parent `e5b912a`).

## Implemented

- `crates/model/src/windowed.rs`
  - `WindowNeed { Ready(u32), Missing(u32, u32) }` (Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize).
  - `WindowedList<T>` (Debug, Clone, PartialEq, Serialize, Deserialize; `Default`, `new`), fields
    `windows: BTreeMap<u32, Vec<T>>`, `pending: BTreeMap<u32, u32>`, `total: u32`.
  - `window_at(offset, limit) -> WindowNeed`: `Ready(offset)` when the whole `[offset, offset+limit)`
    is coverable by contiguous known windows (portion beyond `total` needs no data); otherwise
    `Missing(offset, limit)` and registers a pending request, without duplicating one that already
    covers the range.
  - `absorb(offset, items, total)`: merges with the adjacent/overlapping left window and with
    consecutive right windows; known items are never overwritten (on overlap the existing items
    win, only genuinely new ones are kept); `total` keeps the maximum.
  - `item_at(index) -> Option<&T>` (None for gaps, out-of-range or index > u32::MAX — no panic).
  - `total() -> u32`, plus helpers `windows()`, `pending()`.
  - No I/O; no panic paths (only `unwrap_or_default()` after `get`/`remove` of an existing key).
- `crates/model/src/shelf.rs`: `Shelf`, `ShelfLayout { Cards, Compact, Shortcuts, List }`,
  `ShelfItem { Track, Album, Artist, Playlist, Mix, Video, Promo{title,image,path}, Shortcut{title,image,path}, Unknown }`,
  `CardMark { Upload, Spotlighted, PayToStream }` — all `Debug, Clone, PartialEq, Serialize, Deserialize`.
- `crates/model/src/video.rs`: `Video { id, title, artists, cover, duration_secs, release_date }`.
- `crates/model/src/lib.rs`: `mod shelf; mod video; mod windowed;` + `pub use` following the existing pattern.

## TDD evidence

1. **Red**: wrote `windowed.rs` tests first with the types absent → `cargo test -p tidalgpui-model`:
   `error[E0433]: cannot find type WindowedList / WindowNeed … 23 errors`.
2. **Green (iterative)**: after implementing, algorithm bugs surfaced and were fixed:
   - single left-merge only (needed to loop) → windows not fused;
   - overlap continuation drained wrongly (`window_no_overlap_no_gap` got `None` at index 100);
   - overlapping window overwrote known items (`window_absorb_never_overwrites_known_items`).
   Fixed by an explicit 4-case `merge_into` (same start / contained / contiguous / overlapping).
3. **Final**: `nix develop -c cargo test -p tidalgpui-model` → **13 passed, 0 failed**
   (`window_absorbs_neighbors`, `window_no_overlap_no_gap`, `window_at_does_not_duplicate_requests`,
   `window_at_requests_covering_windows`, `window_item_at_prefix`, `window_total`,
   `window_absorb_never_overwrites_known_items` + the 6 pre-existing tests).

## check.sh

`nix develop -c scripts/check.sh` → **EXIT=0** (fmt --check, clippy --workspace --all-targets -D warnings, cargo test --workspace; 0 failures).
Also independently: `cargo clippy -p tidalgpui-model --all-targets -- -D warnings` clean.

## Files

- `crates/model/src/windowed.rs` (new)
- `crates/model/src/shelf.rs` (new)
- `crates/model/src/video.rs` (new)
- `crates/model/src/lib.rs` (modified)

## Self-review

- Names/shapes match the brief: `Shelf`, `ShelfLayout` (4 variants), `ShelfItem` (9 variants incl. `Promo`/`Shortcut`/`Unknown`), `CardMark` (3 variants), `Video`.
- ASCII test names used as instructed (`window_at_does_not_duplicate_requests`, `window_item_at_prefix`).
- Brief said "Modify `catalog.rs`" — not needed: all new types live in their own modules and `catalog.rs`'s `ManifestSource` has a custom `Debug` (stream-URL hiding) that must not be disturbed. `lib.rs` re-exports suffice.
- `absorb` clears `pending` (the reply resolves the queue); a late/irrelevant reply absorbed for another window also clears it — acceptable for the pure model since windows remain correct.

## Concerns

- **Spec ambiguity — `window_at` return shape**: the pipe description `Ready(offset) ou Missing(offset, limit) — sem duplicar pedido` can be read as "the request echo". Implementation echoes the *requested* `(offset, limit)` in `Missing`, and tracks duplicates via the internal `pending` map (asserted by `pending() == 1`). Task 2 (tidal) should treat `Missing` as "ask for `offset..offset+limit`" and rely on the list not re-queuing; if it prefers `Missing(queued_offset, queued_limit)` instead, change one line + the test.
- **`absorb` merge policy on overlap**: existing items win (per brief "nunca sobrepõe"); TidalFast's `PagedList` instead lets the incoming page win. If a later feature needs refresh-by-reabsorb, an explicit `clear`/reset API will be needed (not in this task's scope).
- `WindowedList` is `PartialEq` (not `Eq`), mirroring `Page<T>`, so future item types don't force bounds.
