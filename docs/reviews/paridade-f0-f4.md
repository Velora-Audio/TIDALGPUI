# Parity audit F0–F4: TidalGPUI vs TidalFast (read-only)

Sources: roadmap "Lista de paridade" (`docs/superpowers/plans/2026-11-26-roadmap.md:33-37`), `docs/superpowers/ledger.md`, the phase plans' "Rulings" sections, TidalFast `labs/TidalFast/src`, TidalGPUI `source/crates`.
Out of scope (roadmap:28-31): luna, plugins, ui/plugin_*, ui/luna_*, ui/theme_*, etc.
Paths below are relative to `source/crates/app/src` (GPUI) and `labs/TidalFast/src` (TF) unless noted.

**Method and limits.** I read the TF menu, dialog, key, sidebar, topbar, collection, artist, queue, now-playing and player-bar code and compared it with the GPUI code by grep and reading. I did NOT run the app or the tests. Where I only grepped, the status says "not verified" or names the grep. I did not open every TF file line by line: `app.rs` (29k lines), `backend.rs`, `images.rs` and `bidi.rs` were sampled only. Statuses for those are marked accordingly.

Legend: **done** / **partial** / **missing** / **deferred** (ruling cited) / **n/a** (egui-only).

Headline: the *engine and data layer* are at parity (F1/F2/F4 core). The *interaction layer* of F3 is far thinner than TidalFast. A user can browse and play, but cannot like, add to a playlist, queue from a row, create or edit a playlist, shuffle from a page, follow an artist, multi-select, or use a right-click. The `tidal` crate has playlist-edit calls (`crates/tidal/src/playlist_edit.rs:124,163,243,301`) that the app never calls (grep of `crates/app/src` finds no caller). It has no favourites mutation, create/rename/delete playlist, folder, or follow calls (pub fn list of `crates/tidal/src`).

---

## F0 Foundation

