# F6 recon: Library (favourites, history, save for later, downloads, offline, statistics)

Date: 2026-11-27. Read-only investigation; no project file was changed.

Path prefixes used in citations:

| Prefix | Directory |
|---|---|
| `TF/` | `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/` (`TF/../` = repo root) |
| `TL/` | `/home/gusmunix/Developer/Velora Audio/talune-core/` (reviewed) |
| `MONO/` | `/home/gusmunix/Developer/Velora Audio/labs/monorepo-candidate/talune/` (unreviewed) |
| `S/` | `/home/gusmunix/Developer/TidalGPUI/source/` |

Roadmap: F6 row and exit criterion `S/docs/superpowers/plans/2026-11-26-roadmap.md:22`, parity list `:39`. Spec for `library`: `S/docs/superpowers/specs/2026-11-26-tidalgpui-design.md:134-137`. `S/crates/library/src/lib.rs:1` is only a doc comment today; its only dependency is `model` (`S/crates/library/Cargo.toml`).

## 0. Findings that change the plan

1. **Offline start currently lands on the login screen.** Session restore calls `api.me()`; a network error becomes `SignedOut` (`S/crates/app/src/session.rs:603-679`) and the shell shows login outside `SignedIn` (`S/crates/app/src/shell/mod.rs:623-645`). A downloads store alone cannot meet the exit criterion.
2. **Playing needs the network before the engine is reached.** `resolve_one` calls `api.track` and `api.playback_info` (`S/crates/app/src/player.rs:2332-2362`).
3. **`listens.jsonl` is too thin for history and statistics**: no names, artists, album, quality or account (`S/crates/app/src/play_report.rs:930-945`).
4. **A downloaded DASH stream must record its container.** `container_of(codec)` maps `flac` to raw FLAC (`player.rs:2409-2415`), but DASH FLAC is FLAC in MP4.
5. **The current byte fetch is unfit for downloads**: whole body into RAM (`S/crates/tidal/src/api.rs:210-231`) under a 30 s total client timeout (`S/crates/tidal/src/http.rs:83-89`).
6. **TidalFast uses no SQLite.** All its persistence is JSON, JSONL and opaque blobs, so the `library` schema is new design.

## 1. TidalFast parity files

### 1.1 Storage map

| Data | Where | Format | Citation |
|---|---|---|---|
| Local history | `state/history.json` | JSON array of `PlayHistory`, 0600 | `TF/paths.rs:123`, `TF/history.rs:81-107` |
| Liked songs cache | `cache/liked-songs/<account>` | versioned JSON per account | `TF/paths.rs` (`liked_songs_cache_file`), `TF/liked.rs:13-22,374-387` |
| Save for later | none (memory only) | TIDAL side | `TF/save_later.rs:1-5,137-161` |
| Recent searches | `settings.json` `recent_items` | JSON | `TF/recent_searches.rs:5-9`, `TF/settings.rs:399-402` |
| Listen log | `state/listens.jsonl` | JSONL with version header | `TF/play_stats.rs:26-60`, `TF/paths.rs:146` |
| Kept collections | `state/downloads.json` | JSON array, private | `TF/paths.rs:129`, `TF/app/downloads.rs:1075-1085` |
| Download queue | `state/download-queue.json` | JSON, private, removed when empty | `TF/app/downloads.rs:55-73,325-372` |
| Offline audio | `state/offline/<sha1>.bin` + `.json` | raw stream bytes + sidecar | `TF/paths.rs:198`, `TF/tidal_engine/store.rs:32-35,141-157` |
| Audio cache | `cache/audio/` | same shelf format, LRU | `TF/tidal_engine/store.rs:276-397` |

Atomic writes go through `fastframe_file` and a writer thread (`TF/file_writer.rs:1-60`). User-facing table: `TF/../docs/_reference/settings-and-files.md`.

### 1.2 `history`

