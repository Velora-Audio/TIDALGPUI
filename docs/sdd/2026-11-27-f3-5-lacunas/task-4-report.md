# Task 4 report: menu de contexto da faixa

Status: DONE (with the concerns below). Two commits on main:

- `1bbdc5e feat(engine): Play next insere na cabeça da fila manual`
- `167e558 feat(app): menu de contexto da faixa`

Two commits because "Play next" needed a new engine command (`Command::InsertNext`, `Queue::insert_next`). The engine had only `AddToQueue` (append). Splitting follows the atomic-commit rule: one logical change per commit.

## What was built

- `crates/app/src/shell/track_menu.rs`: ONE builder.
  - `entries(track, queue_row, &Facts) -> Vec<Entry>` is pure and decides the list.
  - `TrackMenu::fill` turns it into a gpui-kit `PopupMenu`.
  - `on_right_click` uses gpui-kit `ContextMenuExt`, so the menu opens at the pointer.
  - `more_button` uses gpui-kit `DropdownMenu`, so the menu is anchored to the `…` button (tooltip "More").
- Order follows `menus.rs:1084-1136`, with separators between groups:
  - Play next, Add to queue, Remove from queue
  - Add to / Remove from My Collection
  - Go to track radio, Go to album, Credits, Go to artist
  - Copy link
- Conditions:
  - No Play next on the playing track.
  - Blocked or content-filtered tracks have no Play next and no Add to queue.
  - Remove from queue only when `queue_row` is `Some`.
  - Go to album is hidden when the open route is that album.
  - Credits only on the playing track (inventory: "if now-playing uri").
  - Go to artist is a submenu when there are several artists.
- Track table: the `…` is now the shared menu and right-click on the row opens the same one.
  - The `…` appears on hover, menu-open or focus.
  - The `album_links` config field was removed, since the route check replaces it.
- Player bar: `…` uses the shared menu plus "Don't play this" / "Allow this track" (`TrackMenu::offer_block`).
  - `PlayerBar::new` now takes the router.
  - `Player::current_catalog_track` was added, and `TrackMeta` now keeps the catalog track.
- Now playing: suggested-track rows got the shared `…` and right-click. The existing `+` quick add is kept.
- Toast: `toast::install` / `toast::info` publish the toast stack as a global, the same pattern as `favorites::shared`.
- Now playing: `now_playing::install` / `show_credits` do the same for the Credits item, which opens the Credits tab.
- Icons added: `mic.svg`, `list-x.svg` (lucide-style, same format as the existing ones).
- `Player::play_next` and `Player::queue_track` share one gate (`enqueue_track`). `is_blocked` lost its `allow(dead_code)`.

## Tests

- The six binding tests are in `crates/app/src/shell/track_menu/tests.rs`: `row_menu_lists_play_next_and_add_to_queue`, `right_click_opens_menu`, `add_to_queue_blocked_track_hidden`, `go_to_album_hidden_on_own_album`, `playing_menu_has_no_play_next`, `remove_from_queue_only_for_manual_rows`.
- One extra test: `menu_orders_queue_actions_first`.
- The UI tests run in a real shell window on the artist page, against the local test server.
  - `row_menu_lists_play_next_and_add_to_queue` also clicks "Add to queue", checks that the track shows up in `queue_view().queued`, and checks the "Added to queue" toast.
- Engine: `insert_next_goes_to_the_head_of_the_manual_queue`.
  - This one was red first (`no method named insert_next`).
- Honesty note on red-first for the app tests: I wrote them after the implementation, so there was no red run. As a substitute I did a mutation check. With the `queueable` gate forced to `true` and the right-click attach removed, `add_to_queue_blocked_track_hidden` and `right_click_opens_menu` FAILED. I reverted the mutation.

## Verification

- `cargo test -p tidalgpui`: 221 passed, 3 ignored.
- `scripts/check.sh`: exit 0 (fmt, clippy `-D warnings`, full workspace tests).
- `nix build .#default -L`: exit 0.
- Isolated smoke: temporary XDG config/data/cache/state/runtime dirs, so a separate single-instance slot. The Wayland socket and the D-Bus address were pointed explicitly at the real ones. No instance was running. Exit 124.

## Concerns / deviations

1. **Add to playlist / Remove from playlist**: left out. Task 5 builds the submenu; `Entry` and `group_of` have an obvious place for it, between the queue group and the collection group.
2. **Toast copy**: the inventory has no strings for these, so I used "Added to queue" (for both Play next and Add to queue) and "Link copied". Please confirm or change them.
3. **Now playing page**: it has no `…` on the big current-track header, only on the suggested rows. The player bar `…` already covers the playing track, with Credits. Add a header `…` if wanted; it is one `more_button` call.
4. **Queue panel rows**: they were not touched. `Remove from queue` is supported by the builder through `queue_row`, but no caller passes `Some` yet. Wiring it into the panel rows (Task 10's rows) needs the occurrence index that the panel already uses for the X button.
5. **Engine flake**: `adaptive_engine_up_after_two_fast_tracks` failed once in one full engine run. It passed 3 times alone and in two other full runs, including one with my changes stashed. It looks like the known adaptive flake, not this change.
6. **"Go to album" visibility** is by the router's current route. A table inside a Home or Collection page shows it. The album page and the album's own tracks elsewhere do not.
