# Task 7 report: sidebar and Collection

Status: DONE_WITH_CONCERNS. Three commits on main:

- `16f3023 feat(tidal): lê os mixes favoritos e as playlists de cada pasta`
- `8fe9fbb feat(tidal): lê a data da última mudança das playlists`
- `5eecd7b feat(app): sidebar e coleção com ordem e pastas`

## `crates/tidal` / `crates/model` changes

The crate had no read of favourite mixes, folders came without their contents, and playlists had no update date.

- `TidalApi::favorite_mixes` (`v2/favorites/mixes`, limit ≤ 50), test `favorite_mixes_page` with the fixture `favorites_mixes.json`.
- `model::Mix::mix_type`, `model::PlaylistFolder::playlists` (filled by `playlist_folders`), `model::Playlist::last_updated`.

## What was built (`crates/app`)

- `library.rs` (new): per-account prefs and the pure sort/group functions. `Settings.library` (`#[serde(default)]`, keyed by user id) holds sidebar sort, pins, collapsed folders, recently played and per-page sort. `Debug` shows only the account count.
- Sidebar (§10–§12): "All playlists" header with create (Playlist/Folder) and sort (Recently played, Name, TIDAL order); 52px rows with 36px cover, play on hover and double-click; folders (collapse, Rename, Delete folder); pins; Liked Songs menu (Play now, Pin/Unpin); playlist covers on the rail; Collection flyout; 58px head, 40px nav rows with 18px icons.
- Recently played = plays made in this app, then TIDAL's history (taken from the read Home already makes; no extra request).
- `playlists.rs`: folder create/rename/move/delete are optimistic. What is shown is the confirmed state plus the pending writes, so a refusal drops only its own write. Folders are now read at sign-in. Rename folder has its entry point.
- Collection (§20–§21): pills Mixes & Radio, Playlists, Albums, Tracks, Profiles; 27pt title with "…" sort menu (Playlists also Create playlist / Create folder / Sorting); filters; the four empty states, "No matching playlists", offline, error with retry; 232px cards with the 40px play button.
- `Player::play_first_page`; `play_page_context` now drops a late answer if something newer was played.

## TDD

- Red first, app: 20 UI tests (the six binding ones among them) run before any app code: `0 passed; 20 failed`, on missing elements (`sidebar-sort`, `…-play`), missing menu items ("Pin to top"), missing rows (`folder-row-f-1`, `collection-section-mixes`) and old sizes (`(207, 32)` vs `(219, 52)`).
- Red first, `tidal`: `favorite_mixes_page` / `playlist_folders_map` (no method `favorite_mixes`, no fields `mix_type`, `playlists`); `user_playlists_page` (no field `last_updated`).
- Red first, found during the work: `collection_card_play_button_plays_without_opening` (`232×232` vs `40×40`; the binding mixes test had already caught that clicking the cover played instead of opening) and `collection_flyout_follows_the_rail` (4px gap on the rail).
- Written after the implementation, never seen red: the three unit tests in `library/tests.rs`.
- Not tested: double-click to play, offline states in the new grids, a refused folder create.

## Verification

- `nix develop -c cargo test -p tidalgpui`: 274 passed, 3 ignored (5 runs in a row, no flake).
- `nix develop -c scripts/check.sh` (fmt, clippy `-D warnings`, workspace tests): exit 0.
- `nix build .#default -L`: exit 0.
- Isolated smoke (temporary HOME and XDG dirs, own instance slot, private D-Bus, real Wayland socket, signed out): exit 124, no panic.

## Concerns / deviations

1. **Not exercised against real TIDAL and not checked visually.** `v2/favorites/mixes`, folder contents and the v1 playlist items of `recently-played` only ran against the test server.
2. **Out of this task (not in the brief's list):** drag-and-drop of §10 (reorder, drop songs, drop into folder) — so there is no "Local custom order"; expanded art; "Collection in sidebar" mode; Feed/Explore/Upload rows; Videos, Purchases, Save for Later and Downloaded in the flyout.
3. **"Sort by recently played"** in the playlist menu shows whenever another sort is active; the inventory ties it to the custom order, which does not exist here.
4. **Play from a cover plays the first 100 tracks** (the player resolves every id it gets, one by one). Same reach as the page's Play before scrolling.
5. **Delete folder asks no confirmation** (as in TidalFast); playlists move to the root. A folder with subfolders is refused by TIDAL: the playlists stay at the root, the folder comes back, with a toast.
6. **Collection grids** read every page (cap 1000 per kind) because sort and filter need the whole list, and are **not virtualised**. They are still read once per account: new likes show only after a reload.
7. **Layout deviations:** the section pills sit above the title (the inventory has no pills); cards are fixed at 232 (TidalFast flexes from 212); the sidebar keeps the "TIDAL" wordmark and the Search / Liked Songs rows.
8. **Cards:** the old "…" → Go to popover is gone from the Collection grids (click opens); right-click only on playlist cards — albums, artists and mixes have no item menu yet.
9. Albums and artists filtered to nothing show an empty grid (the inventory gives a message only for playlists).
10. New copy not in the inventory: "Folder deleted", "Couldn't delete the folder", "Couldn't play {name}".
