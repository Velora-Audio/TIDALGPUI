# Task 8 report: seleção múltipla, barra fixa e tela cheia

Status: DONE_WITH_CONCERNS. Four commits on main (atomic, one logical change each):

- `c57aa17 feat(app): seleção múltipla nas tabelas de faixas`
- `cc4dff8 feat(app): barra fixa nas páginas de coleção`
- `21a06f0 feat(app): now playing e letras em tela cheia`
- `91b8a35 fix(app): a seleção some ao trocar de lista`

The brief asked for one commit titled "seleção múltipla, barra fixa e tela cheia". I split it into three feature commits plus a fix, following the atomic-commit rule.

## What was built

### Selection (`pages/selection.rs`, `pages/track_table.rs`, `track_menu.rs`, `playlists.rs`)

- `Selection` is pure and keyed by the row's **position in the source list**, not by the displayed row.
  - Sorting and filtering therefore never move a pick onto another track.
  - Shift range, Ctrl+A and the arrows walk the **displayed order**: the table hands in `order`, the source positions of the displayed rows, without volume headings.
  - Picks hidden by a filter stay picked but inert: Delete and the menu only act on picked rows that are visible.
- Mouse:
  - A click picks one row.
  - Shift extends from the anchor.
  - Ctrl (Cmd on macOS) toggles.
  - Right-click on an unpicked row picks only that row.
  - A double click still plays.
  - The row fill uses `fill_30`, the same as hover.
- Keys: context `TrackList` on a wrapper around the rows only, so the filter field is outside it. Bindings:
  - ↑/↓ move the pick.
  - Shift+↑/↓ extend or shrink it.
  - Ctrl+A picks all.
  - Delete and Esc use context `TrackList && Picked`. With nothing picked, Esc falls through to the shell's `Dismiss`.
- Delete:
  - Works only on a playlist from the account, i.e. an editable one (`playlists.owns`). Elsewhere it does nothing and the selection stays.
  - `Playlists::remove_many` makes the page change at once.
  - It sends one `remove_tracks` call through the ETag flow.
  - A refusal puts the rows back and shows a toast. The toast reads "Removed N tracks from playlist" (a single row keeps the old path and its toast).
  - To match each picked row to a server position it does one `positions_of` scan and pairs positions by occurrence (`pair_positions`). If the page is not fully loaded or the counts differ, it falls back to one scan per distinct track.
- Multi-select menu: `PickedMenu`, header `{n} track(s)` (element `picked-menu-head`, which is not clickable).
  - Items: Play next, Add to playlist (the same picker), Remove from playlist (editable pages only), and Add/Remove from My Collection for all picked tracks.
  - Download (F6) and plugins are left out.
- Shortcuts card: new rows for Shift+↑/↓, Delete, Ctrl+A and Esc (Lyrics: leave full screen).

### Sticky bar (`pages/header.rs`, album, playlist, mix, collection (Liked Songs), `shell/mod.rs`)

- `Shell::content_area` overlays `header::sticky_bar` once the scroll offset passes `STICKY_AFTER` (416 px).
  - It sits in the area that scrolls, so the shell redraws on every scroll event.
- Each page builds its actions row in a single `actions(ids, ..)` function. The header and the bar both call it, with different ids (`album-play` and `album-sticky-play`), so no logic is duplicated.
- The bar holds the title, Play, Shuffle, the heart (not on own playlists), Share and More.
  - Liked Songs has only Play and Shuffle, like its header.

### Full screen (`now_playing.rs`, `keys.rs`)

- New `np-fullscreen` button in the now-playing header calls GPUI `window.toggle_fullscreen()`, the real window fullscreen.
- New `np-lyrics-fullscreen` button on the Lyrics tab.
  - The lyrics fill the window, with no cover, tabs or background toggle.
  - `NowPlaying.lyrics_fullscreen` is reset if the tab disappears, and on any close.
- Esc order in `Shell::dismiss`: the shortcuts card; the dialog, which keeps its own Esc and is excluded from this context; the lyrics in full screen; the window full screen; the now playing.
  - `NowPlaying::close(window, ..)` also leaves both full screens.
  - The X button, `go_to` and the search shortcut use it too.

## Tests

All seven binding tests exist and pass. Extras: `picked_menu_hides_remove_on_foreign_playlist`, `keyboard_selects_all_and_extends`, `selection_clears_when_route_changes`, `selection_rules_are_pure`, `pair_positions_maps_each_occurrence`.

