# F6 Biblioteca: final review

Range `a3bfb36..HEAD` (HEAD `8182717`). Static reading only; no build or tests were run, so test and `check.sh` results are the task reports' claims.

Note: an earlier report was already at this path (13:46, verdict "pronto para fechar", no IMPORTANT). It is kept at `/tmp/opencode/f6-final-review.prev-1346.md`. This one disagrees on RF1, RF3 and RF5 (I1-I4), and `with_download_fallback` has only test callers.

Coverage: library download store, db, listens, favourites; app downloads, job, offline session, resolver and offline context code, play report, History and most of Downloads; tidal and engine download code. Only skimmed or not read: `grid.rs`, item/track menus, sidebar, Save for Later cards, most test files.

## Verdict per area

| Area | Verdict |
|---|---|
| RF1 accounts never mix | **Fails in two narrow paths** (I2, I4). Per-account DB, folder, queue and the other era guards are sound. |
| RF2 download whole-or-nothing | Holds with normal HTTP behaviour; hardening in M7, M8. |
| RF3 offline really plays | Plays with no requests. Album/playlist order is wrong on a fresh offline start (I1). |
| RF4 honest listens | Dedupe and short-play rules OK. Local plays lose artist/album ids (I3); remote merge not wired (M11). |
| RF5 online unchanged | **Regression** for downloaded tracks (I3); smaller gaps M9, M10. |
| Sync release (6606551, 8a4f0e0) | OK for kept collections: any page error or ceiling releases nothing; raw `scanned` count decides the end; the 20 000 ceiling applies only without a total, so large playlists with one are unaffected. An empty answer over held tracks is ignored. Favourites did not get the same rule (M3). Store order of `tracks_of`: raised here to IMPORTANT (I1). |
| DRM | OK. BTS `encryptionType`/`keyId`/`drmData`, trackManifests `drmData` and MPD `ContentProtection` are refused in `tidal`; the engine parses and refuses again before fetching, also on refresh. Only an empty `.part` exists before the refusal and it is removed. Nothing is decrypted. |
| Quota / deletion | Account switch mid-download, "Remove all", failed or newer migration (nothing opened, nothing deleted) are OK. Edge cases M1, M2, M8. |
| Offline artwork | **Accept with note.** No art cache: offline, covers are blank in Downloads, player bar and now playing (which also shows a load failure, no lyrics/credits). The engine never needs art and the image client is gated, so the exit criterion holds. |
| T8 bonus (lower-quality copy plays offline) | **Accept as intentional.** Online still requires `quality >= wanted`; any-quality copy only on `Network`/`Offline`. See M10 for the label. |
| Auto offline start (no switch) | OK by code: `restore_flow` -> `establish` -> `me()` or token refresh fails `Network` -> `SignedInOffline`, guard on; only the 30 s probe repeats. No loop. See M15. |
| Leftovers / secrets | No signed URLs in logs or Debug seen; `ManifestSpec::LocalFile` redacted; library has no network dependency; no unexplained `allow(dead_code)` seen, but see M14. M6 (path in log). `MIGRATION_COUNT = 7` is manual and pinned by the idempotence test: accept. |
| Exit test | **Accept with notes** (below). |

## Findings

### IMPORTANT

**1. (I1) Kept collections play offline in download-completion order, not collection order.**
`crates/library/src/downloads.rs:569-576` (`ORDER BY rowid`), rows inserted at commit in `record()` (~`:470`); used by `crates/app/src/player.rs:2478` and `fetch_context_offline` (`:3865`).
Why: a new track's context row is inserted when it finishes (2 at once by default; retries go last). The comment saying sync records them in collection order is false for new downloads. A fresh offline launch has no loaded page, so "download an album, cut the network, restart, play" can play out of order; the saved-queue restore reads the same list and applies positional `order` indices to it.
Fix: store a position per `(collection, track)` from the list read in `apply_read` (carried to commit, refreshed on sync) and order by it; test with out-of-order commits.

