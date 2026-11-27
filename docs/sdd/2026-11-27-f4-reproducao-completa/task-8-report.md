# Task 8 report — `tidal`: edição de playlist com etag

## Implemented

New module `crates/tidal/src/playlist_edit.rs` (+ `crates/tidal/src/dto/playlist_edit.rs`,
registered in `lib.rs` / `dto/mod.rs`), with append-only additions to
`crates/tidal/src/api.rs` (new transport methods; no existing line touched):

- `pub struct PlaylistEtag { pub etag: String, pub length: u32 }`
- `playlist_etag(&PlaylistId)` — GET `playlists/{id}/items?limit=1&offset=0&order=INDEX&orderDirection=ASC`,
  returns the response `ETag` header + `totalNumberOfItems`; on 5xx (v1 broken by a
  video in the list) falls back to `playlists/{id}` (same ETag,
  `numberOfTracks + numberOfVideos`).
- `add_tracks(&PlaylistId, &[TrackId], Option<u32>)` — POST form `trackIds`
  (comma list), `toIndex` (given or `length`), `onArtifactNotFound=SKIP`,
  `onDupes=ADD`, fresh etag in `If-None-Match`; **412 → exactly one retry with a
  fresh etag**; returns the new `PlaylistEtag` (fresh read after the edit).
- `remove_tracks(&PlaylistId, &[u32])` — positions sorted **descending**, deduped,
  DELETE `playlists/{id}/items/{i,j,k}` in chunks of `REMOVE_CHUNK = 50`
  (ported constant), each with `order=INDEX&orderDirection=ASC`, fresh etag,
  412 retry once; returns the new `PlaylistEtag`.
- `positions_of(&PlaylistId, &[TrackId])` — scans `playlists/{id}/items` pages in
  order (limit 100) mapping **every occurrence** of each requested track id to its
  absolute position (`page.offset + slot`); videos occupy their position as an
  empty slot (they are not tracks) so positions stay addressable.
- `reorder_tracks(&PlaylistId, range_start, insert_before)` — POST
  `playlists/{id}/items/{range_start}` form `toIndex=insert_before`, etag + 412
  retry once.
- `set_playlist_cover(&PlaylistId, &[u8])` — validates (≤ 20 MB, JPEG/PNG only,
  ≤ 8192 px/side, decode alloc cap 128 MB, EXIF orientation applied), downscales
  preserving aspect to ≤ 640, flattens alpha onto white, re-encodes
  640/480/320 × q90/80/70/60 until the **base64 ≤ 256 000 bytes**; then uploads
  via the reference's signed-PUT primitives implemented faithfully:
  `POST artworks` (OpenAPI JSON:API `{mediaType:"IMAGE", sourceFile:{md5Hash,size}}`)
  → `data.id` + `data.attributes.sourceFile.uploadLink{href,meta{method,headers}}`;
  signed PUT of the raw JPEG bytes (no token, URL never logged, `without_url` on
  errors); then `PATCH playlists/{id}/relationships/coverArt`
  `{"data":[{"id":artwork,"type":"artworks"}]}` (the OpenAPI playlists API exposes
  `coverArt`, same shape as the album call in the reference; the reference itself
  only pins the album variant — documented here).
  `PreparedCover::matches_remote` confirms a remote image by **decoded pixels**
  (not URL), as in the reference.

New transport in `api.rs` (append-only): `get_json_etag` (GET pipeline + ETag
header), `send_write`/`send_raw` (POST/PATCH/DELETE with form or JSON:API body and
extra headers; same discipline as `get_json`: 6-permit semaphore, shared 429
cooldown, one token refresh, retries on network/5xx/truncated body; log carries
only method, bare path, status, ms), `put_signed` (signed upload PUT, no token,
URL never logged), `pub(crate) RawReply`/`WriteBody`.

## Dependencies (pre-flight verified)

Plan law "no new dependency": `image` 0.25 (features jpeg+png, EXIF via
zune-jpeg) and `md-5` 0.10 were **already in `Cargo.lock`** (compiled via gpui).
Adding them as direct deps of `tidalgpui-tidal` changes only the
`tidalgpui-tidal` dependency list in the lock — `git diff Cargo.lock` shows zero
new `[[package]]` entries. Both documented in `THIRD-PARTY.md`.

## TDD evidence

Tests written first in `playlist_edit.rs` (scripted `TestServer`, incl. 412
sequences); all network tests run only against 127.0.0.1. Binding names, all green:

