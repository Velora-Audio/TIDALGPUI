# F6/T0: pendências da F3.5

Status: DONE_WITH_CONCERNS. Base `a3bfb36`; commit `fb31fba` `fix(app): metadados da fila manual e restauração completa` (on top of the parallel T1 commits). Only `crates/app` was touched; engine unchanged.

## What changed

### Queued track metadata
- `play_context_from`, `play_ids` and `play_station` now go through `Player::adopt_meta`: the new context's metadata replaces the old one, but entries survive for hand-queued tracks, the current track, the queue view's *Playing next* and the History. Everything else is pruned.
- Same bug found on restore: only the bar track got metadata, so restored context and queued tracks never updated the bar. Restore now fills it for queued, History and every context track.

### Restore
- Liked Songs has a real context, `PlayContext::Liked` / `tidal:collection` (already routed by the queue panel). A filtered or sorted view of the likes stays `list:<ids>`.
- Paged contexts are read until they cover the saved order and the bar track, then `Place`; further pages go through `ExtendContext` (`feed_pages`, shared with the live late-pages path). `fetch_all` is gone.
- A failed read shows "Couldn't load the rest of {Liked Songs | this list}". For `list:` sessions, any error other than 404 reports it (404 is a removed track, still quiet).
- A failed page no longer makes the bar track look removed.
- A like added since the save no longer shifts the order: it follows the bar track (Liked only).
- Late answers from a restore are dropped when a newer play or engine took over; "the queue is still loading" also applies during restore.
- Pre-existing, fixed: a session saved without a line (saved while the context was still loading) dropped the bar track and the context on the next restore.

## Red first

| Test | Red |
|---|---|
| `queued_track_metadata_survives_new_context` | metadata of the queued track gone after the page play |
| `restored_liked_songs_context_has_every_page` | restored *Next up* never reached `[2,3,4,5]` (ran against a stub `Liked` variant with the old behaviour) |
| `restore_reports_a_failed_page` | toast never appeared |
| `restore_without_a_saved_line_keeps_the_bar_track` (extra) | timed out: no context after restore |
| `restored_liked_songs_follows_a_new_like` (extra) | written after the code; checked by mutation (follow disabled: fails) |

After the fix, the Liked test first failed on its own request counter (recorded paths carry the query); the test was corrected.

Existing test changed: `restore_fetch_applies_the_content_filter` (new `fetch_context` signature).

## Verification

- `cargo test -p tidalgpui`: 315 passed, 3 ignored. `cargo clippy -p tidalgpui --all-targets -- -D warnings`: clean.
- `scripts/check.sh`: exit 0 (whole workspace).
- `nix build .#default -L`: exit 0.
- Isolated smoke (temporary `HOME` and `XDG_*` including `XDG_RUNTIME_DIR`, D-Bus pointing nowhere, real Wayland socket, `timeout 10`): exit 124, no panic.
- Not checked by eye or against the live TIDAL API.

## Concerns

1. The play report now sends empty `sourceType`/`sourceId` for Liked Songs (before: `TRACK` + first id). TIDAL's expected value is unknown here.
2. A Liked Songs session saved by the old build is still `list:<first page>`: it restores that page only, until Liked Songs is played again.
3. Saving while a restore is still reading (quit, or a second device switch) writes an empty order: the bar track and context now survive, the shuffle order and position in the list do not. Long lists widen the window.
4. Playlists, albums and mixes still restore by saved index, so edits since the save can shift the position (as before). Restored paged contexts now skip unstreamable tracks, as late pages already did.
5. Metadata of hand-queued tracks is kept until Clear queue, even after they leave the queue.
6. `shell::pages::header::tests::sticky_bar_on_radio_page` is flaky: failed 1/30 full runs on `a3bfb36` too.
