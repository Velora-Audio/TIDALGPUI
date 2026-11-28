# Task 5 report: playlists — picker and dialogs

Status: DONE_WITH_CONCERNS. Two commits on main:

- `e323067 feat(app): adicionar a playlist`
- `67c9e35 feat(app): diálogos de playlist`

## What was built

- `crates/app/src/playlists.rs` (new): one shared store for the account's playlists and folders. It took over the list the sidebar used to own (cache-first load, retry). The sidebar, menus, dialogs, playlist page and the Collection grid read from it. **Task 6/7 should write through it.**
  - Optimistic writes with rollback and toast; a refusal never reverts a field a newer request touched.
  - Writes to one playlist go out in order. The open page is re-read only when that queue is empty.
  - A playlist list read before a write is discarded and fetched again.
  - Create is the exception to optimism: with no id there is nothing to show, so the dialog waits with a spinner.
- `pages/store.rs`: `refresh`, `forget` and playlist page editing (header, append, remove, insert).
- `shell/playlist_picker.rs`: "Add to playlist" submenu (`Create new playlist`, `Show all playlists`, `Recent` + 4) and the filtered picker (focus on the filter, Up/Down, Enter).
- `shell/dialogs.rs`: Create, Edit, Delete, Duplicates (1/2/N copy), New/Rename folder, picker. Enter submits, Esc and outside click close; shell text shortcuts are off while a dialog is open (`Shell && !Input && !Dialog`).
- `shell/playlist_menu.rs` (new): Move to folder, Edit playlist, Make private/public, Delete playlist. Used by the sidebar right-click and a new `…` on the playlist page. **Tasks 6/7 can reuse it.**
- Track menu: `Add to playlist` and `Remove from playlist` (own playlist page rows only; removes the clicked occurrence).
- `Save as a playlist` in the queue panel header; `Save as playlist` on the radio page. Both keep the order.

### `crates/tidal` change

One call was missing: `TidalApi::playlist_visibility` (reads `publicPlaylist` from `v1/playlists/{uuid}`), needed for Make private/public and for the edit switch. Test `playlist_visibility_reads_public_flag`. Nothing in `crates/engine` or `crates/model` was touched.

## Tests

- The seven binding tests are in `crates/app/src/shell/dialogs/tests.rs`, run in a real shell window against the local test server.
- **Red first:** those seven plus five more UI tests (`show_all_playlists_filters_and_adds_with_enter`, `refused_delete_restores_the_playlist`, `refused_add_rolls_back_and_toasts`, `remove_from_playlist_removes_the_clicked_row`, `save_radio_as_playlist_keeps_order`) were run before the implementation: 12/12 failed on missing menu items, buttons and elements.
- Written after the implementation (never seen red): `make_public_is_optimistic_and_rolls_back`, `new_folder_receives_the_playlist`, `signing_out_closes_the_dialog`, the description-limit and shortcut assertions added to two binding tests, the unit tests (duplicate copy, cover file check, filter, queue order and name, `remove_from_playlist_only_when_editable`) and the `tidal` one.

## Verification

- `nix develop -c scripts/check.sh`: exit 0 on each of the two commits' trees (app: 230 then 242 passed, 3 ignored; tidal 203; engine 122). The engine flake did not show up.
- `scripts/check.sh` outside `nix develop` fails at link time (missing `-lxcb`); that is the environment, not the code.
- `nix build .#default -L`: exit 0.
- Isolated smoke: temporary HOME and XDG config/data/cache/state/runtime dirs (own single-instance slot), real Wayland socket, private D-Bus (`dbus-run-session`), so no keyring or MPRIS of the author. Signed out. Exit 124.

## Concerns / deviations

1. **Not exercised against real TIDAL, and not checked visually.** Create, edit, delete, folders and cover upload only ran against the test server; no screenshot of the dialogs.
2. **Cover upload has no end-to-end app test** (the test platform has no file picker). Only the file check is tested here, plus the existing `tidal` tests.
3. **Folders have no display yet.** New folder is reachable only through Move to folder → Create folder. The Rename folder dialog exists with no entry point until Task 7. Move gives only a toast.
4. **Save queue** saves the playing track, Playing next and up to 100 Next up (engine view limit), without repeats. The default name is `Queue YYYY-MM-DD` in UTC, also for radio queues (the player keeps no station name).
5. **UI deviations:** `Show all playlists` opens a modal picker (the kit's menu cannot host a text field); `Show all folders` is a nested submenu; dialogs fade without the .95 scale.
6. **Not done:** the "Remove from My Collection" delete variant (the menu is only offered on own playlists); `Remove from playlist` in the player bar and now playing menus; persisting `Recent` across restarts.
7. **Own = editable.** Collaborative playlists owned by others are not in `users/{id}/playlists`, so they get no Add/Remove.
8. **Copy not in the inventory** (please confirm): "Added to {name}", "Removed from playlist", "Playlist created/updated/deleted", "Playlist is now public/private", "Folder created/renamed", "Playlist moved", "Couldn't …" errors, "Choose a JPEG or PNG up to 20 MB", and the picker heading "Add to playlist".