- Record: `{track, played_at (RFC3339), context}`; `context` is always `None` locally (`TF/history.rs:111-122`).
- Counts after `min(30 s, half the track)`, floor 1 s (`history.rs:15-31`). Recorded **during** playback when the threshold is crossed, paused time excluded, once per track (`TF/app.rs:13211-13252`).
- Cap `KEPT = 500` (`history.rs:19`). A bad record is skipped on load, not the whole file (`:45-57`). A failed write stays dirty (`:73-108`). Saved also on suspend/session end (`TF/app.rs:13050-13057`). Clear: `app.rs:12071`.
- Sync: local + TIDAL `recently-played`, merged for display only. A remote play within `SAME_PLAY = 60 s` of a local one with the same URI is the same play, one-to-one; two plays from one source are never merged; no timestamp sorts last (`history.rs:21-23,162-212`). Rebuilt in `app.rs:8945`; remote pages go backwards with a `before` cursor and dedupe on `(uri, played_at)` (`app.rs:8955-9000`, `load_recents` `:5423`).
- The header comment says TIDAL does not record other apps' plays (`history.rs:3`), while the API notes say play reporting makes them count (`TF/../docs/_reference/tidal-api.md:580`). With reporting on, the merge is what prevents duplicates.

### 1.3 `liked`

- TIDAL is the source of truth; local file is a per-account metadata cache. `VERSION = 1`, `FRESH_SECONDS = 15*60` (`TF/liked.rs:10-11`).
- Cache: `{version, account_id, items, total, next_offset, refreshed_at, changes}`; incoherent or wrong-account files are misses (`liked.rs:13-38,374-378`).
- Optimistic edit: `change()` stores an override (`:179-201`), `confirm()` finalises or inverts it (`:203-212`). Only **confirmed** changes are persisted (`:353-358`), so an unanswered write is lost on quit; there is no offline outbox.
- A confirmed override is retired only by a refresh started after the write that agrees (`:142-156`).
- Refresh keeps old rows until the new prefix reaches `max(len, 50)` (`:109-115,136-146`). Checkpoint every 500 new rows or on completion (`:331-345`).
- App: recheck 5 s after a confirmed write (`app.rs:8048`); load/refresh logic `app.rs:13610-13710`; optimistic save for all kinds `app.rs:10695-10712`; failure reverts and toasts (`app.rs` around `:8022-8043`).
- Write endpoints: `POST users/{id}/favorites/{track|album|artist|video}s` form `trackIds` (retry with singular name on 400), `DELETE .../{id}` (404 = success), playlists via follow/unfollow, mixes `PUT v2/favorites/mixes/{add,remove}` (`TF/api/tidal/mod.rs:1230-1300`). Reads: `order=DATE&orderDirection=DESC` (`:1130-1145`).

### 1.4 `save_later`, `app/save_later`, `ui/save_later`

- Endpoint: `openapi.tidal.com/v2/userCollectionSaveForLaters/me/relationships/items`, GET `?include=items&page[cursor]=`, POST/DELETE body `{"data":[{"id","type"}]}` (`TF/api/tidal/save_later.rs:1-11,53-89`).
- Kinds: albums, tracks, artists, playlists, videos; no mixes (`TF/save_later.rs:11-42`).
- State: ordered ids, member set, details map, `wishes`, `in_flight`, cursor (`:137-161`). `is_saved` prefers the wish; `None` until loaded (`:170-176`). A first page replaces the list but re-applies wishes (`:210-230`).
- Writes are serialised per item; a newer wish is sent after the answer; failure of the current wish rolls back (`TF/app/save_later.rs:98-165`).
- All list pages are read once at sign-in; row details fetched in batches `DETAIL_BATCH = 60` (`app/save_later.rs:7-65,114-134,166-174`).
- UI: 6 tabs, cards per kind, offline/empty/error states (`TF/ui/save_later.rs:18-59,70-177`). `app/save_later.rs:67-73` also hosts Purchases (F8, not F6).
- No offline availability (`offline_blank`, `app.rs:12458`). The TidalGPUI spec wants it in SQLite (spec `:135`): that is an addition over parity.

### 1.5 `recent_searches`

- Local only; TIDAL has no endpoint for the card (`TF/recent_searches.rs:1-9`, `tidal-api.md:289-292`).
- Stores **opened items**, not typed text: `{kind, id, title, names, images}` (`:23-45`). `MAX_ITEMS = 12`, `KEPT_WIDTHS = [64,160]` (`:15-21`). Dedupe by `(kind,id)`, move to front (`:118-145`). Word-prefix match (`:129-135`).
- Recorded for any action taken on the search page (`app.rs:10814`); clear at `app.rs:11675`. Offline mode sends no search or suggestion (`app.rs:6355-6395`).

### 1.6 `play_stats`

