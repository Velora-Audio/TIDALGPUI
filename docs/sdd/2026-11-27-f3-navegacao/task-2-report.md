> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 2 — Report: `tidal`: Home e shelves

## Status: DONE_WITH_CONCERNS

Commit: `9f3c1d9 feat(tidal): home e shelves` (on `main`, parent `2e2aba3`; one atomic commit, only `crates/tidal` touched — the concurrent `crates/app` work was left alone).

## Implemented

- `crates/tidal/src/pages.rs` (new, `pub mod pages` in `lib.rs`)
  - `impl TidalApi::home() -> Result<Vec<model::Shelf>, ApiError>` — v2 `home/feed/static` with `deviceType=BROWSER&platform=WEB&locale=en-US&limit=20`, following `page.cursor` up to 3 pages (`MAX_FEED_PAGES`); if the feed errors **or** returns empty, falls back to v1 `pages/home`; if both fail, the feed error is returned (it is the more informative one, as in the reference).
  - `impl TidalApi::page_shelves(path) -> Result<Vec<model::Shelf>, ApiError>` — dispatch by shape: path normalized (hosts, leading `/`, `v1/` stripped), `v2/` prefix routes to `Base::V2` (with `platform=WEB`), everything else to `Base::V1`; always `deviceType=BROWSER&locale=en-US`; the path's own query is forwarded (URL-decoded via the existing `url` dep) minus `countryCode/deviceType/locale/platform` (countryCode comes from the pipeline). `pages/data/<uuid>`, `pages/<slug>?…` and v2 view-all (`v2/artist/<MODULE>/view-all?artistId=&limit=&offset=`) all work.
  - Lazy shelves: a module/feed entry listed empty with a `dataApiPath`/`showMore.apiPath`/`viewAll` comes back as `Shelf { items: [], more: Some(path) }` — the app fetches on demand via `page_shelves`. No `fill_pending` port (the model has no `source` field; the brief's law says `more` carries it).
- `crates/tidal/src/dto/pages.rs` (new, `pub(crate) mod pages` in `dto/mod.rs`) — all page DTOs private, conversion to `model` in one place:
  - Envelope (rows/modules/items) read as `serde_json::Value` because TIDAL adds module/card types without notice and garbage must never error (unit-tested: `{}`, `[]`, `null`, `{"items":3}`, `{"items":[1,"x",null]}` → empty, no error); each known entity decodes into its typed DTO.
  - `MixDto` (both shapes: v1 `title`/`images.{SMALL,MEDIUM,LARGE}`, v2 `titleTextInfo`/`mixImages[]`; image = largest ready-made URL) and `VideoDto` (`imageId` cover uuid, numeric id) live **here**, not in `dto/catalog.rs` — decision documented: they are page-card shapes (mix appears in two shapes only inside pages/feeds; video only as a shelf card), while `dto/catalog.rs` keeps the v1 catalogue entities. `TrackDto`/`AlbumDto`/`ArtistDto`/`PlaylistDto` and the helpers `id_u64`/`null_default`/`artist_refs` are reused from the catalog (made `pub(crate)`).
  - Flattening: `SHORTCUT_LIST` → `ShelfLayout::Shortcuts` with `ShelfItem::Shortcut{title,image,path}` (path = `tidal:<kind>:<id>`, the app's `Page::from_uri` vocabulary); `COMPACT_GRID_CARD` → `Compact`; everything else `Cards`; v1 modules `Cards`. "Because you liked" header merged into the title. `MAGAZINE`/`FEATURED_PROMOTIONS`/`MULTIPLE_TOP_PROMOTIONS` → `ShelfItem::Promo{title,image,path}` with the **550x400-only** promo image as a cover uuid (the app builds `Image::url(550,400)`); path = normalized page path (`CATEGORY_PAGES`/`PAGE`), web URL (`EXTURL` http/https only — `javascript:` is dropped) or `tidal:<kind>:<artifactId>` for entity promos. Data pages `{items}` map `wrapped` first, else shape-guessing (uuid→PLAYLIST; numberOfTracks/cover + duration&album→TRACK else ALBUM; album→TRACK; mixType/mixImages→MIX; picture→ARTIST). Unknown module/item types skipped, never errors; entities with empty/zero ids dropped.
  - `normalize_path` / `v2_path` ported (v2 `viewAll` paths get the `v2/` mark, e.g. `v2/home/pages/your_mixes`).
  - No stream URLs in these payloads (only cover-art uuids / ready-made image URLs), so derived `Debug` on the DTOs is safe — per the brief.
- `crates/tidal/src/api.rs` — `testing::api` now also points `v2` at the test server (it only pointed `openapi`); needed for `Base::V2` tests and for later v2 tasks. No other change.
- Fixtures in `crates/tidal/tests/fixtures/`: `home_feed_v2.json`, `home_page_v1.json` (TidalFast `page_home.json`), `shelf_data.json` (TidalFast `page_data_playlists.json`) — copied verbatim (data only). `view_all_v2.json` is **synthetic** (noted): TidalFast has no v2 view-all fixture file; it is modeled on the real request/response shape asserted in TidalFast's own tests (`src/api/tidal/tests/catalogue.rs:27-37,93-97`: `GET /v2/artist/<MODULE>/view-all?artistId=…` answering `{"title":"Albums","itemLayout":"GRID","items":[{"type":"ALBUM","data":{…}}]}`).

## TDD evidence

Written first (tests failed to compile/run before the impl), then `nix develop -c cargo test -p tidalgpui-tidal` → **109 passed; 0 failed**, including:

- `pages::tests::home_v2_maps_shelves` — concrete values from the fixture: 5 shelves with exact titles (incl. "Because you liked Sample Record"), Shortcuts layout + 2 `Shortcut` items (DEEP_LINK skipped, exact path/image), `more = v2/home/pages/recommended_playlists`, playlist/album/video/track cards with exact ids/covers, lazy "Your mixes" shelf (`items` empty, `more = v2/home/pages/your_mixes`), and the request query (`deviceType/platform/locale/limit=20`, exactly 1 GET).
- `pages::tests::home_v1_fallback_when_feed_empty` — feed `{}` → v1 `pages/home`: 7 shelves with exact titles, promo cards (550x400 uuid image, `tidal:playlist:…` and `https://tidal.com/magazine` paths), v1 mix (largest image URL), album `more = pages/data/new-albums`, MIXED_TYPES_LIST with mix(v2 shape)+video; 1 GET to each endpoint.
- `pages::tests::home_follows_the_feed_cursor_at_most_three_pages` (extra) — 3 scripted feed pages: exactly 3 GETs, `cursor=c1`/`cursor=c2` on pages 2/3, no 4th page.
- `pages::tests::page_data_returns_shelves` — `pages/data/<uuid>?limit=20`: one untitled shelf, 2 playlists with exact uuid/title/squareImage/numberOfTracks; query forwarded (`limit=20`, deviceType, locale).
- `pages::tests::view_all_v2_path` — `v2/artist/ARTIST_ALBUMS/view-all?artistId=9&limit=50&offset=0` goes to `/v2/…` with all query params + `platform=WEB`; shelf titled "Albums" with 2 album cards (exact id/title/cover/tracks/releaseDate/artist).
- `pages::tests::unknown_module_types_are_skipped` — v1 page (SOME_NEW_THING, TEXT_BLOCK) and v2 feed (SOME_FUTURE_MODULE/HOLOGRAM, TEXT_BANNER) produce exactly the known shelves, no error.
- `dto::pages::tests` (3 unit tests): path normalization/v2 marking, garbage-never-fails, lazy module → `more` = dataApiPath before view-all.

Verification before commit: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` via `nix develop -c scripts/check.sh` → **exit 0** (14 suites ok; tidal 109 passed). The first `check.sh` run failed only inside `crates/app/src/router.rs` (the concurrent agent's uncommitted work); after waiting ~75 s and retrying once it passed without me touching `crates/app`.

## Files

- New: `crates/tidal/src/pages.rs`, `crates/tidal/src/dto/pages.rs`, `crates/tidal/tests/fixtures/{home_feed_v2,home_page_v1,shelf_data,view_all_v2}.json`.
- Modified (all inside `crates/tidal`): `src/lib.rs` (+`pub mod pages`), `src/dto/mod.rs` (+`pub(crate) mod pages`), `src/dto/catalog.rs` (3 helpers → `pub(crate)`, no behavior change), `src/api.rs` (`testing::api` also sets `v2`).
- Root `Cargo.toml` untouched — **no new dependencies**: only `serde`/`serde_json`/`url` (already deps) are used for query parsing; confirmed.

## Self-review

- Behavior mirrors the reference (TidalFast `mod.rs:2887-3017`, `pages.rs`) rewritten for the crate's typed-DTO + `get_json` pipeline: cursor loop capped at 3, feed-error/empty → v1 fallback with feed error preferred, lazy shelves via `more`, unknown types skipped, promo 550x400, "Because you liked" merge, layout mapping, shape-guessing for `{items}` pages.
- `page_value` re-sends the path's query decoded, skipping the params the pipeline owns — matches the reference's reserved-key list.
- Concurrency respected: only `crates/tidal` staged; commit succeeded first try (no index.lock contention this time).
- Debug safety: no stream URLs in home/page payloads; DTOs derive Debug only over cover uuids/URLs.

## Ported vs new

- Ported (rewritten, not copied): feed/home flattening rules, LIST_MODULES, wrapped `{type,item|data}`, promotions, lazy `dataApiPath`/`showMore`, cursor following, `normalize_path`/`v2_path`, shape-guessing, v1 rows/modules, "Because you liked" merge, layout mapping, `page_value` dispatch (v1/v2 + query forwarding + reserved keys).
- New (no reference equivalent): `ShelfItem::Shortcut`/`Promo` mapping onto the Task-1 model (the reference keeps rich `Promo`/`PageLink` structs the model doesn't have), `tidal:<kind>:<id>` paths for shortcuts/entity promos, `MixDto`/`VideoDto` in `dto/pages.rs`, the `v2` endpoint in `testing::api`.

## Concerns

1. **`CardMark` has no slot in the Task-1 model**: `model::Shelf`/`ShelfItem` (fixed by Task 1, and `model` is outside my allowed scope) carry no per-card marks, so the `upload`/`spotlighted`/`payToStream` flags of feed cards are parsed nowhere and dropped. Flag for a model follow-up (e.g. `Shelf.marks: Vec<CardMark>` aligned with `items`) before Task 10 renders uploads badges.
2. **`timeOffset` not sent** on the feed request (the brief's law lists only deviceType/platform/locale/limit; computing the local UTC offset would need a new dep or manual tz math) — noted, harmless for the feed.
3. **`view_all_v2.json` is synthetic** (shape taken from TidalFast's own test assertions, since no fixture file exists there) — the only non-copied fixture.
4. Entity promotions (`type: ALBUM` + numeric `artifactId`) become `Promo` with `path = tidal:<kind>:<id>` and **no full entity** — the reference keeps the entity inside the promo; the model's `Promo` has no item slot. Task 10 can navigate via the path but cannot show e.g. track count on the card.
5. Mix shortcut tiles have `image: None` (mix covers are ready-made URLs, `model::Image` is uuid-based; `model::Mix.image_url` carries the URL when the mix itself is the card).
6. `ShelfLayout::List` is never produced (nothing in the reference maps to it either); left for the app.

## Fix — `fix(model): cartões de shelf com marcas`

Resolves concern 1: `CardMark` now has a home and the v2 feed badges are no longer dropped.

- `crates/model/src/shelf.rs`: `pub struct ShelfCard { pub item: ShelfItem, pub marks: Vec<CardMark> }` (same derives as siblings); `Shelf.items` is now `Vec<ShelfCard>`; doc comment says marks are per-card badges (upload/spotlighted/payToStream).
- `crates/tidal/src/dto/pages.rs`: new `marks(&Value)` maps `upload` → `Upload`, `spotlighted` → `Spotlighted`, `payToStream` → `PayToStream` (enum order, deduped); unknown/false flags skipped. Flags are read on the card wrapper (`{type, …, data}`) **and** inside `data`, since the report did not pin which level carries them. Every card source now goes through `ShelfCard` and attaches marks: `wrapped`, `card_of` (entity cards / shape-guessing), `shortcut` (SHORTCUT_LIST), `promotion` (MAGAZINE / FEATURED_PROMOTIONS), `ITEM_LIST_WITH_ROLES`. `item()` stays the entity-only helper.
- Fixture: `home_feed_v2.json` "Recently played" gained a **synthetic** album card `{"type":"ALBUM","upload":true,"spotlighted":true,…}` (the repo has no real v2 feed with badges) — noted in the test.
- Tests: existing assertions moved to `.items[i].item`; new `pages::tests::marked_card_carries_badges` (badged card → `[Upload, Spotlighted]`; adjacent plain cards → empty marks) and `dto::pages::tests::marks_map_known_flags_and_skip_unknown_ones` (`payToStream` mapped, unknown `hologram` skipped, no flags → empty).
- Verification via Nix only: `cargo test -p tidalgpui-model -p tidalgpui-tidal` → 13 + 111 passed; `scripts/check.sh` → exit 0 (fmt, clippy `-D warnings`, workspace tests; 14 suites ok). Only `crates/model` and `crates/tidal` touched; `crates/app` and the root `Cargo.toml` untouched.
