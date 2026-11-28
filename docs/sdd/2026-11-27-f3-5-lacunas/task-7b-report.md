# Task 7b report: item menus (album, artist, playlist, mix)

Status: DONE_WITH_CONCERNS. One commit on main: `feat(app): menus de álbum, artista, playlist e mix`.

## What was built

- `shell/item_menu.rs` (new), sibling of `track_menu`: `Subject` (album / playlist / artist / mix), `Entry`, pure `entries(subject, facts)`, `ItemMenu::fill`, `on_right_click`, `more_button`. Head = icon (round `Mic` for artists) + title + second line (artists / `{n} Item(s) ({duration})` / `Artist` / mix subtitle), not clickable.
  - Album: Play now, Play next, Add to queue, Add to playlist, Add to/Remove from My Collection, Go to artist (submenu with several), Copy link, Credits.
  - Playlist: Play now, Shuffle, Play next, Add to playlist; owned → the `playlist_menu` block (Move to folder, Edit playlist, Make private/public, Delete playlist); not owned → Follow/Unfollow; Copy link.
  - Artist: Go to artist radio, Block/Unblock, Follow/Unfollow, Copy link.
  - Mix: Play next, Add to playlist, My Collection, Copy link.
- Cards: `CardView` and `CollectionCard` carry `subject`. Shelf/search/discography cards (`card_element`) get right-click and the `…` (anchored) in the title row; Collection cards get right-click and a hover `…` at the cover's bottom-right (under the play on round artist covers). Cards without a subject (tracks, shortcuts, promos) keep the old Play / Go to popover.
- Page headers: `header::more_button` now takes an `ItemMenu` and opens **Refresh, separator, the item menu** (album, artist, mix, playlist). Own playlists no longer lose Refresh when the menu rebuilds after visibility or folders arrive (it was dropped by the old `playlist_menu::fill` rebuild): `playlist_menu::fill_around` takes a `lead` that is re-applied on rebuild. Unused `playlist_menu::fill` / `on_right_click` removed.
- `Player`: `queue_context(context, front)`, `read_context(context)`, `artist_blocked(id)`; `first_page` shared with `play_first_page`; `block_artist` / `unblock_artist` lost their `allow(dead_code)`.
- `TrackTable::player()` accessor (the pages build the menu from it).

## TDD

Red first (7 of 7 failing before any production code, compiled, right reasons):

- `card_right_click_opens_item_menu`: `não aconteceu: o menu do álbum` (no menu on album cards).
- `album_card_menu_plays_next_and_queues`: `o item Add to queue` never appeared.
- `artist_menu_block_toggles`: `o menu do artista` never appeared.
- `mix_menu_adds_to_collection`: `o menu do mix` never appeared.
- `playlist_menu_foreign_has_follow`: `o menu da playlist` (More had only Refresh).
- `playlist_menu_owned_has_edit_and_delete`: `Play now: ["Move to folder", "Edit playlist", "Delete playlist"]`.
- `header_more_shows_item_menu`: `left: ["Refresh"]` vs the nine labels.

Green: the 7 pass. `nix develop -c cargo test -p tidalgpui`: 281 passed, 3 ignored.

## Verification

- `scripts/check.sh` (fmt, clippy `-D warnings`, workspace tests): 0 (after fixing two clippy findings, `type_complexity` and `let_unit_value`).
- `nix build .#default -L`: 0 (new file `git add`ed first).
- Isolated smoke (temporary HOME and XDG dirs, own instance slot, private D-Bus, real Wayland socket, signed out): 124, no panic.

## Concerns / deviations

1. **Not checked visually or against real TIDAL.** The head's look (54px, 38px icon) and the `…` position on Collection cards are mine, from the inventory text.
2. **Context queueing reads only the first page (100 tracks)** and inserts one track at a time (`InsertNext` reversed for Play next, so order is kept); no engine command added. Blocked tracks are skipped. A long playlist gets only its first 100.
3. **Add to playlist for a whole album/playlist/mix** reads the first 100 tracks when the menu opens; until it arrives the submenu shows a disabled "Loading…" (and "Nothing to add" if the read fails). The "Add to playlist" submenu itself is not covered by a test.
4. **Credits (album)** opens the album page (which already lists the credits); there is no credits dialog. On the album's own page it does nothing visible.
5. **Go to artist radio** is always shown (no `station_uri` in the model).
6. **Move to folder** only for own playlists. A followed playlist in the library has no folder entry (the inventory says "library playlists").
7. **Make private/public** still appears only once the visibility is known (existing behaviour); not covered here.
8. **Untested paths:** the `…` buttons (anchored open) and the shelf/search/discography `card_element` right-click have no UI test (there is no Home/shelf fixture in the harness); they share the same `ItemMenu` code as the tested Collection cards and header. Play now / Shuffle / Copy link / Follow on a playlist and Credits / Go to artist clicks are not exercised either (Follow was, via PUT on the foreign playlist).
9. The card-level "Block" has no UI feedback beyond the label flip (no toast), as the player-bar one.