- Every finished listen is appended whether or not reporting is on (`TF/play_report/mod.rs:225-240`).
- Record keys: `t` start ms, `l` listened ms, `d`, `c` completed, `tr`, `tn`, `al`, `an`, `ar` `[(id,name)]`, `cx` (`TF/play_stats.rs:34-60`).
- Header `{"tidalfast_listens":1}`; newer version refused; torn last line closed before the next append and skipped on read (`:26-27,126-192`).
- `MAX_RECORDS = 200_000`, `SLACK = 10_000`, atomic compaction (`:28-31,151-153,194-210`).
- Stream rule: `>= 30 s` or half (`TF/play_report/listen.rs:15-25`). Completed slack `clamp(dur/10, 1.5 s, 13 s)` (`:27-35`).
- Report: totals (time, streams, listens, skips); ranges all/today/week/month/year/last N/between; day/week/month/year buckets; top tracks/artists/albums by plays and by time (default top 50); hour-of-day and weekday; current and longest streak (all time); active days; local time zone (`:215-261,263-332,430-553`).
- Consumed by My Activity (`TF/activity.rs:384`, `TF/backend.rs:2759`); that page is roadmap F8, so F6 needs the queries, not necessarily the page.

### 1.7 `app/downloads`

- Unit of work is one song per job (`TF/backend.rs:943`, `app/downloads.rs:288-299`).
- Collections (album, playlist, mix, artist) are kept as `{head, tracks, skipped, unavailable}` (`TF/model.rs:2132-2153`). States: Waiting, Active(bytes,total), Paused, Failed (`:2164-2170`).
- Constants (`app/downloads.rs:21-38`): `RESERVE = 256 MiB`, `AUTO_RETRIES = 2`, `COOL_FIRST = 20 s`, `COOL_LONGEST = 300 s`, `SAVE_EVERY = 3 s`, `LIST_EVERY = 5 s`, `READ_GIVE_UP = 120 s`, `SYNC_EVERY = 600 s`. Size estimate per song 5/10/35/90 MiB (`:75-85`).
- Quality: `download_quality` setting, empty = streaming quality (`:148-153`, `TF/settings.rs:335-342,702-711`). Concurrency default 2, clamp 1..=6; metered off (`settings.rs:594-596,714-716`).
- Gate: not paused, not offline, network reachable, unmetered unless allowed, not cooling, disk >= RESERVE (`downloads.rs:208-300`).
- Failure policy (`:741-796`): disk full → pause all; unavailable → drop and remember; rate limit → cooldown doubling (halves on success `:702`); other non-final → 2 retries with 5 s × attempt; final (sign-in, lossy, subscription, quota) → Failed. Classification is by **error substring** (`:87-117`); port with typed errors.
- Late answers of cancelled jobs are ignored via a `stopped` set (`:454-460,671-737`).
- Queue restore after restart: active becomes waiting; paused and failed kept (`:374-425`).
- Sync (`:828-1059`): one collection read at a time, at most every 10 min; albums only while incomplete; an empty answer for a non-empty collection is ignored (`:907-913`); space check `missing × estimate + RESERVE <= free` (`:914-936`); removed songs released, new ones queued with their position.
- A song shared by collections is queued once and noted on the others (`:686-698,1061-1073`); removing a collection keeps shared songs (`:518-571`).
- Videos are left out (`tidal-api.md:271`).

### 1.8 `tidal_engine/store.rs` (what is actually downloaded)

- **The stream bytes exactly as sent** (BTS single file, or DASH init + media segments concatenated), plus a sidecar. Not the manifest, no URLs (`store.rs:4-10,41-66`).
- Sidecar: uri, track details, mime, codec, quality, rate, depth, loudness, `ends` (segment boundaries), size, `contexts`, `single` (`:41-66`).
- File name = SHA-1 of `("tidal-offline", uri)`; one copy per track regardless of quality (`:147-157,551-553`). The cache key includes quality (`:313-315`).
- A lossy answer to a Lossless/Max request is rejected; older lossy copies get replaced (`:72-81,729-757,768-773`; `app/downloads.rs:486-502`).
- Whole-entry rule: sidecar present and audio length == `size`, else dropped (`:188-213`). Audio written first, sidecar last (`:215-223`).
- Ref counting: removed only when no context and not `single` (`:83-88,606-627`).
- Cancel takes a commit lock so a cancelled job never reaches disk (`:454-486,805-818,863-869`).
- **Resume**: within a job, HTTP Range from the first missing byte, expired URL refreshed (`TF/tidal_engine/buffer.rs:1209-1270,1390`; `store.rs:399-417`). Constants `JUMP 512 KiB`, `CHUNK 64 KiB`, `ATTEMPTS 4`, `OUTAGE 20 s`, `MAX_PAUSE 3 s`, `REFRESHES 3` (`buffer.rs:36-51`). **Across restarts there is no byte resume**: `.part`/`.spill` files are swept on open (`store.rs:225-240,537`).
- Download HTTP client: connect 10 s, timeout 120 s (`TF/backend.rs:2651`, `TF/http.rs:128-148`).
- Gap to avoid: a crash between audio rename and sidecar write leaves an orphan `.bin`; the sweep only removes `part`/`spill` (`store.rs:217-240`).

