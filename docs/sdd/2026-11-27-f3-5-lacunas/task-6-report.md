# Task 6 report: cabeçalhos de página, filtro, ordem e discos

Status: DONE_WITH_CONCERNS. Commit: `feat(app): cabeçalhos com ações, filtro e ordem` (one commit).

## What was built

- `shell/pages/header.rs` (new, shared by album/playlist/mix/Liked/artist): Play pill (off when the view has no playable track, tooltip "No playable tracks in this view"), Shuffle (sets the player's shuffle mode, then plays the context; tooltip "No playable songs in this view" when off), Share (Copy link + "Link copied" toast), More (Refresh + the account playlist menu from Task 5). `playlist_menu::fill` became `pub(super)`; its old `more_button` was removed (unused).
- `TrackTable` (opt-in via `enable_sorting` / `enable_filter`):
  - Filter field above the table (title, artist, album; case-insensitive).
  - Column header `#`, Title, Artist, Time. Click cycles asc → desc → list order.
  - "Volume N" rows for a complete multi-volume album (numbering restarts per volume).
  - View is pure (`build_items`) and cached in `shown`.
- Playback from a view (queue.md "Views"):
  - Plays the displayed order, omits unavailable/blocked/content-filtered rows, starts at the clicked occurrence.
  - Same page context, only the view's ids.
  - Empty or unplayable view disables Play and Shuffle.
  - The playing marker is by track id, so it survives the filter.
- Artist header: Play, Shuffle, Artist radio, Follow, Share, More. Playlist `…` is now More for every playlist (Refresh for others, plus the playlist menu for own).
- Filter and sort reset when the route changes.

## Tests (all in `shell/pages/header/tests.rs`)

`shuffle_button_plays_context_shuffled`, `filter_matches_title_artist_album`, `sort_by_duration_toggles_direction`, `disc_headings_split_multi_disc`, `refresh_reloads_page_once`, `playing_row_survives_filter` plus `album_page_shows_volume_headings`. The playing test also checks the unavailable-row omission and the clicked-occurrence mapping (Bravo is the 2nd playable, not the 3rd).

**Red first:** NOT done as a red run. The tests were written right after the implementation. Substitute mutation check: with `StartAt::Index(start)` (display row instead of playable position) and `set_shuffle(false)`, `playing_row_survives_filter` and `shuffle_button_plays_context_shuffled` failed. Reverted.

Test-harness note: `shell/tests.rs` got `gated_player` (stream fetch blocks until the test drops the sender). With a fixture fetch the fake output ran the track to the end in milliseconds, so `Playing` was not stable under load.

## Verification

- `cargo test -p tidalgpui`: 249 passed, 3 ignored (stable over repeated runs).
- clippy `-D warnings`: clean. `scripts/check.sh`: 0. `nix build .#default -L`: 0 (new files must be `git add`ed first, nix reads the git tree). Isolated smoke (temporary XDG dirs, own runtime dir, real Wayland/D-Bus addresses): 124.

## Concerns / deviations

1. Filter/sort apply to loaded rows; activating a view requests all windows (TidalFast `LoadMore`), so a 5000-track playlist shows partial results until the windows arrive. While loading, Play from a view plays only what is loaded, and the feed of late windows is off for views.
2. Sizes differ from the inventory: ghost buttons with icon + label side by side, not 160×48 pills or 80×48 captioned buttons; filter is the kit `Input` with a search prefix and clear button, not the 42-high custom field; volume headings are 48 high, not 36/64. The table has no Album column, so Album sort exists in the data but has no header.
3. More has no "item menu" for album, mix or artist (only Refresh); Add/Download/Credits captions were not added. Share has no embed/invite items.
4. Mix has no "no `#` column" rule and Liked has no `Added` column. "Refreshing…" label is not shown while reloading.
5. Concern from Task 3 (virtualized tables with zero height) was not reproduced: `album_table_rows_visible_in_window` passes and my sorted/filtered rows render in the window tests. Not checked in a real session.
6. The playing marker is the audio-lines icon in the number column; in cover layouts (playlist, mix, Liked) only the accent title colour marks it, same as before.