| Module | Status | Missing | TF | GPUI |
|---|---|---|---|---|
| tidalfast.rs, entrypoint | done | n/a (CLI flags/bench excluded). `--play` exists (ledger F2). | entrypoint.rs | main.rs |
| window, ui/titlebar | **partial** | Dynamic window title. TF shows "Artist - Title" while playing, "Tidalfast" otherwise (`app.rs:13310-13317`, issue #94). GPUI is fixed "TidalGPUI" (`shell/window.rs:50`); grep for set_window_title finds nothing. | app.rs:13310 | shell/window.rs |
| theme (core palette/tokens) | done (dark). Light theme → F7 (roadmap:40). | | theme.rs | theme/ |
| fonts | done (Hanken). Fallback fonts for CJK/Arabic: not verified. | | fonts.rs | assets/fonts |
| emoji | **missing / not verified** | Colour emoji (`emoji.rs`) is an egui plugin. No equivalent found in GPUI code. Whether GPUI renders system colour emoji is not verified. | emoji.rs:15 | – |
| paths, logfile, file_writer | done (desktop-platform paths/fs, ledger F1/T1) | | | desktop-platform |
| settings (core) | done. UI → F7. | | | settings.rs |
| ui/widgets | partial by design: Popover/Button come from gpui-kit. Missing widgets: styled menu item with icon, toast, modal dialog, text field with outline. | | widgets.rs | – |
| ui/cursor | done (28 `cursor_pointer` uses). Not verified beyond that. | | cursor.rs | – |
| motion | partial: only `reduced_motion` in `shell/now_playing.rs`. Page and hover transitions: not verified. | | motion.rs | – |
| ui/skeleton | done (skeletons in sidebar, home, album, playlist, artist, mix, search, collection) | | skeleton.rs | pages/* |

## F1 Account and catalogue

| Module | Status | Missing | TF | GPUI |
|---|---|---|---|---|
| auth/, credentials, install_id | done (PKCE, device, refresh, vault) | | auth/tidal.rs | crates/tidal/src/auth |
| account_cache | done | | | account_cache.rs |
| http, backend, runtime_gate | done (429/401 handling pinned in tests, ledger F1/T6) | | | tidal/http.rs |
| api/ read side | **partial** | Playlist and favourites **writes** are absent. Missing `create_playlist`, `rename/edit`, `delete`, folder create/rename/delete/move, add/remove favourite (track/album/artist/playlist/mix), follow/unfollow artist, save-for-later (F6). Present: edit tracks, reorder, cover. | api/tidal/mod.rs, playlist_v2.rs, save_later.rs | crates/tidal/src |
| api/ catalogue reads | done (album/artist/playlist/mix/search v2/pages/credits/bio/followers/lyrics) | | | tidal/catalog.rs |
| model | done | | | crates/model |
| ui/login | done (PKCE, device, paste redirect). Error state for a failed login: not verified. | | login.rs | shell/login.rs |
| ui/profile | **missing** | Profile page: followers/following counts, public playlists, "My Activity" link. No `Route::Profile` (router.rs:45-63 lists the routes). | profile.rs:20-135 | – |
| user_names | **missing** | Resolving creator ids to names for byline/profile. Playlist byline uses `creator_name` from the DTO only (pages/playlist.rs:193). | user_names.rs | – |

## F2 Playback

| Module | Status | Missing | TF | GPUI |
|---|---|---|---|---|
| player, tidal_engine/mod, queue, workers, types, catalog, dedupe, recent | done (14 rules pinned, ledger map) | | tidal_engine/* | crates/engine |
| buffer/store (disk cache) | **deferred** to F6: "store/cache de disco adiado para a F6" (f2-tocar.md:23). Whole-track RAM accepted (ledger F2 review). | | store.rs | – |
| sink, resample | **deferred**: "sem resampler no F2" (f2-tocar.md:23). Exclusive ALSA is in F5. | | sink.rs, resample.rs | audio-out |
| dash, decode | done (DRM refused by ruling) | | | engine/dash.rs |
| ui/player_bar | **partial** | (1) Heart is a dead icon: `player_button("like", …)` with no handler (shell/player_bar.rs:315-320). TF toggles Add/Remove from My Collection (player_bar.rs:1091-1098). (2) "…" menu has only "Don't play this" (player_bar.rs:331-357). TF's `playing_menu` adds Add to playlist, Go to track radio, Go to album, Credits, Go to artist, Share (menus.rs:1101,1105-1224). (3) Bit-perfect and compact buttons exist (F5). | player_bar.rs:1091,1169,1242 | shell/player_bar.rs |
| ui/quality_pill | done (real quality) | | | shell/quality_pill.rs |

## F3 Navigation (the large gap)

| Module | Status | Missing features | TF | GPUI |
|---|---|---|---|---|
| app.rs actions/state | **partial** | No action layer for: toggle favourite/follow, add/remove playlist track, create/edit/delete playlist, Reload page (TF "Refresh"), SaveRadio/SaveQueue, CopySongs/PasteSongs, Quit/CloseWindow, OpenUri. Notices: only the player-bar `Notice` line (player_bar.rs:196). No toast host. | app.rs (Action enum), ui/mod.rs:1474-1520 (toasts) | – |
| app/known | **deferred-by-ruling** ("known_item NÃO é portado", f3-navegacao.md:24) | | known.rs | – |
| ui/sidebar | **partial** | Present: Music, Search, Collection, Liked Songs, playlist list with skeleton/empty/retry (sidebar.rs:367-440, 529-600). Missing: Explore/Feed/Upload entries (→ F8, ok). Collection sub-list (Mixes & Radio, Playlists, Albums, Tracks, Videos, Profiles, Purchases, Save for Later, Downloaded; TF 1988-2006 → partly F6/F8). "Create a playlist" button and menu (TF 716, 2409); Playlist/Folder choice (2421-2434). **Sort playlists** menu: Library order / Recently played / Name / Recently added / Local custom order / TIDAL order (TF 509-520, 2452). Folders in the sidebar (TF 2390-2434, rename/delete 3431-3443). Pin to top / Unpin (3478-3480), "Play now" on row hover (3460, 181-184). Right-click on a playlist row: not found. Tooltip "Show sidebar (Ctrl+B)" (TF 646): not verified. | sidebar.rs | shell/sidebar.rs |
| ui/topbar | **partial** | Present: Back/Forward, search input with debounce and dropdown, Up/Down/Enter/Esc, avatar with "Log out" (top_bar.rs:115-123, 185, 344-346, 473). Missing profile-menu items: Profile, My Activity (F8), Manage subscription, Settings (F7), Help / Check for updates / Keyboard shortcuts / Get Support / Legal (TF 889-946). Update pill and background-task text ("Updating My Collection…", TF 539-541). Ctrl+F focus search (keys.rs:53). | topbar.rs:889-931 | shell/top_bar.rs |
| ui/home, home_feeds | **partial** | Home with shelves, For you, cache-first, offline, skeletons and "View all" route: done (ledger T2/T10). Staff Picks/uploads tab hidden by ruling (f3-navegacao.md:134). Feed (home_feeds activities) → F8 (f3-navegacao.md:28). Shelf card `…` menu: Play and Go to only (per plan); no Add to playlist/Like on cards. | home.rs, home_feeds.rs | pages/home.rs, shelf.rs, cards.rs |
| ui/search | **partial** | Present: pills (Tracks, Albums, Artists, Playlists, Videos), Top hit, Did you mean, offline state, retry (search.rs:80-84, 223-235, 549, 640). Missing: result row actions (the track results are a TrackTable with the same thin menu). Recent searches (F6, roadmap:39). Not verified: per-type "View all". | search.rs | pages/search.rs |
| ui/artist, artist_blocks | **partial** | Present: Play, Top tracks (10 + Show all), Albums / Singles & EPs / Compilations chips, Fans also like, Videos, About/bio (artist.rs:226-272, 325-387). Missing: **Shuffle** and **Artist radio** buttons on the header (TF artist.rs:917-998), Follow/Share/More (TF 969-983), Playlists section (TF 221), Credits section (TF 354), "Live albums" and "Appears on" (**deferred-by-ruling**: v1 has no APPEARS_ON, pages/artist.rs:7-8), own-profile edit (TF 2166-2284, only for the creator; low value). Artist radio is only reachable from Now Playing (now_playing.rs:974). | artist.rs | pages/artist.rs |
| ui/library, ui/collection (lists) | **partial** | Present: Collection with pills Tracks / Albums / Artists / Playlists (collection.rs:55-78), Liked Songs page. Missing: **Mixes & Radio**, **Videos** (F8), Profiles label. "Filter albums / profiles / playlists" fields (TF library.rs:33,39,45). Empty states "No saved albums…" (TF 31-38): GPUI has a single "Nothing here yet" (collection.rs:393). Per-page sort and "Create playlist/folder" via the page `…` (see page_options). | library.rs, collection.rs | pages/collection.rs |
| ui/collection (album/playlist/mix pages) | **partial** | Present: hero, Play, tracks (virtualised, windows), recs, review and credits, offline state (album.rs:236, playlist.rs:243, mix.rs:141). Missing: **Shuffle** pill; **Add to My Collection** (heart/captioned) button; **Share** menu (Copy link, Embed, Invite) ; **More** menu (TF more_menu: item menu + Refresh); **Credits** button (TF credits_shown); **Download** (F6); filter field "Filter playlist on title, artist or album" (TF collection.rs:1054,1100); **sort by column header** (TF 2574, sort_by_text_key 3220); **multi-disc volume headings** (TF `volume_spans` 2225); **play face** "Starting…/Pause" on the Play pill (TF `play_face` 1401); edit playlist (dialog); owner byline with link to profile and "contributors" text (TF 4515-4590); quality badge (TF 837, not verified in GPUI). | collection.rs | pages/album.rs, playlist.rs, mix.rs |
| ui/album_extras | **partial** | Present: review, credits, recommendations (ledger T4). Missing/not verified: "Other versions", "More albums by {artist}", "Related albums/artists" (TF 337-351); "Refresh list" (TF 125). Per-track credits: "adiado" (ledger T4). | album_extras.rs | pages/album.rs |
| ui/page_options | **missing** (ledger pendency: "parcial") | `…` next to the title of Albums / Profiles / Mixes & Radio (sort) and Playlists (Create playlist, Create folder, Sorting), choice saved per page (page_options.rs:1-3,71,94,102,109). No code in GPUI. | page_options.rs | – |
| ui/menus | **partial (severe)** | GPUI row menu = Play, Go to album (playlist/Home only), Go to artist (first artist only), Copy link (track_table.rs:578-665). **Not reachable by right-click** (no `MouseButton::Right` handler anywhere in `crates/app/src`; only the `…` popover). Missing vs TF `track_menu` (menus.rs:1105-1224): **Play next** (1131), **Add to queue** (1138), **Remove from queue** (1146), **Add to playlist** with search and new-playlist (492-597), **Remove from playlist** (1168), **Add/Remove My Collection** (1176), Save for later (F6), **Go to track radio** (1183), **Credits** (1206), Go to artist submenu for several artists (676), Share (Copy link / Embed / Invite, 442-481), Download (F6). Also missing: **picked_menu** for multiple selected rows (1229-1310); **album/playlist/artist/mix card menus** (1474-1507: Add to collection, Add to playlist, Share, Go to artist, Move to folder 597); menu header with cover (head 135). The engine already has `InsertInQueue`-like behaviour (queue rules 2, 6) and the queue panel exists, but no row calls it (the only "Add to queue" UI is in now_playing.rs:1119 for suggestions). | menus.rs | pages/track_table.rs, cards.rs, sidebar.rs |
| ui/dialogs | **missing** (relevant parts) | Create playlist (title, description, public toggle, cover) (dialogs.rs:1445), Edit playlist incl. collaborators (1598, 1297), Folder name (1527), Delete confirmation (confirm_pill 970), Keyboard shortcuts card (1750), duplicate-track prompt on adding songs already in a playlist (`duplicate_message` 682). Plugin/embed dialogs excluded. None exists in GPUI. | dialogs.rs | – |
| ui/keys | **partial** | GPUI: Ctrl+B, Ctrl+Shift+M, Alt+Left/Right (shell/mod.rs:80-81, router.rs:324-325); media keys via MPRIS (f5 ruling). Missing vs TF (keys.rs:35-110, 180-271): Space play/pause, Ctrl+←/→ previous/next, Ctrl+↑/↓ volume, Shift+←/→ seek 10 s, M mute, S shuffle, R repeat, Q queue, L lyrics, B (sidebar), / and Ctrl+F focus search, Ctrl+, settings, Ctrl+H home, Ctrl+L liked, Ctrl+Shift+A/B open artist/album URI, Ctrl+W close, Ctrl+Q quit, "?" shortcuts card. In-table: Ctrl+A, Delete, Ctrl+C/X/V (copy/cut/paste songs; list_shortcuts, collection.rs:3046-3145), Shift+Arrow range extend (3147-3178). Not verified: whether the search field has Ctrl+F. | keys.rs, collection.rs:3046 | shell/mod.rs, router.rs |
| ui/sticky | **missing** (ledger pendency; f3-navegacao.md:25 "entra se for barata", it did not) | Pinned compact bar on album/playlist/mix/radio pages after the header scrolls away (cover 64, title, byline, action buttons) (sticky.rs:1-40, BAR_HEIGHT 88). | sticky.rs | – |
| ui/scroll_anchor, autoscroll/ | **partial** | Scroll restore on back/forward: done (ledger F3 review fix). Anchoring against content growing above the viewport: not verified / probably n/a (GPUI virtual list). `autoscroll/` is the lyrics/queue follow: done in F4 (QueueFollow, lyrics spring). | scroll_anchor.rs, autoscroll/ | queue_panel.rs, now_playing.rs |
| bidi | **missing** (ledger pendency). Not verified whether GPUI shapes RTL text. Lyrics support `rtl` alignment (now_playing.rs:18, 1277) but titles/artists have no RTL handling. | | bidi.rs | – |
| images, texture_fit | done / n/a: GPUI `img()` with valid TIDAL sizes (ledger F3 review: 403 fix). Texture fitting is an egui mechanic. | | | pages/cards.rs |
| playlist_cover | **partial**: set_playlist_cover exists in `tidal` (playlist_edit.rs:301), no UI (needs the edit dialog); custom cover moved to F4 by ruling (f3-navegacao.md:25) and never wired. Auto mosaic cover for playlists without an image: not verified. | | playlist_cover.rs | – |
| ui/backdrop | **partial**: now-playing backdrop done (now_playing/backdrop.rs). Page header colour backdrop: not verified; "polish → F7/F4" by ruling (f3-navegacao.md:25). | | backdrop.rs | – |
| ui/cover_tilt | **deferred-by-ruling** ("tilt ... F7/F4", f3-navegacao.md:25). | | cover_tilt.rs | – |
| ui/blocked | **partial** | Block/unblock exists in the engine and bar ("Don't play this", player_bar.rs:335-353; `block_artist` player.rs:2031). TF Settings > Blocked list with Unblock (blocked.rs:1-40): no list UI (Settings is F7). No "Block artist" in any menu. | blocked.rs | – |

## F4 Full playback

| Module | Status | Missing | TF | GPUI |
|---|---|---|---|---|
| ui/queue | **partial** | Done: Playing from, Next up, History, Clear, drag in Playing next, remove, retry (queue_panel.rs). Missing: **Save as a playlist** (TF queue.rs:79; needs create_playlist; stated at queue_panel.rs:15), "Recent" tab (TF 42, 473-491): GPUI shows History inside the queue, not verified as equivalent, "Load more" for recent (TF 550), row `…` menu (TF 1329). | queue.rs | shell/queue_panel.rs |
| ui/now_playing | done / **partial** | Done: Similar tracks / Credits / Lyrics tabs, radio buttons, backdrop. Missing: Full-screen toggle and "Leave full screen (Esc)" (TF now_playing.rs:452-454; GPUI only "Close now playing", now_playing.rs:818), Released/Label info (TF 750-753, not verified), `…` menu (TF 1124) — only "Add to queue" on suggestions (now_playing.rs:1119). | now_playing.rs | shell/now_playing.rs |
| ui/player_background, motion_events | done (PlayerBackground setting, spin/coast constants per plan). Pixel parity: not verified. | | | now_playing/backdrop.rs |
| ui/player_utility | **partial** | Volume, mute? Sound output popover and bit-perfect status are done (F5, audio_output.rs). Mute toggle (TF 80-82) and "Volume (%)" label: not verified. | player_utility.rs | shell/audio_output.rs, player_bar.rs |
| lyrics, ui/lyrics, lyrics_follow | done (LRCLIB/LRC, spring follow, Sync button, Instrumental, rtl) | Full-screen lyrics (TF lyrics.rs:145) missing (same as now_playing). | lyrics.rs | app/lyrics.rs, now_playing.rs |
| ui/album_credits | **partial**: album credits and review sections on the album page exist; TF has a dedicated Credits page/dialog with "Info" and "Additional Credits" tabs (album_credits.rs:137-138, 761) reached from a header Credits button. Not in GPUI. | | album_credits.rs | pages/album.rs |
| app/radio, ui/radio | **partial** | Radio pages (track/artist/playlist/album/mix) done (pages/radio.rs). Missing: **Save as playlist** (TF collection.rs:1421 `save_radio`; GPUI radio.rs:14 says no create_playlist), Add/Remove My Collection for a mix (TF radio.rs:255). "Based on …" subtitle strings: not verified. | radio.rs | pages/radio.rs |
| tidal_engine/crossfade, adaptive, limiter, processing | done (ledger T6a/T6b); EQ hook → F7 | | | engine/crossfade.rs, limiter.rs, adaptive.rs |
| audio_tap | **n/a** (Luna-only, f4 ruling) | | | – |
| play_report/ | done (SQS batch, default ON by ruling) | | play_report/ | app/play_report.rs |

---

## Consolidated gap list (by user impact)

| # | Gap | Size | Depends on |
|---|---|---|---|
| 1 | **Toast/notice host** for action feedback ("Added to playlist", "Removed", errors). Only the player-bar Notice exists. | S | – |
| 2 | **Favourites mutation** (like heart in player bar, rows, page headers; favourite album/artist/playlist/mix; follow artist) with optimistic UI and rollback on refusal. Dead heart in player bar. Needs `tidal` write calls and update of `favorite_ids` cache. | M | tidal crate write calls |
| 3 | **Row context menu** (right-click and `…`): Play next, Add to queue, Remove from queue, Go to track radio, Credits, Go to artist (multi-artist), Go to album on all contexts, Copy link, Like. | M | #1; #2 for Like |
| 4 | **Playlist write API + Add to playlist picker** (search, recent, new playlist, duplicate prompt), Remove from playlist. `add_tracks`/`remove_tracks` exist but have no UI. Needs `create_playlist` in `tidal`. | L | #1; tidal create/rename/delete + folders |
| 5 | **Page header actions**: Shuffle, Add-to-collection heart, Share, More (item menu + Refresh), Credits, artist Shuffle/Radio/Follow. | M | #2, #3 |
| 6 | **Playlist dialogs**: create, edit (title/description/public/cover), delete confirm, folder create/rename/delete; "Save queue / Save radio as playlist". | L | #4 |
| 7 | **Global keyboard shortcuts**: Space, Ctrl+←/→/↑/↓, Shift+←/→ seek, M/S/R/Q/L, / and Ctrl+F, Ctrl+Q, Ctrl+L/H, plus a shortcuts card. | M | – (engine commands exist) |
| 8 | **Track-table selection**: click, Shift/Ctrl multi-select, Ctrl+A, Delete, picked-songs menu, Ctrl+C/X/V; arrow navigation. | L | #3, #4 |
| 9 | **Dynamic window title** (Artist - Title) + taskbar. | S | – |
| 10 | **Sidebar**: Create playlist button, sort menu, folders, pin, Play-now on hover, right-click menu (rename/delete/pin). | L | #4, #6 |
| 11 | **Collection**: Mixes & Radio section; per-section sort (page_options); filter fields; specific empty states. | M | – (mix list reads exist: `user_playlists` and `blocked_lists` are there; Mixes list endpoint: not verified) |
| 12 | **Filter field and column sort** on album/playlist/liked; multi-disc headings. | M | – |
| 13 | **Profile menu items** (Profile, Help, Legal, Manage subscription) and **Profile page** (followers/following, public playlists) + user_names. | M | profile endpoints (not verified) |
| 14 | **Sticky pinned bar** on album/playlist/mix/radio. | M | #5 |
| 15 | Full-screen Now Playing / Lyrics, Escape to leave. | S | – |
| 16 | Artist page: Playlists and Credits sections; album "Other versions", "More by {artist}". | S–M | endpoints: not verified |
| 17 | Blocked list UI (lives in Settings → F7) and "Block artist" menu item. | S | #3 |
| 18 | bidi/RTL for titles, colour emoji: **not verified**; probably GPUI text system dependent. | – | spike first |

Deferred by ruling (not gaps): known_item (f3:24), Staff Picks/uploads, Feed (f3:28 → F8), disk store and resampler (f2:23), Appears On (artist.rs:7-8), cover tilt (f3:25), audio_tap, EQ hook (F7), light theme (F7), mac/win visuals (roteiro docs/testing).

---

## Proposed gap phase (F3.5): 8 tasks, dependency order

Rules to pass on to every task (from memory): atomic commits (one logical change each, each compiling), Portuguese commit messages `tipo(escopo): descrição`, pin release tags for any new dependency, generation guard on every async result, optimistic UI with rollback. TidalFast is behaviour reference only; rewrite, don't copy.

1. **tidal: write endpoints.** Crates: `tidal`, `model`.
   - Calls: add/remove favourite for track/album/artist/playlist/mix, follow/unfollow artist, create/rename/edit/delete playlist, folder create/rename/delete/move.
   - TF ref: `api/tidal/playlist_v2.rs`, `api/tidal/mod.rs`.
   - Tests: `add_favorite_track_posts_user_scope`, `remove_favorite_is_delete`, `follow_artist_roundtrip`, `create_playlist_returns_uuid_and_etag`, `delete_playlist_412_retries_once`, `rename_playlist_keeps_description`, `folder_move_uses_trn`, `favorite_ids_cache_updates_after_write`.
2. **app: toasts, window title, global keys.** Crate: `app`.
   - Toast host (stacked, fade, errors longer: TF `ui/mod.rs:1474-1520`), title sync (TF `app.rs:13310`), keymap (TF `keys.rs:35-110`) plus a shortcuts popup.
   - Tests: `toast_expires_and_errors_stay_longer`, `title_follows_playing_track`, `title_resets_when_paused`, `space_toggles_play`, `keys_ignored_while_text_focused`, `ctrl_up_changes_volume_by_five`, `shift_right_seeks_ten_seconds`.
3. **app: like/follow wiring** (needs 1, 2). Crate: `app`.
   - Player-bar heart, track-row heart, header heart, artist Follow; shared `Favorites` entity with optimistic toggle and rollback.
   - Tests: `like_toggles_optimistically`, `like_refusal_rolls_back_and_toasts`, `late_response_does_not_undo_user_toggle`, `heart_state_follows_ids_cache`, `signout_clears_favorites_state`.
4. **app: track context menu** (needs 2, 3). Crate: `app` (`track_table.rs`, `player_bar.rs`, `now_playing.rs`).
   - Right-click and `…` open one shared builder: Play next, Add to queue, Remove from queue, Like, Go to track radio, Credits, Go to album/artist (multi-artist submenu), Copy link; same builder for the player bar and now-playing menus.
   - Tests: `row_menu_lists_play_next_and_add_to_queue`, `right_click_opens_menu`, `add_to_queue_blocked_track_hidden`, `go_to_album_hidden_on_own_album`, `playing_menu_has_no_play_next`, `remove_from_queue_only_for_manual_rows`.
5. **app: playlists — picker and dialogs** (needs 1, 2, 4). Crate: `app`.
   - Add to playlist submenu (search, new playlist, duplicate prompt), Remove from playlist, create/edit/delete dialogs, folder dialogs, Save queue/radio as playlist.
   - Tests: `add_to_playlist_calls_add_tracks_with_etag`, `duplicate_prompt_before_adding`, `create_playlist_dialog_validates_title`, `delete_playlist_requires_confirm`, `save_queue_as_playlist_keeps_order`, `playlist_page_refreshes_after_edit`, `sidebar_list_updates_after_create`.
6. **app: page headers + filter/sort/disc headings** (needs 3, 5). Crate: `app` (`pages/*`).
   - Shuffle, heart, Share (Copy link), More (Refresh, item menu), artist Shuffle/Radio/Follow, filter field, column-header sort, multi-disc headings.
   - Tests: `shuffle_button_plays_context_shuffled`, `filter_matches_title_artist_album`, `sort_by_duration_toggles_direction`, `disc_headings_split_multi_disc`, `refresh_reloads_page_once`, `playing_row_survives_filter`.
7. **app: sidebar and collection** (needs 5). Crate: `app`.
   - Sidebar create/sort/folders/pin/right-click; page_options per section (Mixes & Radio section, sort persisted in `settings.json`).
   - Tests: `sidebar_sort_persists_per_account`, `pin_moves_playlist_to_top`, `folder_groups_playlists`, `collection_mixes_section_lists_mixes`, `page_sort_saved_per_page`, `sidebar_rename_updates_row`.
8. **app: selection, sticky bar, full screen** (needs 4, 5, 6). Crate: `app`.
   - Multi-select (click, Shift/Ctrl, Ctrl+A, Delete, picked menu), sticky pinned bar, full-screen now playing/lyrics.
   - Tests: `shift_click_selects_range`, `ctrl_click_toggles_row`, `delete_removes_picked_from_editable_playlist_only`, `picked_menu_shows_count`, `sticky_bar_appears_after_header_scrolls`, `escape_leaves_fullscreen`.

Not in the phase (spike or later): profile page and `user_names` (endpoints not verified), bidi and colour emoji (not verified, needs a GPUI text-system spike), Blocked list (F7 Settings), per-track credits, Recent searches/Save for later/Downloads (F6).