**2. (I2) The player's local store has no account/era guard.**
`crates/app/src/player.rs:1606-1630` (assignment `:1627`).
Why: `refresh_local_store` spawns `DownloadStore::open` and assigns unconditionally. Sign-out during the open (reconcile stats every file) puts account A's store back after it was cleared; if A's open finishes after B's, B resolves from A's downloads. It is also a second `open` of the same folder, concurrent with `downloads.rs` `load`: the later reconcile can sweep the other's in-flight `.part` or just-renamed `.bin` (narrow window).
Fix: one store owner (player uses the `Downloads` store), or at least assign only if the shared handle is still the same account/era.

**3. (I3) Downloaded tracks lose artist and album ids, also online.**
`crates/app/src/player.rs:3225-3252` (`artist_ids: Vec::new()` `:3232`, `catalog: None` in `meta_of_entry`); the engine blocks by those ids (`crates/engine/src/queue.rs:219`).
Why: resolution is local-first even online, so a blocked artist's downloaded track plays (rule 13), the bar menu loses catalog data, and listens are stored without artist or album ids (`listen_meta`), splitting stats and leaving History rows without links.
Fix: persist artist ids with the download (new migration) and fill `EngineTrack.artist_ids` and `ListenMeta` ids (album id is already stored); test a blocked downloaded track.

**4. (I4) `listens.jsonl` can import one account's plays into another.**
`crates/app/src/listen_library.rs:29`, `crates/library/src/listens.rs:318-335`, `play_report.rs` `on_listen` `None` branch.
Why: while no library is open (open failed: newer schema or corrupt DB; or not open yet) A's listens go to a new `listens.jsonl`. A never re-imports it (marker), but the next account without a marker imports it as its own.
Fix: skip the import when `listens.jsonl.imported` already exists.

### MINOR

5. **M1** `crates/library/src/downloads.rs:325-362`: any `metadata` error (EIO, permissions) counts as missing and deletes row and file; an `offline` folder that is an unmounted mount point loses every row, and the next mounted open sweeps the files as orphans. Fix: drop only on `NotFound`/size mismatch; skip reconcile when rows exist and the folder holds no `.bin`. (A dangling symlink fails safely.)
6. **M2** `crates/app/src/downloads.rs:1391-1403`, `:645`: after "Cancel all", a per-track cancel or a file lost in reconcile, a synced **album** is never re-read and "Download" returns early because it is kept; only Remove then Download repairs it. Playlists/mixes re-queue at next sync (parity). Fix: re-read albums that are short, or let Download re-sync.
7. **M3** `crates/app/src/favorites.rs:499-560`: stops at `offset >= total`; without a total only 100 per type are read and committed as complete, deleting other cached rows and un-hearting them. Also N full pages per login where an ids read was used. Fix: reuse the raw-count end rule.
8. **M4** `crates/app/src/player.rs:2450-2500`: offline play of Liked Songs with no loaded page fails with "Couldn't play", although restore handles Liked from the favourites cache. Fix: share `fetch_context_offline`.
9. **M5** `crates/library/src/db.rs:151`: `state/library` is created with the default umask (0755 on this machine), unlike the 0700 offline folder. Fix: 0700 dir, 0600 files.
10. **M6** `crates/library/src/db.rs:155`: rusqlite appends the full path to `CannotOpen` errors, which reaches `log::warn!` in `shared_library.rs`. Fix: log only the error code.
11. **M7** `crates/engine/src/download.rs:408`: commit never compares written bytes with the announced total (also after 416); a close-delimited or short 206 reply would be kept as whole. Fix: require `written == total` when known.
12. **M8** `crates/library/src/downloads.rs:481`, `crates/app/src/downloads.rs:1269-1273`: on a quality upgrade the rename replaces the old file, then a failed row write removes it, losing both; disk-full there is reported as `Network`. Fix: keep the old file until the row is written; map to `DiskFull`.
13. **M9** `crates/app/src/player.rs:3488`: a row whose file vanished is still preferred online and the track is skipped until the next open. Fix: check existence/size, else resolve online.
14. **M10** `crates/app/src/player.rs:3519-3545`: when the play-time online resolve fails and a lower copy plays (or the adaptive rung selects one), pill and listen can keep the higher quality.
15. **M11** History: nothing feeds `ListenSource::Remote`; the TIDAL recently-played merge of T2 exists only in the library. Fix: wire it or record a deferral.
16. **M12** `crates/app/src/shell/top_bar.rs:360-440`: recents recorded only from the dropdown (not Enter or search-page cards); the in-memory list is not cleared on account change.
17. **M13** `crates/tidal/src/download.rs:61`: turning offline mode on does not cancel running downloads; a BTS stream keeps arriving from TIDAL under a banner saying no requests (DASH fails at the next segment). Fix: halt running jobs when the session goes offline.
18. **M14** Leftovers: `DownloadStore::begin`/`commit`/`PartFile` are used only by tests (including the exit test); `favorites.rs:462` `gather` is dead; `favorites.rs:565` `with_download_fallback` has only test callers and an `allow(dead_code)` naming a Task 10 caller that does not exist.
19. **M15** `crates/app/src/session.rs:946`: with the switch off, a 5xx, 429 or captive-portal HTML at start lands on the login screen, where downloads are unreachable and offline mode cannot be turned on; a black-holed network can hold the splash across several 30 s attempts.

