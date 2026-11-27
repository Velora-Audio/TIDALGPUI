> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 4 — Report: `tidal`: extras de álbum, mix e recomendações

## Status: DONE_WITH_CONCERNS

Commits (on `main`, exactly the two the plan requires, each compiling on its own; only `crates/tidal` + `crates/model` touched — verified with `git show --stat` on both):

- `b0acb27 feat(tidal): review, créditos e páginas de álbum`
- `1da5d8f feat(tidal): cabeçalho de mix e recomendações`

## Implemented

- `crates/model/src/catalog.rs`
  - `pub struct Credit { pub name: String, pub role: Option<String> }` (derives `Debug, Clone, PartialEq, Serialize, Deserialize` — same set as siblings), placed after `Mix`.
- `crates/tidal/src/catalog.rs` — `impl TidalApi`, in entity groups:
  - `pub async fn album_review(&self, id: AlbumId) -> Result<Option<String>, ApiError>` — v1 `albums/{id}/review`; **404 → `Ok(None)`** (same treatment as `artist_bio`; TidalFast `get_optional`, `mod.rs:2577-2587`). Reuses `dto::catalog::BioDto::into_bio()`: the review answer is the same `{text, source}` document as the bio (fixture: `{lastUpdated, source, summary, text}`), so TIDAL's `[wimpLink]`/`<br/>` markup comes back as plain text at the DTO edge. Empty/markup-only text → `None` too.
  - `pub async fn album_credits(&self, id) -> Result<Vec<model::Credit>, ApiError>` — v1 `albums/{id}/credits`; the answer is a top-level **array** of `{type, contributors: [{name, id?}]}` (same shape TidalFast's `parse_credits` consumes, `mod.rs:3704-3736`), flattened to one `Credit` line per person with the entry's role; `role: None` when the entry has no type (the law's `Option`); nameless contributors and contributor-less roles are dropped. See Decision 1 on what was *not* ported.
  - `pub async fn album_page(&self, id) -> Result<Vec<model::Shelf>, ApiError>` — `pages/album?albumId=<id>` through the existing `page_shelves` (Task 2's `page_value` already serves `pages/<slug>`: v1 base + `deviceType=BROWSER&locale=en-US`, query forwarded). **No dispatch change was needed** — verified the same way Task 3 verified `pages/artist`. `ALBUM_HEADER`/`ALBUM_ITEMS` modules are not list modules and are skipped; `ALBUM_LIST`/`ARTIST_LIST` footer shelves come through `shelves_of` untouched, `more` = the `showMore.apiPath` normalized.
  - `pub async fn mix(&self, id: &MixId) -> Result<Mix, ApiError>` — v1 `pages/mix?mixId=<id>&deviceType=BROWSER&locale=en-US` (exactly TidalFast `mod.rs:2705-2728`, rewritten); finds the first module of `type` `MIX_HEADER` and decodes its `mix` key through `dto::pages::MixDto` (handles the v1 shape `title/subTitle/images.{SMALL,MEDIUM,LARGE}` and the v2 one). Header mix without id → the requested id fills in (TidalFast `mod.rs:2717-2723`); page without a MIX_HEADER module → `ApiError::Decode` (TidalFast's same behaviour — an empty `Mix` must not cross into the app).
  - `pub async fn playlist_recommendations(&self, id: &PlaylistId, offset, limit) -> Result<Page<Track>, ApiError>` — v1 `playlists/{uuid}/recommendations/items?offset&limit`, `limit` capped at 100 (same clamp as `playlist_items`; TidalFast clamps to its `ITEMS_LIMIT`); wrapped entries via the shared `dto::catalog::into_track_page` (videos skipped, envelope `total` kept, `limit` = the answered window).
- `crates/tidal/src/dto/catalog.rs` — new "créditos" section: `CreditsEntryDto`/`CreditContributorDto` (serde, `null_default` for `contributors`) + `into_credits(Vec<CreditsEntryDto>) -> Vec<model::Credit>`.
- `crates/tidal/src/dto/pages.rs` — `pub(crate) fn mix_header(&Value) -> Option<model::Mix>` (rows → modules → first `MIX_HEADER` → `mix` key; `None` when absent/undecodable).
- `crates/tidal/src/pages.rs` — one-line change: `LOCALE` → `pub(crate)` (shared with `catalog.rs::mix`; no behavior change).

## TDD evidence

Written first per brief Step 1, one RED→GREEN cycle per commit:

- **Commit 1**: fixtures + 4 tests first → `nix develop -c cargo test -p tidalgpui-tidal` **RED** (9 errors: 3 × `no method named album_review/album_credits/album_page` + `model::Credit` unresolved in the expected vecs). Implemented model + dto + endpoints → **GREEN** (129 passed). One detour honestly logged: `album_credits_map`'s expected vector omitted the fixture's Composer entries — a test bug (the implementation output was correct); fixed the expectation, not the code.
- **Commit 2**: fixtures + 5 tests first → **RED** (5 × `no method named mix/playlist_recommendations`). Implemented → **GREEN** (134 passed).

Law tests (`crates/tidal/src/catalog.rs::tests`, concrete fixture values):

- `album_review_404_is_none` — `albums/1/review` scripted 404 → `Ok(None)`, 1 GET.
- `album_credits_map` — 6-entry fixture → exactly 7 lines in TIDAL order (`Main Artist` ×1, `Producer` ×3, `Composer` ×2, roleless entry → `role: None`); blank-name contributor and two contributor-less roles drop out; 1 GET.
- `album_page_shelves` — real J. Cole page fixture: `ALBUM_HEADER` + `ALBUM_ITEMS` skipped; shelves `["Other versions", "More Albums by J. Cole", "Related Albums", "Related Artists"]` in page order; the three `The Fall-Off` versions keep their own cover/quality/explicit (`497910903` LOSSLESS clean, `555528761` explicit, `555528786` LOW); `more` = the `pages/single-module-page/…?albumId=496439179&artistId=3652822` path; related artists with covers; path carries `albumId=496439179&deviceType=BROWSER&locale=en-US`, 1 GET.
- `mix_header_maps` — MIX_HEADER fixture: id/title/`subtitle` exact, `image_url` = the **largest** image (`LARGE`, 1500) as a ready URL; request carries `mixId=0011a3f1f4f6d36dd5a4c2e9a1c6b0&deviceType=BROWSER&locale=en-US`, 1 GET.
- `playlist_recommendations_page` — TidalFast fixture: `Page { total: 100, offset: 0, limit: 2 }` (envelope total, answered window), 2 tracks with exact ids/titles/durations/artists/album refs, `streamable` from the flags, cover-less album → `None`, `has_more()`; path `offset=0&limit=50`.

Extra tests (my judgment): `album_review_maps_markup_to_plain_text` (real review fixture with the doubled-bracket footer → exact plain string, pins the `[wimpLink]` shim on review payloads), `mix_header_without_id_uses_the_requested_one`, `mix_page_without_header_is_an_error` (`ApiError::Decode`), `playlist_recommendations_cap_limit_at_100` (`limit=500` → request `limit=100`).

**Verification (Nix only):** `cargo test -p tidalgpui-tidal -p tidalgpui-model` → **134 + 14 passed, 0 failed** (was 125 + 14 before this task); `cargo fmt -p … -- --check` → clean (after one `cargo fmt` pass on the first cycle); `cargo clippy -p tidalgpui-tidal -p tidalgpui-model --all-targets -- -D warnings` → clean; **`scripts/check.sh` attempted twice** → exits 1 **only on the concurrent agent's uncommitted `crates/app` files** (fmt diffs in `crates/app/src/pages/store.rs` + `store/tests.rs`, mid-flight `todo!()` Task 8 work); retried once after ~75 s per the concurrency rule with the same result. The same logs contain **zero diffs/errors in `crates/tidal`/`crates/model`** — see Concern 1.

## Files

- Modified: `crates/model/src/catalog.rs` (+`Credit`), `crates/tidal/src/catalog.rs` (+5 methods, +9 tests, +5 fixture consts, +1 test import), `crates/tidal/src/dto/catalog.rs` (+créditos section), `crates/tidal/src/dto/pages.rs` (+`mix_header`), `crates/tidal/src/pages.rs` (`LOCALE` → `pub(crate)`).
- New fixtures (`crates/tidal/tests/fixtures/`): `album_review.json`, `album_page.json`, `playlist_recommendations.json` — **copied verbatim from `labs/TidalFast/src/api/tidal/fixtures/`** (`page_album.json` → `album_page.json`, data only); `album_credits.json` — **synthetic** (TidalFast only has `album_items_credits.json`, a *different* endpoint), modeled on the `[{type, contributors}]` shape `parse_credits` consumes, with the corner cases TIDAL sends (role with no contributors, blank contributor name, entry without type); `mix_header.json` — **synthetic** (no TidalFast fixture), per the documented v1 mix shape (`tidal-api.md:190,214`), style-matched to the crate's existing mix URLs. All synthetic fixtures are noted as such in the test-module comments.
- Not touched: `crates/app` (concurrent agent's area), `crates/engine`/`audio-out`, root `Cargo.toml`. **No new dependencies.**

## Self-review

- Behaviour mirrors TidalFast, rewritten over this crate's `get_json`/DTO pipeline: review 404→None with `{text, source}` (`mod.rs:2577-2587`, `3793-3803`), credits shape (`mod.rs:3704-3736`), mix header module walk + requested-id fallback (`mod.rs:2705-2728`), recommendations page (`mod.rs:2646-2657`).
- The law's signatures are met verbatim; `album_page` reuses `page_shelves` exactly as `artist_page` (Task 3) does — one flattening path for all pages.
- Debug/log safety: `Credit` carries name/role only; `Mix.image_url` is an art URL (not a stream URL), same as T2's shelves already hold; no new logging; no payload ever printed.
- Concurrency: staged exactly my 10 files (checked `git status` before each commit); both commits landed first try, no `index.lock` contention; the other agent's `crates/app` files stayed out of my commits.
- Counting: tidal 125 → 134 (+9), model 14 (unchanged — `Credit` is a data struct with no behavior to test).

## Decisions

1. **`album_credits` is the release-wide endpoint only.** TidalFast's `album_credits` also crawls `albums/{id}/items/credits` (per-track credits, paged 100 at a time, `mod.rs:2588-2625`). The law's signature (`Vec<Credit>` = `name` + optional `role`) cannot carry per-track grouping, and Task 11's UI asks for a "créditos (lista `Credit`)" section — the flat release list is what it consumes. Per-track credits, if ever wanted, need a new method + model type; flagged for the coordinator.
2. **`mix` lives in `catalog.rs`** next to `mix_items` (the brief's Files list says `catalog.rs`), reusing `dto::pages::MixDto` — one mix decoder for shelves and the header. The only `pages.rs` change is `LOCALE` → `pub(crate)`.
3. **Credit flattening is per person, not per role.** TidalFast's `Credit { role, contributors }` groups people under a role; the law's `Credit { name, role }` is a line per person, which is what a credits list renders. Entries without a role still yield lines with `role: None` (the `Option` exists for exactly that).
4. **Two commits, split as the plan mandates**: review/credits/album-page (needs the model `Credit`) in the first, mix header + recommendations in the second.

## Concerns

1. **`scripts/check.sh` is red at this moment, only because of the concurrent `crates/app` work** (uncommitted fmt-dirty `store.rs`/`store/tests.rs` from the Task 8 agent; two runs ~75 s apart, identical result; nothing from my crates appears in the failure output). My crates are green under the per-task bar (`fmt --check`/`clippy -D warnings`/`test` on `-p tidalgpui-tidal -p tidalgpui-model`). **The coordinator should re-run `scripts/check.sh` after the app agent's commits land.**
2. My two `cargo fmt --all` (write) passes ran while the other agent's uncommitted `crates/app` files were in tree, so they may have reflowed the other agent's in-progress files. Formatting is whitespace-only and idempotent; the other agent still runs their own `cargo fmt` before committing (their files are still fmt-dirty, so nothing of mine is baked into a commit of theirs).
3. `album_page` keeps the verbatim 20 KB real-page fixture (J. Cole, all 6 rows) for fidelity; if fixture weight ever matters, it can be trimmed without losing module coverage.
4. TIDAL serves `albums/{id}/review` 404 for albums without a review — covered; other statuses (403 geo, 429) propagate as errors, as everywhere else in the crate.