- `etag_add_with_412_retry` — etag read v1 → POST 412 → etag read v2 → POST 200;
  asserts `If-None-Match` v1 then v2, form fields, returned etag/length.
- `add_appends_with_dupe_skip_flags` — `toIndex=0` when asked, `toIndex=length`
  on append, `trackIds` comma list, `onArtifactNotFound=SKIP`, `onDupes=ADD`,
  empty list does no mutation.
- `remove_maps_positions_desc` — two pages scanned, video slot empty, duplicate
  occurrences mapped (`[0, 100, 101]`), single DELETE `items/101,100,0` with
  `order=INDEX&orderDirection=ASC` + fresh etag.
- `remove_chunked_highest_first` — 120 positions → 3 DELETEs (50/50/20),
  highest first (`119,…,70` then `69,…,20` then `19,…,0`), each with its own
  fresh etag.
- `reorder_moves_range` — POST `items/4` form `toIndex=1` with etag.
- `playlist_etag_falls_back_when_v1_breaks_on_a_video` — items 500 →
  `playlists/{id}` etag + tracks+videos count.
- `cover_downscaled_to_fit` — synthetic 1200×600 transparent PNG (generated in
  the test, no binary fixture) → `POST /v2/artworks` (md5+size+mediaType) →
  signed PUT `image/jpeg` with the meta headers and **no** Authorization →
  PATCH `relationships/coverArt`; sent JPEG decodes to 640×320, alpha flattened
  to white.
- `cover_rejects_oversized` — > 20 MB rejected before any network call (server
  saw zero requests); GIF/non-image/8193 px rejected; 8192 px accepted.
- Plus pure unit tests: downscale/payload fit, pixel-based `matches_remote`
  (same pixels in PNG container = match, different pixels = no), detailed noise
  image still fits.

`nix develop -c cargo test -p tidalgpui-tidal` → **184 passed, 0 failed**.

## check.sh

`scripts/check.sh` (fmt --check, `clippy --workspace --all-targets -D warnings`,
`cargo test --workspace`) run green (exit 0) on the exact committed tree.

## Files

- `crates/tidal/src/playlist_edit.rs` (new; API + cover prep + tests)
- `crates/tidal/src/dto/playlist_edit.rs` (new; DTOs + tests)
- `crates/tidal/src/api.rs` (+237 append-only: new transport methods)
- `crates/tidal/src/lib.rs`, `crates/tidal/src/dto/mod.rs` (one line each)
- `crates/tidal/Cargo.toml`, root `Cargo.toml`, `Cargo.lock` (image/md-5 edges only)
- `THIRD-PARTY.md` (image, md-5 entries)

## Self-review

- 412 retry is exactly once, with a fresh etag read (matches reference
  `playlist_edit`); edits return a fresh `PlaylistEtag` read after success so
  callers get etag+length of the new state (the reference only extracts
  `lastUpdated` for optimistic UI — noted difference, deliberate).
- Remove is positional and highest-first in chunks of 50 (`REMOVE_CHUNK` ported);
  `positions_of` keeps video slots addressable.
- Secrets discipline: signed upload URL never logged (`log::debug!` prints only
  the status), errors use `without_url()`, form bodies never logged; the
  test-server `Debug` impls stay untouched.
- Cover limits ported verbatim from the reference (256 000 base64, 20 MB, 8192²,
  128 MB alloc, EXIF, alpha-on-white, 640/480/320 × 90–60).

## Concerns

- `set_playlist_cover` attaches the artwork via `PATCH playlists/{id}/relationships/coverArt`
  (to-many, same body shape as the reference's album call); the TidalFast repo
  only documents the album variant live — the playlists OpenAPI lists
  `coverArt`, but it was not exercised against the live API here.
- The upload sends the raw JPEG bytes (like the reference's `put_upload`); the
  256 KB bound is enforced on the base64 length during preparation, as in the
  reference.
- Concurrency: another agent was mid-edit on `crates/tidal` (`events.rs`,
  `tokens.rs`, `config.rs`, `lib.rs`, root `Cargo.toml`) when this task ran.
  My commit stages **only this task's files/content** (selective blobs), leaving
  their uncommitted work untouched in the working tree. Verification
  (`cargo test`, clippy, `check.sh`) ran in an isolated git worktree at HEAD +
  this change because their in-flight `events.rs` did not compile at the time.
- `api.rs` gained a second copy of the request pipeline (`send_raw`) instead of
  refactoring `get_json`, to keep the shared file append-only during the
  concurrent edit; a follow-up could unify them once both tasks land.