### 1.9 `ui/downloads`

Queue panel with per-song progress and pause/resume/cancel/retry, pause all, retry failed, cancel all; kept collections; offline banner, blank page, "Go online" (`TF/ui/downloads.rs:1-140` and following). Storage usage line (`TF/ui/collection.rs:4449-4463`). Synthetic context `tidal:offline` plays everything kept (`ui/collection.rs:4403-4429`). Offline rows not kept are greyed (`TF/ui/widgets.rs:1720`).

### 1.10 `diskspace`

`available(path)`: walks to the nearest existing directory; `statvfs` `f_bavail × f_frsize`, or `GetDiskFreeSpaceExW`; `None` if unknown (`TF/diskspace.rs:6-52`).

### 1.11 `cleanup`

One-time removal of folders left by removed TidalFast features (milkdrop, skins, themes), guarded by a generation marker written only when all removals succeed (`TF/cleanup.rs:1-98`). **Nothing in TidalGPUI matches these**; port at most the pattern (retiring `listens.jsonl`). It is not offline-storage cleanup. The audio cache eviction is `store.rs:370-387` (default 1024 MB, floor 64 MB: `TF/settings.rs:592-593`, `TF/app.rs:13834-13835`).

### 1.12 Offline mode and resolution

- Two flags: `settings.offline_mode` (user switch, persisted, `TF/settings.rs:441-443`) and `app.offline` (demo/tests, `TF/app.rs:408`, `TF/backend.rs:1346-1352`). Port only the first.
- Process-wide HTTP guard, error `"Offline mode is on"` (`TF/http.rs:9-47`; also checked per download span, `buffer.rs` `fetch_span`).
- `network_reachable = system_link_up && !offline_mode` (`app.rs:2358-2372`); link state from `fastframe-power` (`app.rs:13041-13043`). Toggle: `apply_offline_mode` (`app.rs:12515-12540`), turning off sends `GoOnline`.
- Pages never read show a blank state (`app.rs:12458-12505`).
- Engine context resolution: `tidal:offline` lists all; otherwise try online, and on **any** error fall back to kept tracks by context order, single track or URIs; not for autoplay (`TF/tidal_engine/mod.rs:2389-2428`; saved-queue fallback `:2431-2465`; metadata fallback `:941-946`).
- Per-track open: **offline copy first, even online**, then cache, then network (`TF/tidal_engine/decode.rs:860-905`).
- Losing the network holds the song; downloaded songs keep playing (`TF/../docs/_reference/how-it-connects.md:91-112`).

## 2. Talune

### 2.1 What exists (`TL/crates/talune-library`)

- `rusqlite 0.32` `bundled`, plus `chrono`, `tokio`, `talune-api`, `talune-protocol` (`Cargo.toml`). ~4.6k lines, 72 tests.
- Schema in one `const SCHEMA` (`src/lib.rs:21-121`): `favorites`, `downloads`, `play_history`, `queue_state`, `sync_meta`, `settings`, `scrobbles`, `recent_origins`, indexes. WAL.
- **Migrations are hand-rolled**: `CREATE IF NOT EXISTS` + `ensure_column` (`PRAGMA table_info` + `ALTER TABLE`) and an unconditional `user_version = 8` (`lib.rs:444-505`). The version is written, never used as a gate, so older code would restamp a newer database. No migration crate.
- **Async story is weak**: `Library` holds one synchronous `Connection` (`:422-425`); `sync_favorites` is `async` and holds `&mut` across network calls (`:506-524`); the dispatcher opens a new `Library` (re-running migrate) per request on the async path, and I found no `spawn_blocking` there (`TL/crates/talune-engine-dispatch/src/library.rs:62,123,137,159,171`). No `busy_timeout` set in the crate's schema/open.
- Per-account database file `library-{uid}.sqlite` (`lib.rs:437-442`).
- Favourites sync: pages of 100, one transaction per page, upsert with `COALESCE`, then delete rows whose `synced_at` differs (`lib.rs:506-524,1467-1596`). `mark_saved` writes a minimal row after the API confirms; `SavedState` returns unknown until first sync (`:1102-1146`; spec `TL/docs/specs/library.md`).
- History: one row per play with metadata snapshot, pruned to `HISTORY_LIMIT = 5000` on each insert (`lib.rs:123,915-990`); cursor pagination `played_at:id`, eligible = completed or >= 30 s with a title (`src/history.rs:30-109`). No "half of a short track" rule. `recent_origins` aggregate capped at 100.
- **Downloads are only an index**: `downloads(track_id, path, quality, size_bytes, downloaded_at)`; `index_downloads` scans a folder for `<id>-*.flac|m4a` and guesses quality from the extension (`lib.rs:829-905`). No downloader, queue, collections, progress, loudness or container. `talune-playback/src/cache.rs` is an 8 GiB audio cache with `.part` writes, unrelated to that table.
- `reset()` wipes everything (`lib.rs:1373-1381`).
- `TL/docs/specs/2026-11-10-fila-offline-favoritar.md` designs a `pending_saves` outbox (v9): last intent wins, 500 cap, 30 days, backoff 60 s → 1 h, sync must respect pending rows. **Spec only**: no `pending_saves` in code.