Binding tests by file:

- `pages/selection/tests.rs`: `shift_click_selects_range`, `ctrl_click_toggles_row`, `delete_removes_picked_from_editable_playlist_only`, `picked_menu_shows_count`, `selection_follows_displayed_order_under_filter`.
- `pages/header/tests.rs`: `sticky_bar_appears_after_header_scrolls`.
- `keys/tests.rs`: `escape_leaves_fullscreen`.

**Red first, all binding tests:**

- **Selection.**
  - With a stub `picked_rows` returning empty, 7 of 8 failed for the right reasons. The pure test passed.
  - Output: `left: [] right: [1]`, `left: [] right: [0, 2]`, `left: [] right: [0, 1, 2]`, `não aconteceu: o DELETE`, `não aconteceu: o menu da seleção`.
- **Sticky bar.**
  - Red: `assertion failed: visible(cx, app.window, "sticky-bar")` after the scroll.
  - While writing it I learned that GPUI clamps the offset to what the page overflows (the 4-row album had max 152 px). The test now shrinks the window with `simulate_window_resize`.
- **Full screen.**
  - Red: `missing ElementId Name("np-lyrics-fullscreen")` (the accessor was a stub returning false).
  - A second red after the first implementation was my own test error: it clicked `np-fullscreen` after the lyrics went full screen, which hides that button. I reordered the steps.
- **Route-change bug.** `selection_clears_when_route_changes` was red (`a seleção ficou da outra lista`) before the fix. I found it by reviewing: `TrackTable` is the same entity across playlists.
- Two things I fixed after a first run: the keyboard test expected ↓ to land on `[2]` when the pick moves to `[3]`, and the delete test needed a scripted re-read of the page, because the reread after DELETE brought the rows back.

**Gate:**

- `cargo test -p tidalgpui`: 293 passed, 3 ignored.
- Clippy `-D warnings`: clean.
- `scripts/check.sh`: exit 0, after the last commit.
- `nix build .#default -L`: exit 0.
- Isolated smoke: temporary HOME and XDG config/data/cache/state/runtime dirs (own single-instance slot), real Wayland socket by absolute path, private D-Bus via `dbus-run-session`, signed out. Exit 124, no panic.

## Concerns / deviations

1. **Not checked visually or on a real compositor.**
   - Window fullscreen goes through GPUI `toggle_fullscreen`, which the test platform fakes.
   - The inventory's "emulated fullscreen" (the view filling the window) is not implemented separately. A platform without real fullscreen would see no effect.
2. **Lyrics in full screen** only give the same text more room.
   - The inventory wants font `width*5.4%`, clamped 28–42.
   - The follower measures rows at fixed height (`LYRIC_ROW_HEIGHT`), so the text size was left alone.
3. **Sticky bar.**
   - The 416 px trigger is a constant, not the measured bottom of the actions row.
   - There is no cover, byline, blurred wash or fade, and it is 64 high, not 88.
   - Radio has no bar: its actions use `cx.listener`, not an `&App` builder.
   - The Artist page has no bar either (§13, trigger 440). Only album, playlist, mix and Liked Songs have one.
   - Only the album page has a test. Playlist, mix and Liked use the same code path.
4. **Not done (inventory §14/§22):** Ctrl+C/X/V on the list, drag of picked rows, a Shift+click of Ctrl+Shift union (Shift always replaces the range), "Remove from My Collection" for a playlist the account follows.
5. **Collection toggle on a mixed selection** adds the missing ones; only when all are already saved does it say Remove.
6. **Toast copy not in the inventory:** "Removed N tracks from playlist". "Added to queue" is reused for the multi Play next.
7. **Click on the row's inner buttons** (artist link, the `…`) also picks the row; the heart stops propagation.
8. **Selection survives page edits** other than a route change (e.g. a single "Remove from playlist" through the menu leaves picks at the old positions). The Delete path clears it itself.
9. **`remove_many` on a partly loaded playlist** may do one scan per distinct track (fallback). A big selection on a 5000-track list could be many requests.
10. **Keys need focus on the table.** A first click on a row gives it focus; opening a page does not.
11. **One bug found while testing:** my first `keys.rs` edit script truncated the file. I restored it with `git checkout` (no other changes were lost) and redid the edit.
