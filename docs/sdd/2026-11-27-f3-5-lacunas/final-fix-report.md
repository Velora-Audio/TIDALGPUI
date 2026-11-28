# F3.5 final fix round: I1–I3 and M2–M6

Status: DONE_WITH_CONCERNS. Review: `/tmp/opencode/f3-5-final-review.md`. Base `ac1cfb8`.

## Commits

| Commit | Subject |
|---|---|
| `43173cf` | `fix(app): enfileirar contexto inteiro sem teto silencioso` (I1) |
| `6aefe79` | `fix(app): menu de faixa nas linhas da fila` (I2) |
| `f020fbd` | `fix(app): seleção limpa ao sair da conta` (I3) |
| `f0a1d5c` | `fix(app): ajustes da revisão (delete, ordem, artista, barra fixa)` (M2–M6) |

## Verification

- `scripts/check.sh` (fmt, clippy `-D warnings`, `cargo test --workspace`): exit 0.
- `cargo test -p tidalgpui`: 310 passed, 3 ignored, 6 repeated runs green. Engine: 122 passed.
- `nix build .#default -L`: exit 0 (310 passed in the check phase).
- Isolated smoke (temporary `HOME` and `XDG_*` including `XDG_RUNTIME_DIR`, so its own single-instance slot; D-Bus address pointing nowhere; real Wayland socket; `timeout 10`): exit 124, no panic, signed out.
- Nothing was checked by eye or against the live TIDAL API.

## What changed

### I1
- Card, cover, sidebar and `tidal:` link play: starts with the first page that has something playable, then reads the remaining pages and sends them through `ExtendContext`. A failed later page shows "Couldn't load the rest of {name}".
- Page Play and row double click had the same silent cap, which the review did not list: only windows loaded by scrolling reached the queue (200 of 250 in the red test). The player now reads the rest itself, so leaving the page does not cut it. The table's own feed was removed.
- Late-page tracks go to the engine as the catalogue returns them (no `track` + `playbackinfo` request per track).
- Play next / Add to queue of a context (queue.md rule 2): a fully loaded page appends at once; otherwise "Loading {name} to queue…", all pages, then one `QueueMany` command. A failed page adds nothing. Clear queue and sign-out cancel; a second click while pending is ignored.
- Save queue as playlist uses `EngineHandle::full_view()` (no 100-row limit). Saving while the context is still arriving says so.
- "Add to playlist" from an album/playlist/mix menu also stopped at 100: it now reads the whole context, only once the submenu is shown.
- A filtered or sorted view played before all windows arrive says "Only the songs loaded so far are playing".

### I2
Panel rows have `…` and right-click with the shared track menu. `queue_row` is now `QueueRow::{PlayingNext, NextUp}`. The X buttons stay.

### I3
Account change or sign-out clears selection, filter, sort and the open row menu. `Pages` now notifies on that change.

### Minors
- M2: Delete of several rows waits until every window arrived (disabled menu item with tooltip, toast on the key); right-click and Delete start loading the rest. One row goes straight.
- M3: "Sort by recently played" removed from the sidebar playlist menu (there is no custom order yet). The sort button still offers "Recently played".
- M4: artist menu is Bio, Go to artist radio, Block, Credits, Follow, Copy link. Bio opens the artist page with About expanded and scrolled into view.
- M5: Album column and header on every track table except the album page; `#` reverses on the first click, returns on the second or from another sort; Album sort keeps disc/track order inside each album.
- M6: the bar appears when the measured bottom of the actions row leaves the view; added to artist and radio pages with the same builders.

## Red first

| Test | Red |
|---|---|
| `queue_album_adds_all_pages_in_order` | 100 ids, wanted 150 |
| `queue_context_fetch_failure_adds_nothing` | 100 queued, wanted none |
| `queue_fetch_cancelled_by_clear_and_signout` (extra) | `[1, 2]`, wanted none |
| `card_play_feeds_late_pages` | `[502, 503]`, wanted through 505 |
| `page_play_feeds_unscrolled_pages` (extra) | 200, wanted 250 |
| `save_queue_saves_whole_queue` | "101 tracks", wanted 150 |
| `queue_panel_row_menu_removes_from_queue` | no `…` element on the row |
| `signout_clears_selection` | selection survived |
| `multi_delete_waits_for_the_full_playlist` | no disabled menu item |
| `playlist_menu_hides_recently_played_without_custom_order` | item present |
| `artist_menu_block_toggles`, `artist_menu_bio_and_credits_open_the_artist`, `artist_bio_item_shows_about` | Bio/Credits missing |
| `hash_header_first_click_reverses` | order unchanged |
| `playlist_table_has_a_sortable_album_column` | no album cell |
| `sticky_bar_follows_measured_header`, `sticky_bar_on_artist_page`, `sticky_bar_on_radio_page` | bar absent |

- `read_context_takes_every_page_or_nothing` was written after the code and checked by mutation (`[1, 2]` instead of four ids).
- The second half of `multi_delete_waits_for_the_full_playlist` needed test-server changes after the fix (scripted position scan, delayed DELETE reply): the test server cannot answer by page window, so the post-delete reload looped. The red covered the first assertion only.

## Existing tests changed
- Fixtures gained `allowStreaming: true` (queueing keeps only playable songs).
- `context_feeds_late_pages` uses the new `extend_context` signature.
- `remove_from_queue_only_for_manual_rows` became `..._upcoming_rows`.
- `playlist_menu_returns_to_recently_played` was replaced by the M3 test.
- Artist menu labels and the album card toast text updated.

## Concerns
1. `add_tracks` still sends every id in one request. The reference documents no per-request limit (TidalFast sends one request; only reads are capped at 100 and removals at 50), but a large add is not verified live. If TIDAL caps it, the result would be short without a notice.
2. A saved session keeps `list:<ids>` for Liked Songs, with only the first page's ids: after a restart or an audio device change the rest is gone. Fixing it needs a real context uri for Liked Songs. The restore read (`fetch_all`) also stops quietly at a failed page. Neither is fixed here.
3. Found by reading, pre-existing, not fixed: `Place` and `play_station` replace `Player::meta`, dropping manually queued tracks' metadata, so `Event::Started` for them is ignored and the bar would not update. More visible now that whole albums can be queued.
4. Tracks from late pages show the requested quality, not the delivered one (as queued tracks already did).
5. Playlists with videos: multi-delete is enabled once all windows arrive but still scans per distinct track; a window made only of videos would keep it disabled.
6. The queue panel still shows at most 100 Next up rows (display only).
7. Copy for sign-off (with M7). From TidalFast: "Loading {name} to queue…", "{n} tracks from {name} added to queue" (replaces "Added to queue" for contexts). Adapted or new: "{name} has no playable tracks to queue", "Couldn't add {name} to queue", "Couldn't load the rest of {name}", "Only the songs loaded so far are playing", "The queue is still loading: the playlist gets the songs loaded so far", "Still loading the playlist: several songs can be removed once it's all here", "Couldn't load the tracks".
8. M1, M7, M8 and the carry-forwards are untouched.