### 2.2 Monorepo divergence

`MONO/core/crates/talune-library/src/*.rs` is identical to the reviewed repo (diff of all four files is empty). The only difference seen is `publish = false` in `MONO/core/crates/talune-library/Cargo.toml`. I compared only this crate; other monorepo crates were not diffed.

### 2.3 Verdict

Use reviewed Talune as the **base for table shapes and query behaviour**, not as a crate to copy.

| Aspect | Take | Replace |
|---|---|---|
| Tables | `favorites`, `play_history`, per-account file, `sync_meta` | `downloads` (extend), drop `queue_state`, `settings`, `scrobbles` |
| Logic | upsert + stale delete, `SavedState` unknown, cursor paging, outbox spec | coupling to `talune-api`/`protocol`, `serde_json::Value` parsing in the store |
| Migrations | none | `rusqlite_migration` |
| Async | none | one DB thread owning the connection, command channel (`async-channel` is already a workspace dep); `library` stays tokio-free |

Versions on crates.io today: `rusqlite 0.43.0` (MIT, MSRV 1.89), `rusqlite_migration 2.9.0` (Apache-2.0, MSRV 1.89, depends on `rusqlite ^0.43`). Toolchain is 1.98.0 (`S/rust-toolchain.toml`). `refinery 0.10` also exists but is heavier. Add THIRD-PARTY entries; `bundled` compiles C, so check the flake and the Windows/macOS builds.

If the sync "delete not seen" is ported, guard it: delete only after all pages arrived and never rows with a pending write; Talune ends a sync on any empty page (`lib.rs` end of `sync_kind`), which then deletes the rest.

## 3. Our state on main

### 3.1 What is stored

| Data | Location | Account scoped | Citation | F6 relation |
|---|---|---|---|---|
| Home and playlist snapshots | `cache/{home,library}/<hex>.json` | yes, purged on logout | `account_cache.rs:1-17,79-165`; `pages/store.rs:387` | coexist |
| Queue session | `state/queue/<hex>.json` | yes, purged on account change | `queue_session.rs:45-80`; `player.rs:1397-1416` | coexist (spec lists it for `library`; moving it buys nothing) |
| Shuffle/autoplay memory | `state/recent_plays.json` | no | `engine/src/recent.rs:1-34`, `engine/src/player.rs:64,726` | **keep**: ids only, and engine must not depend on `library` |
| Unsent play reports | `state/play-reports.json` | per event `user_id` | `play_report.rs:39-42`, `Pending` / `EventQueue` | keep |
| Local listens | `state/listens.jsonl` | **no** | `play_report.rs:922-995` | **replace** with a `listens` table |
| Settings | `config/settings.json` | no | `settings.rs:46-143` | keep; add offline/download keys |
| Lyrics cache | `cache/lyrics` | no | `shell/now_playing.rs:467` | keep |
| TIDAL grant | OS keyring | has `user_id` | `tidal/src/auth/grant.rs:10-36` | source of account id offline |

(App paths are under `S/crates/app/src/` unless noted.)