## Exit test (`offline_plays_downloads_with_no_network`)

Good: new entities over a prepared disk, expired grant in a memory vault, real decode into a paced fake output, counters on a dead endpoint (all API bases), the engine fetch and the GPUI image client, Downloads page rendered. A companion test covers the no-switch start and pins that nothing follows the sign-in probe.

Blind spots:
- Fixture insertion order equals the expected order, and it is written with `begin`/`commit` instead of the production `staging`/`adopt`: **fix now** with I1.
- Plays through `play_whole_context`, not a click on a Downloads card or row: accept.
- Asserts frames and the queue only; no advance to the second track, no saved-queue restore: accept.
- No-switch path tested only with a valid grant (expired grant without network is correct by reading): accept.
- Now playing is never opened; its backdrop (`reqwest::get`, outside the counters) and LRCLIB are reached only after a successful `api.track`, so they stay quiet offline: accept.
- The live check in "Saída da F6" (download, cut network, restart, play) is **not done** (T10 report). It remains an open exit item, as do archiving the SDD workspace and review, and the closing decision on the deferred audio cache.

## Parity (roadmap F6 line)

| Item | State | Notes |
|---|---|---|
| `history` | Partial | Page, paging, clear, short plays excluded. No TIDAL merge (M11); recorded at end of play; ids lost for local plays (I3). |
| `liked` | Partial | Per-account cache with names, nothing deleted on a failed sync (but M3). No offline Liked page; offline play only via restore (M4). |
| `save_later` | Done, not verified live | Ids, cursor, add/remove; no videos (F8). |
| `app/save_later` | Done | One write per item, newest wish wins; details only for visible items. |
| `ui/save_later` | Partial | Tabs and states; Videos is F8. Cards not fully reviewed. |
| `recent_searches` | Partial | 12, move to top, clear; fewer entry points (M12). |
| `play_stats` | Queries only | `report` ported, one-time JSONL import (I4); page is F8. |
| `app/downloads` | Mostly done | Queue, 1-6 concurrency, cooldown, disk checks, kept sync. Missing: artist collections, metered network, "Songs not available" memory, byte resume across attempts; order (I1). |
| `ui/downloads` | Mostly done | §35-37: banner/blank, queue, progress, shelves, kept tracks. §21/22 quality and concurrency controls and folder rows are F7. |
| `diskspace` | Done on Unix | Windows returns `None`. |
| `cleanup` | Nothing to port | Only retiring `listens.jsonl`; `.imported` stays after "Clear history". |

F6 precisa de correções: I1 (ordem offline das coleções), I2 (loja local do player sem guarda de conta / abertura dupla), I3 (ids de artista/álbum perdidos nas faixas baixadas), I4 (listens.jsonl pode ir para outra conta); depois, a conferência ao vivo.
