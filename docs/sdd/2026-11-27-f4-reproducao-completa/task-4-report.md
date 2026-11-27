# Task 4 Report — `tidal`: rádio, letras, créditos e isrc (F4)

**Status: DONE** — 2 commits on `main`, `scripts/check.sh` exit 0 (workspace: 367 passed / 0 failed).

## Commits

1. `99a92c4` — `feat(tidal): rádio e mix`
2. `7a4df80` — `feat(tidal): letras, créditos e isrc`

## Implemented (law from the brief)

All `impl TidalApi`, in `crates/tidal/src`:

- `catalog.rs`:
  - `track_radio(id: TrackId, limit: u32) -> Result<Vec<model::Track>, ApiError>` — `GET v1 tracks/{id}/radio?limit` (limit capped at 100, the v1 ceiling; 404 → empty vec, TidalFast `get_optional` parity).
  - `artist_radio(id: ArtistId, limit: u32)` — same over `artists/{id}/radio` (shared private `radio_tracks` helper).
  - `track_mix_id(id: TrackId) -> Result<Option<model::MixId>, ApiError>` / `artist_mix_id(ArtistId)` — `v1 …/{id}/mix` → `{id}`; empty id or 404 → `None`.
  - `track_credits(id: TrackId) -> Result<Vec<model::Credit>, ApiError>` — `v1 tracks/{id}/credits?includeContributors=true`.
  - `album_track_credits(id: AlbumId, offset, limit) -> Result<Page<model::TrackCredits>, ApiError>` — `v1 albums/{id}/items/credits`; video entries filtered, `total`/`limit` follow the envelope (same pagination discipline as `into_track_page`).
- `lyrics.rs` (new):
  - `lyrics(id: TrackId) -> Result<Option<model::Lyrics>, ApiError>` — OpenAPI `GET /tracks/{id}/relationships/lyrics?include=lyrics` via `Base::OpenApi` (same seam T3's `similar_artists` used); 401/403/404 → `Ok(None)`.
  - `parse_lrc(text) -> Vec<model::LyricsLine>` — multi-stamp lines expand, result sorted by time, blank `[…]` tags skipped, empty timed line stays empty (ports TidalFast `lyrics.rs:627-680` incl. the 1–3 digit fraction → ms rule and `[mm:ss:ff]` variant).
- `dto/lyrics.rs` (new): JSON:API resolution (first `data` identifier resolved in `included`, TidalFast `Document::resources()` parity) + attributes `lrcText`/`text`/`direction`/`provider.name` → `model::Lyrics` (LRC wins over plain; empty-text lines of the LRC dropped in the conversion, as TidalFast does).
- Model (`crates/model/src`):
  - `catalog.rs`: `TrackCredits { track_id, credits: Vec<Credit> }`.
  - `lyrics.rs` (new): `Lyrics { lines, synced, instrumental, provider, rtl }`, `LyricsLine { at_ms, text }`; exported from `lib.rs`.
- ISRC carry-forward (queue dedupe, Task 2): `model::Track` gains `#[serde(default)] pub isrc: Option<String>`; `dto::TrackDto` parses/trim-filters `isrc` (blank → `None`). F1 fixtures unaffected (16 model tests green).

## TDD evidence

- Commit 1: wrote `track_radio_maps`, `track_radio_404_is_empty`, `artist_radio_maps`, `mix_id_resolves` first → `cargo test -p tidalgpui-tidal` failed with 6× E0599 (no `track_radio`/`artist_radio`/`track_mix_id`/`artist_mix_id`) → implemented → all green.
- Commit 2: wrote `lyrics_*`, `instrumental_flag`, `rtl_flag`, `track_credits_map`, `album_track_credits_paged`, `isrc_parses_to_track` + dto unit tests first → failed (missing `parse_lrc` import, `Option<LyricsDto>` not `PartialEq` in two dto asserts) → implemented → all green. Both crates fully green before each commit; fmt/clippy clean per commit.

## Binding tests (all pass)

`track_radio_maps`, `artist_radio_maps`, `mix_id_resolves` (covers empty-id and 404 → None), `lyrics_lrc_parses_multi_stamp`, `lyrics_404_is_none` (404+401+403), `instrumental_flag`, `rtl_flag`, `track_credits_map`, `album_track_credits_paged`, `isrc_parses_to_track`, plus extras: `track_radio_404_is_empty`, `lrc_fractions_and_colon_fractions_parse`, `lyrics_fixture_maps_lrc_provider_and_direction`, 3 dto unit tests (`lyrics_resource_resolves_the_first_data_identifier`, `lyrics_without_resource_is_none`, `lrc_wins_over_plain_and_empty_resource_is_instrumental`).

## Fixtures

- Copied (dados) from `labs/TidalFast/src/api/tidal/fixtures/`: `lyrics.json`, `album_items_credits.json`.
- Synthetic (noted in the const comments; TidalFast has none): `track_radio.json`, `artist_radio.json`, `track_mix.json`, `artist_mix.json`, `track_credits.json`.

## Files

- Modified: `crates/tidal/src/{catalog.rs,collection.rs,lib.rs,dto/catalog.rs,dto/mod.rs}`, `crates/model/src/{catalog.rs,lib.rs}`
- Created: `crates/tidal/src/lyrics.rs`, `crates/tidal/src/dto/lyrics.rs`, `crates/model/src/lyrics.rs`, 5 new fixtures
- Not touched (per concurrency rules): `crates/engine`, `crates/app`, root `Cargo.toml`

## check.sh (before the last commit)

`nix develop -c bash scripts/check.sh` → exit 0: fmt ok, workspace clippy `-D warnings` clean, `cargo test --workspace` **367 passed / 0 failed**.

## Self-review notes / rulings

- **Instrumental ruling**: TIDAL's OpenAPI lyrics attributes carry no instrumental flag (TidalFast always sends `false` from TIDAL and only LRCLIB sets it). Rule implemented: lyrics resource present but with no words at all (empty `lrcText` + empty `text`) → `instrumental: true` — that is TIDAL saying the recording has no words, and the UI gets its empty state instead of a hidden tab. Deviates from TidalFast (which returns `None`); documented in the module docs.
- **Empty timed lines**: `parse_lrc` keeps them (per brief); the TIDAL conversion filters them (TidalFast parity). If the app later wants ♪ markers for TIDAL lyric gaps, drop the `.filter(!empty)` in `dto/lyrics.rs`.
- Radio uses `limit.min(100)` (v1 ceiling, TidalFast `ITEMS_LIMIT` parity) — reuses the existing `ARTIST_ITEMS_LIMIT` const (doc comment broadened to cover radio).

## Concerns / follow-ups

1. **App follow-up (blocked by concurrency rule):** `crates/app/src/player.rs:548` (`resolve()`) still builds `EngineTrack { isrc: None, .. }`. One-line change needed once the other agent is done with `crates/app`: `isrc: track.isrc.clone()`. Until then the queue's ISRC dedupe stays inert (title+artist fallback still works).
2. The `…/{id}/mix` response shape is synthetic (only `id` parsed at top level); TidalFast's live client parses `{id}` the same way, so risk is low, but if the real payload nests it, only `MixRefDto` needs a pointer change.
3. `album_track_credits` is exposed paged (offset/limit) per the brief's signature — reading all pages (TidalFast reads in full, 100/page, capped 1000) is the caller's (app's) job in a later task.

## Report

This file: `.superpowers/sdd/2026-11-27-f4-reproducao-completa/task-4-report.md`