Also missing: favourite **writes** in `tidal` (only reads: `tidal/src/collection.rs:61-125`; the "heart" is render-only per the F3 plan `:151`), save-for-later endpoints, recent searches (no match in `app`, `tidal`, `model`). `recently_played` exists (`tidal/src/collection.rs:205-215`) and returns `playedAt`. I found no network reachability monitor in `app` or `desktop-platform`.

### 3.2 Can history and stats derive from `listens.jsonl`?

Present: `t, l, d, c, s, tr, cx` (`play_report.rs:930-960`).

- Derivable: totals, streams, skips, time buckets, hours, weekdays, streaks, top tracks by id.
- Not derivable: names, artists, albums, top artists/albums (catalog lookups, impossible offline), quality, account.
- No version header, no cap. `append` does not close a torn last line (`:966-976`), so after a crash the next record is glued to it and both are lost (TidalFast handles this, `play_stats.rs:142-145`).
- A listen is written only when it **ends** (`ListenTracker::observe`/`finish`, `:278-339`): history would update later than TidalFast, and a crash loses the current one.
- Offline plays are logged but **not queued for TIDAL** when there is no `api` (`:1022-1036`). With an offline session, queue them using the grant's `user_id`.

Recommendation: a `listens` table is the single source for history and statistics. Enrich `ReportTrack` from `TrackMeta` (title, artists with ids, album), store the account, and have `Reporter::on_listen` write through a sink instead of the JSONL file. Import old lines once (null metadata), then rename the file. Update `power.rs:203`, which asserts on `LISTENS_FILE`. For "appears at 30 s", add a separate threshold event, or accept end-of-listen (decide in the plan).

### 3.3 Plugging local playback into the engine seams

Seams: `Resolver::resolve(&Track) -> ManifestSpec` and `Fetch::get_bytes(url)` (`engine/src/source.rs:74-97`); resolution happens at track start, preload and hold retry (`engine/src/player.rs:1160,1764,2208`).

Recommended:

1. Add `ManifestSpec::LocalFile { path, container }`. `open_source` (`source.rs:360-379`) reads the file itself. No fake URL through `TidalFetcher`, and no `record_fetch`, so the adaptive meter ignores local reads (below `MIN_BYTES`, `engine/src/adaptive.rs:30-105`). Keep paths out of `Debug` and errors like the existing variants.
2. App `LibraryResolver` wraps `TidalResolver` (`player.rs:2421-2478`): local entry first (no session needed), else delegate; offline mode with no copy → `Permanent` (skip), never `Transient` (which holds forever).
3. DASH download = init + segments concatenated, `Container::Mp4`. The MP4 path already reads the whole stream (`engine/src/decode.rs:221-239`) and `frag.mp4` is among the fixtures. Seek decodes and discards from zero (`source.rs` `feed`).
4. Missing or short file → `Permanent` and mark the row broken.

Alternative without touching the engine: `HttpFile{url:"offline:<key>"}` plus a composite `Fetch`. Smaller, but pollutes the meter and uses string URLs.

Limit: `MAX_MP4_BYTES = 256 MiB` (`decode.rs:31`) applies to DASH hi-res too; by my estimate a ~5 Mbit/s 24/192 track crosses it at about 7 minutes. Whole-track RAM use was deferred to F6 by ruling (`docs/reviews/f2-final-review.md:82-88`, `docs/superpowers/ledger.md:45`), and the F2 plan also deferred the disk cache to F6 (`plans/2026-11-26-f2-tocar.md:23`).

### 3.4 App-side blockers for offline

| Blocker | Citation | Change |
|---|---|---|
| Restore needs `me()` | `session.rs:603-679` | offline signed-in state from grant `user_id`; reconnect later |
| Login screen outside `SignedIn` | `shell/mod.rs:623-645` | treat offline as signed in |
| `play_ids`/`play_context` wait for an API | `player.rs:631-700` | allow local resolution |
| Metadata from API; `Started` needs `meta` | `player.rs:2332-2362,1144-1147` | metadata from `library` |
| Restored context refetched from API | `player.rs:2562-2601` | fall back to stored order |
| Stream resolver/fetcher need a session | `player.rs:2442-2447,2693-2712` | local first |
| `session_changed` stops playback outside `SignedIn` | `player.rs:1359-1416` | offline must not count as logout (queue purge too) |
| Cover art over HTTP, memory only | `app/src/http.rs:1-80` | store cover with the download, or accept placeholders |
| No offline switch, no HTTP guard | `tidal/src/http.rs:83` | guard in `tidal`, setting in `app` |

## 4. Legal / DRM: facts from the code

- TidalFast requests streams with `playbackmode=STREAM` (`TF/api/tidal/mod.rs:3227-3236`, video `:3260`) and `trackManifests` with `usage=PLAYBACK` (`:3196-3210`). I found no `OFFLINE` or `DOWNLOAD` request in its code. The notes list them as API options, `OFFLINE` "needs offline authorization" (`tidal-api.md:482,567`).
- Protected answers are refused, never decrypted: `drmData` (`TF/api/tidal/manifest.rs:136-137`), `encryptionType != NONE` or `keyId` (`:233-243`), `ContentProtection` (`:327-329`), encrypted HLS (`TF/tidal_engine/hls.rs:3-4`). Policy text: `how-it-connects.md:119-122`.
- So an offline copy is the **unencrypted stream as received**. Nothing is decrypted, and `store.rs` adds no encryption at rest. Obfuscation is limited to hashed names, no extension, no tags, app-private folder; stated intent "Exporting music is not what this is for" (`store.rs:4-10`; UI text `TF/ui/settings.rs:1539`).
- Which sign-in gets clear streams is client dependent: observed `NONE` for device and PKCE-Android clients (`tidal-api.md:542`); `trackManifests` returned Widevine for some client/track combinations and is then skipped (`tidal-api.md:575-577`, `mod.rs:3182-3225`).
- **No entitlement enforcement found**: `offlineGracePeriod` and `authorizedForOffline` appear only in fixtures, docs and a Luna JS stub; no Rust logic reads them. The sidecar has no expiry (`store.rs:42-66`). Local open does not consult the catalog or account (`decode.rs:869-905`). Sign-out removes metadata caches but not the offline folder (`TF/backend.rs:1936-1945`).
- These facts describe TidalFast's behaviour. The code does not show that TIDAL grants third-party clients any offline right.
- Ours already matches the refusal policy (`S/crates/tidal/src/dto/playback.rs:104-125,167-170,220-228`; engine DASH parser; spec anti-goal `:44`). `playbackMode=STREAM` too (`tidal/src/playback.rs:25-29`). Talune reviewed: same refusal, `OLD_AES` removed (`TL/docs/adr/0012-community-playback-drm-policy.md`).
- **Decisions for the author before T5** (not settled by any reference): purge downloads on sign-out or keep per account; whether to require an online check within some period; file permissions (recommend 0700 directory). Suggested default: per-account store, inaccessible when signed out, no export feature.

## 5. Task breakdown (dependency order)

Project rule: never two subagents in the same crate at once (spec orchestration section). Critical path to the exit criterion: **T1 → T5 → T6 → T8 → T9**. T2–T4 can follow T1 in parallel only where crates do not collide (`app` is shared, so serialise app wiring).

### T1. `library` foundation (N2/N3) — `library`, workspace `Cargo.toml`
SQLite per account (`state/library/<hex>.sqlite`), `rusqlite_migration`, DB thread + async handle, typed errors, WAL, busy timeout.
- `migrations_apply_from_empty_and_are_idempotent`
- `a_database_from_a_newer_version_is_refused_untouched`
- `two_accounts_never_see_each_others_rows`
- `calls_never_block_the_caller_thread`

### T2. Listens, history, statistics (N3) — `library`, `app`
`listens` table, JSONL import, sink in the reporter, local + remote merge, stats queries (port `play_stats::report`).
- `a_listen_is_stored_with_track_artists_album_and_account`
- `the_jsonl_log_is_imported_once_and_torn_lines_are_skipped`
- `short_listens_stay_out_of_history_but_count_listening_time`
- `a_play_reported_by_both_sources_within_a_minute_is_one_row`
- `one_source_playing_twice_is_two_rows`
- `report_totals_tops_buckets_hours_and_streaks`

### T3. Favourites (N2 for endpoints, N3 wiring) — `tidal`, `library`, `app`
Write endpoints, cached ids/rows, optimistic hearts, rollback. Decide: parity (revert on failure) or Talune outbox.
- `save_retries_with_the_singular_field_on_400`
- `unsave_treats_404_as_done`
- `a_toggle_shows_at_once_and_a_late_refresh_cannot_undo_it`
- `a_failed_write_restores_the_row`
- `a_partial_or_failed_sync_deletes_nothing`
- `saved_state_is_unknown_before_the_first_sync`

### T4. Save for later and recent searches (N2) — `tidal`, `library`, `app`
- `the_save_later_list_reads_ids_and_the_next_cursor`
- `a_save_later_write_names_the_id_and_json_api_type`
- `writes_for_one_item_go_one_at_a_time_and_the_newest_wish_wins`
- `opening_a_search_result_again_moves_it_to_the_top`
- `only_twelve_recent_searches_are_kept`

### T5. Download store and disk space (N3) — `library`, `desktop-platform`
Tables `downloads` (id, container, codec, quality, size, metadata, loudness if added), `download_contexts`; files `state/offline/<hex>/<sha1>.bin`, `.part` → fsync → rename → insert; reconcile on open; `available()`.
- `an_entry_is_kept_only_when_the_file_matches_its_size`
- `partial_and_orphan_files_are_swept_on_open`
- `a_released_track_stays_while_another_collection_keeps_it`
- `a_lossy_copy_never_satisfies_a_lossless_request`
- `free_space_is_answered_through_the_nearest_existing_folder`

### T6. Single-track downloader (N4) — `tidal`, `engine`
Streaming GET with Range and idle (not total) timeout; resolve BTS/DASH; assemble to a file; cancel with commit lock; refresh expired URLs; typed errors (disk full, unavailable, rate limited, protected). Engine stays unaware of TIDAL and `library` (graph in spec): it writes a file, `app` records it.
- `a_cut_download_resumes_at_the_first_missing_byte`
- `a_server_ignoring_range_restarts_from_zero_without_corruption`
- `dash_segments_concatenate_into_a_file_that_decodes`
- `a_protected_manifest_downloads_nothing`
- `a_cancelled_job_leaves_nothing_on_disk`
- `download_errors_never_show_the_signed_url`

### T7. Queue and kept collections (N3) — `library`, `app`
Persisted queue, concurrency 2 (1..6), pause/resume/retry, cooldown, space check, collection sync every 10 min. Metered gating needs a platform signal: defer or add to `desktop-platform`.
- `the_queue_keeps_to_its_limit_and_moves_on`
- `a_stopped_jobs_late_answer_changes_nothing`
- `the_queue_survives_a_restart`
- `a_full_disk_pauses_every_download`
- `rate_limits_double_the_cooldown_up_to_five_minutes`
- `a_kept_playlist_follows_its_changes`
- `an_empty_answer_does_not_release_a_kept_collection`

### T8. Local playback (N4) — `engine`, `app`
`ManifestSpec::LocalFile`, `LibraryResolver`, metadata from `library`.
- `a_local_flac_and_a_local_dash_file_play_gapless`
- `local_reads_do_not_feed_the_adaptive_meter`
- `a_downloaded_track_resolves_without_any_request`
- `a_missing_local_file_skips_instead_of_holding`
- `local_manifest_debug_hides_the_path`

### T9. Offline mode and offline session (N4) — `tidal`, `app`
Setting, HTTP guard, offline signed-in state, context fallback and "all downloads" context, saved queue restore, offline listens queued for report, reconnect. Manual switch plus detection from `ApiError::Network`; an OS reachability monitor can wait.
- `offline_mode_refuses_every_request_until_turned_off`
- `a_start_without_network_enters_the_offline_session`
- `a_refused_grant_still_signs_out`
- `an_unreachable_context_plays_what_is_downloaded_in_its_order`
- `offline_listens_are_queued_for_the_account`
- `going_offline_keeps_the_queue_session`

### T10. Pages and phase exit (N3) — `app`
Downloads, History, Save for later pages; greyed rows; offline banner; download menu actions; storage usage and remove all; clear history.
- `rows_not_downloaded_are_greyed_offline`
- `removing_all_downloads_empties_the_store_and_the_queue`
- `clearing_history_empties_the_page`
- `offline_plays_downloads_with_no_network` (**exit criterion**: fresh process, fake transport that fails every request, grant in a memory vault, files on disk, fake audio output; assert PCM comes out and the request count is zero)

Plus the usual live check: download, cut the network, restart the app, play.

Optional, outside the exit criterion: LRU audio cache (TidalFast `ContentCache`, deferred from F2) and disk-backed playback buffering to settle the RAM ruling. Either add as T11 or re-defer explicitly in the ledger.

## 6. Not verified

- Nothing was compiled or run; no live TIDAL request was made.
- Whether our sign-in clients receive clear streams for every tier when downloading.
- Whether `openapi` save-for-later accepts our client's token (TidalFast's notes say it did for theirs, `tidal-api.md:362`).
- Symphonia 0.6.1 on a full-length concatenated hi-res download (only the existing code path and fixtures were read).
