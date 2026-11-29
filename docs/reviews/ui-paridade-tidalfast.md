# UI parity audit: TidalFast (egui) vs TidalGPUI (GPUI)

Repo `/home/gusmunix/Developer/TidalGPUI/source`, main. READ-ONLY audit, no code changed.
References: `labs/TidalFast/src` (egui), `docs/reference/inventario-egui/{a-shell,b-paginas,c-reproducao,d-conta,complemento}.md`, `docs/reference/ui-gate-checklist.md`, skills in `.agents/skills/gpui-kit{,-design-guides}`.
Method: static comparison file-by-file. "VERIFIED" = confirmed in our source. Where live behaviour can't be proven statically, an exact runtime check is given.

## 1. The 14 live bugs — verdict + fix point each

### #1 Playlist shows recommendations, Album shows credits+odd list, not tracks — VERIFIED (structural)
- Our `PlaylistView::page` renders `playlist-recs-section` **between actions and table** (`crates/app/src/shell/pages/playlist.rs:345-370`), recs table `Owned/Compact`. Track table always appended after (`:370`), but while track windows are empty/loading the page visually = hero + "Recommended" only.
- Our `AlbumView::page` renders review + flat `album-credits` list **between actions and table** (`shell/pages/album.rs:325-373`, rows `:338-364` name left / role right).
- TidalFast: playlist recommendations render **after** the table (`labs/TidalFast/src/ui/album_extras.rs:38-135`, 40 above heading, rows, refresh at end); album page has **no inline credits** — credits live on a separate `AlbumCredits` page with Credits/Info tabs and per-track cards (`ui/album_credits.rs:51-182,470-582`).
- Fix: playlist.rs move recs section below `self.table`; album.rs remove inline extras (or gate behind Credits button) and add `Route::AlbumCredits` + page (router.rs:43-91, shell/mod.rs `content_area` ~:893). Runtime check: open playlist/album with dev network log; confirm `/v1/playlists/{id}/items`, `/v1/albums/{id}/tracks` return items and ids `playlist-row-0`/`album-row-0` exist while `playlist-recs-section`/`album-credits` render position.

### #2 Feed horizontal navigation steals vertical scroll — VERIFIED (structural, home/explore shelves)
- Our Feed page itself is vertical rows (`shell/pages/feed.rs:93-130`, no horizontal scroller) — the offending surfaces are the home shelf rows `cards::shelf_section` (`shell/pages/cards.rs:948-961`, `.overflow_x_scrollbar()`, no arrows, no `lock_scroll_axis`) and `card_row` (`:973-981`).
- TidalFast shelves: paging arrows only on overflow, smooth 0.35s slide, no scrollbar (`widgets.rs:5189-5333`, `SHELF_SLIDE` complemento §1.4); pills row scrolls by wheel+drag with edge chevrons (`search.rs:34-43,202-217`).
- Fix: port the existing arrow pattern in `shell/pages/explore.rs:133-212` (`arrows()` + `arrow()` + `track_scroll`) into `cards::shelf_section`/`card_row`; add `lock_scroll_axis`; hide scrollbar (`overflow_x_scroll` + arrows instead of `overflow_x_scrollbar`). GPUI skill: `gpui-kit` scrollables.

### #3 Player bar: blur/color, cover art, volume — VERIFIED (3 sub-items)
- (a) No cover art: `track_info` draws only a placeholder div (`shell/player_bar.rs:317-336`); `current_catalog_track()` is fetched (`:282`) but only used for the `…` menu, never painted. TidalFast paints `playing_cover` 52×52 r3 (`ui/player_bar.rs:689,741`) via `widgets.rs:481-540` (2s hold across songs). Fix: paint `img(cover.url(52,52))` in the `now-playing-open` div.
- (b) Volume glitched: icon is a dead `icon()` (`:796`), not a button — no mute toggle; slider always-visible horizontal 80px committing live (`:741-798`). TidalFast: speaker click `ToggleMute`, vertical popup 32×98 + wheel/keys (`ui/player_utility.rs:15-335`). Fix: wrap icon in `player_button` → `player.mute(cx)`; add popup or keep inline but add mute + `Unmute/Mute` tooltips.
- (c) No blur/color mode: `PlayerBackground` setting exists (Blur default, `settings.rs:47-51,537-542`) and `NowPlaying::background()` reads it (`now_playing.rs:399-400`, pre-rendered `backdrop` module `:26,316-318`) — but the **player bar** is flat `floating_surface` (`player_bar.rs:267`) with no backdrop treatment, and whether Blur/Color visibly differs needs runtime check (GPUI has no image filter; pre-rendered strip is the documented substitute, now_playing.rs:10-13). Runtime check: toggle Appearance → Player background, compare now-playing backdrop frames.

### #4 Only Lossless, never Max — VERIFIED (settings default + login flow gap; pill itself correct)
- `quality_pill_label` mapping is correct (`shell/quality_pill.rs:31-40`, MAX gold per palette `:54-60`).
- Root causes: (1) default `tidal_quality: Lossless` (`settings.rs:222`); (2) neither login flow upgrades quality — "Log in with Max (hi-res)" only picks PKCE flow (`shell/login.rs:176-188`, `session.sign_in_pkce`), same as TidalFast (`labs/.../ui/login.rs:163-170` + `app.rs:4065-4070`); (3) requested quality reaches `playback_info` only via `Player::set_quality` (`player.rs:2652-2662` ← `settings.rs:194-203`).
- Fix: on Max/PKCE sign-in success, `set_tidal_quality(HiResLossless)` + `player.set_quality` (new hook in `session`/login success path); keep user override afterward. Runtime check: set Max, play known hi-res track, confirm `/playbackinfopostpaywall` requests FLAC_HIRES and `actual_quality == HiResLossless` (`crates/tidal/src/playback.rs:110-121`, resolve path `player.rs:3925-3931`).

### #5 Window controls in wrong position — VERIFIED (structural, platform-dependent)
- Kit `TitleBar` draws min/max/close at the **right end** of the bar on Win/Linux, nothing on macOS (`title_bar.rs` `WindowControls`, empty div on macOS; native traffic lights via our `traffic_light_position (16,20)` in `shell/window.rs:63-68`).
- Our bar: `TitleBar` lives inside the content column, controls after avatar (`shell/mod.rs:1092-1110`), with comment "semáforos sobre a sidebar (16,20)" — i.e. macOS lights float over sidebar while bar starts at column x=16. TidalFast: Win 3×46pt right (`ui/mod.rs:1260-1369`); Linux 28pt circles left+right groups (`:1251-1357`); narrow-window rule pushes topbar down (`:1136-1139`).
- Fix: `shell/window.rs:59-74` + `shell/mod.rs:1092-1110` — per-platform control placement; runtime check on each OS (esp. Linux: kit renders its own set only when client-decorated; macOS: verify 16,20 alignment with sidebar header which pads left 80 on mac `sidebar.rs:270`).

### #6 Search dropdown glitchy — VERIFIED (4 defects)
`shell/top_bar.rs`: (1) dropdown clipped, items unreachable: `max_h(8 rows)` + `.overflow_hidden()`, no scroll (`:595-611`); recents same (`:444-460`, 11 rows). TidalFast caps height above player bar + scrolls (`search.rs:1247-1262`). (2) Enter ignores highlight: `submit()` always opens `Route::Search{query}` (`:310-320`); arrows move `selected` (`:322-339`) but nothing consumes it. TidalFast Enter takes highlighted (`search.rs:1289-1308`). (3) Rows show title only (`hit_title`, `:763-772`) — TidalFast rows have 64px cover, kind line, explicit badges, `…` button (`search.rs:742-931`). (4) No outside-click close (only `Escape` action `:564`); TidalFast closes on outside click (`search.rs:1373-1384`).
- Fix: all in `top_bar.rs` — scrollable dropdown (`overflow_y_scroll` + max_h), Enter opens `selected` hit via `open_hit`, richer rows, click-outside handler.

### #7 Double-click search bar maximizes — VERIFIED (mechanism confirmed in kit)
- Search field is a child of the kit `TitleBar` (`shell/mod.rs:1092-1110`); kit root bar has `.on_double_click(zoom_window)` on Linux / `titlebar_double_click()` on macOS (`title_bar.rs` ~:347-353). Double-click in the input (word select) bubbles and zooms the window.
- Fix: `search-field`/`search-bar` div in `top_bar.rs:556-583` gets `.on_double_click(stop_propagation)` (Stateful only — wrap or use `prevent_default` on mouse down already present for rows). Runtime check: double-click search text, window must not zoom.

### #8 Sidebar should use TIDAL logo, not text — VERIFIED (no logo anywhere)
- Panel header paints text `"TIDAL"` (`sidebar.rs:276-279`, `SMALL_HEADER_TITLE`); rail header has **no logo at all**, only expand button (`:884-908`). TidalFast draws vector `theme::logo(mark, 24, text)` (`labs/.../ui/sidebar.rs:643,2486`).
- Trademark-safe handling (report only, no assets added): do NOT embed the pasted SVG or any TIDAL wordmark/logo file. Options: (a) keep styled text (nominative use, lowest risk); (b) draw a generic music glyph from our own `assets/icons` (already the pattern: `icon("music",…)`). Fix point if (a): keep `sidebar.rs:276-279`, add equivalent mark to rail header. The pasted black/white SVG was NOT added to the repo.

### #9 Collection: only Tracks works — NOT REPRODUCED STATICALLY (wiring looks complete)
- All five sections are implemented: pills (`collection.rs:473-480`), `tracks_section` via `Route::LikedSongs` (`:618-655`), `grid_section` for Mixes/Playlists/Albums/Artists (`:659-770`) fed by `fetch_grids` (4 parallel `read_all`, per-shelf `kept()` errors → failed blanks with retry, `:407-447`).
- Candidate failure points: `start_grids` early-return when api absent (`:398-404` — guarded by re-call on sign-in, `:387-392`, looks right); `read_all` pagination stall; empty-account grids showing skeleton vs empty blank. Runtime check (required): open each pill, log `/v1/favorite_albums|favorite_artists|user_playlists|favorite_mixes` traffic, record which `collection-{slug}` body renders (skeleton/grid/failed/empty). Fix pointers: `collection.rs:398-447` (fetch), `:690-769` (grid body), `library.rs` views.

### #10 Sidebar sort doesn't work — PARTIALLY VERIFIED (reduced choice set; persistence path ok)
- Sort menu exists (`sidebar.rs:424-445`) with only 3 choices (`library.rs:31-39` RecentlyPlayed/Name/Tidal) vs TidalFast 6 (Library order, Recently played, Name, Recently added, Local custom order, TIDAL order — inventario a-shell §10 + `labs/.../ui/sidebar.rs:506-554`). Missing: Recently added, Local custom order, Library order.
- Apply path (`sidebar_entries`, `library.rs:172-202`) and persistence (`edit_prefs` → settings per-account) are wired; `RecentlyPlayed` depends on `note_played` on context change (`sidebar.rs:175-188`).
- Runtime check: reorder evidence — change sort, restart, confirm order persists; check `history` feed for recently-played. Fix: `library.rs:23-39` + `sidebar_entries` (add missing sorts), keep `SidebarSort::CHOICES` label parity.

### #11 Home English + horizontal scrollbar — VERIFIED (scrollbar + axis)
- Shelf rows use `.overflow_x_scrollbar()` (visible scrollbar, `cards.rs:948-961,973-981`); vertical wheel over a row scrolls it horizontally (no `lock_scroll_axis` on those rows — only the page column has it, `shell/mod.rs:934`). TidalFast: no shelf scrollbar, arrow paging (`widgets.rs:5189-5333`).
- Same fix as #2. ("Home in English" = locale note: feed renders regardless of locale; if strings stayed English, check `settings.language` → `set_language` path `settings.rs:119-130` + `shell/mod.rs:793-804`.)

### #12 Settings must mirror TidalFast (+ Last.fm, feed, explore) — VERIFIED (gaps listed)
- Our screen (`shell/pages/settings.rs`) is one scrolling column of cards; file header admits "sem as abas nem a busca" (`:9-11`). Present: account, quality (Low/High/Lossless/Max + wired `set_quality`, `:290-320`), background picker (`:434`), playback (`:467`), audio/output (`:548`), appearance (`:588`), storage (`:656`), about (`:687`).
- Missing vs d-conta §10-25: tab bar General/Playback/Downloads/Account/About + filter (`labs/.../ui/settings.rs:285-352`); Video quality (`:548-576`); Audio metadata / Hide Uploads / Collection-in-sidebar / Middle-click autoscroll / TIDAL client id+secret+PKCE id (`:838-1145,1285-1482`); Storage sizes/clear-cache (`:1680-1828`); Updates channel/auto (`:1913-2004`); Equalizer section (ours is a separate route — acceptable); proxy UI (settings has fields, page wiring TBD — check before claiming).
- Last.fm: TidalFast has **no Last.fm settings** — only a Luna-host refusal of LastFM plugin builds needing TIDAL's own API key (`luna/mod.rs:560,645-775`, `parity_tests.rs:576-609`). Verdict: nothing to mirror; if our app has no plugin system, document "intentionally absent" instead of adding.
- Feed: EXISTS (`shell/pages/feed.rs` + `FeedStore`, month groups This/Last/Older — matches `feed.rs:68-80`). Missing vs inventory: `…` per-row menu? (check `feed.rs:219+` — rows have click only?) and unseen-dot parity (present `:195-206`). Largely present.
- Explore: EXISTS (`shell/pages/explore.rs`, pill modules with arrows ` :133-212`, view-all → Shelf). Missing vs inventory e §45-48: icon-link grid modules, all-track tables (`TABLE_ROWS=5`), promo/featured cards, genre card — verify at runtime against `pages/explore` payload. Swimlane: Explore shell+routing present; module-type coverage partial.

### #13 Album credits / odd list — VERIFIED (same as #1 album part)
- See #1. TidalFast album page = hero + actions + filter + sortable table + shelves; credits only via Credits button → separate page (`collection.rs:1029-1032,1202-1342` vs `album_credits.rs`). Our inline `album-review` + `album-credits` sections (`album.rs:326-372`) are the "credits + strange list". Fix: `album.rs:168-200,325-373`.

### #14 Fonts: Nationale NOT permitted — use Geist — VERIFIED + file list
- Verdict: **Do not embed Nationale** (7 commercial `.otf` in `.../TIDAL-Logo&Fonts-2021Q4/Fonts`, no license file found — assume unlicensed). **Use Geist (OFL)**.
- Local Geist files (NOT static weights — variable fonts): `/home/gusmunix/.local/share/fonts/g/`: `Geist[wght].ttf`, `GeistMono[wght].ttf`, `Geist_Italic[wght].ttf`, `GeistMono_Italic[wght].ttf`, `GeistPixel[ELSH].ttf`, `GeistSerif[ELSH].ttf`. System fc-list confirms them installed — good for dev, but embedding needs files in-repo.
- Current embed pattern is **`include_bytes!` + `add_fonts`** (`theme/mod.rs:85-94`: `include_bytes!("../../assets/fonts/HankenGrotesk.ttf")`), NOT rust-embed (rust-embed `AppFiles` covers only `icons/*.svg`, `:114-118`). Mirror that: add files to `crates/app/assets/fonts/`, extend `add_fonts`, set `tokens::typography::FAMILY`.
- Nothing downloaded (sandbox network uncertain, per instructions). Fetch list (Vercel geist-font repo, OFL): static TTFs — `Geist-Regular.ttf`, `Geist-Medium.ttf`, `Geist-SemiBold.ttf`, `Geist-Bold.ttf` (+ `GeistMono-Regular/Medium` for numerals/embeds if wanted) from `https://github.com/vercel/geist-font/tree/main/packages/nextjs/font-files` (or npm `geist` dist). Alternatively embed the local variable `Geist[wght].ttf` (OFL allows) and confirm GPUI `add_fonts` interpolates requested weights at runtime. Also keep `HankenGrotesk-OFL.txt` convention: add `Geist-OFL.txt`.

## 2. Full-pass deviations (inventory vs our code)

Shell/chrome
- (P1) No app menu (File/View/Playback/Help) — TidalFast `titlebar.rs:136-204`; we show kit TitleBar only. Same-command parity (ui-gate §5) untestable for menu-only actions.
- (P1) Account menu 3 items (`top_bar.rs:795-845`) vs 8 incl. Profile/Manage subscription/Help/Legal (`topbar.rs:882-956`). Missing Profile page route? (no `Route::Profile` — TidalFast has Profile page, d-conta §8).
- (P1) No update badge/spinner in topbar (`topbar.rs:130-174,537-544`); ours has text offline indicator only.
- (P2) Search fixed 280px; TidalFast grows 280→400 on focus (`topbar.rs:389-398`).
- (P2) Login column 320 vs 340; no proxy expander on login screen (`login.rs:174-197`).
- (P0) Sidebar: **zero drag-and-drop** (no `on_drag`/`on_drop` in `sidebar.rs`) vs full DnD — reorder, MoveToFolder, drop-tracks-onto-playlist (`labs/.../ui/sidebar.rs:244-314,262-271,2734-2776,3500-3620`).
- (P1) Sidebar missing: folder expand/collapse visuals parity (exists? `toggle_folder` yes), cover hover-play veil (check `ContextPlay::overlay` parity), expanded-art bottom panel (absent — TidalFast `:1270-1342`), pinned `Pin` indicator present (`:1274-1279`).
- (P1) Collection flyout exists (`sidebar.rs:764-862`) but 8 rows (5 sections + save/history/downloads) vs 9 inline rows + Downloaded in TidalFast.

Player bar / queue / now playing / lyrics
- (P0) Shuffle/Repeat permanently disabled (`player_bar.rs:439-445,470-475` hardcoded `true`) vs working `ToggleShuffle/CycleRepeat` (`ui/player_bar.rs:1449-1612`).
- (P1) No quality pill overflow rule / narrow hiding; pill geometry = spec-§6 badge (22px) not the 40px layered pill (`quality_pill.rs` vs `quality_pill.rs` labs) — accepted deviation, note it.
- (P1) No sound-output bit-perfect/exclusive UI in bar popover? (`audio_output.rs` exists — verify `Bit-perfect` switch + device list parity at runtime.)
- (P1) No lyrics side panel (documented decision, now_playing.rs:14-20); lyrics only as now-playing tab. TidalFast has both panel + fullscreen (`lyrics.rs:91-364,366-785`).
- (P2) Cover tilt reduced to ≤6px parallax (documented, now_playing.rs:21-22) vs 5° perspective + glare (`cover_tilt.rs`).
- Queue panel, toasts, dialogs (Create/Edit/Delete/Duplicates/Folder — present `dialogs.rs:71-88,135-147`), shortcuts card, whats-new: largely present; **missing dialogs**: Collaborators, Embed, Artist bio reader, Blocked is a page not dialog (acceptable), plugin prompts (no plugin system — see #12).

Pages
- (P1) Album/playlist headers miss: quality badge (`collection.rs:805-872` → `quality_pill` reuse point: header meta), Download/Credits/Edit/Public-Private/Refresh buttons (`collection.rs:1202-1342`), stacked narrow hero <600px (`:597-712`), `header_fit` responsive rules (`:1953-2057`).
- (P1) Track-table parity: multi-disc `Volume N` headings, Added-by column, DJ columns, disabled-row 0.5 opacity, `#`-returns-to-list-order sort — spot-check `track_table.rs` vs `collection.rs:2189-3040` at runtime.
- (P1) Artist page: sticky header after 440px, backdrop triple-portrait, bio dialog, own-profile — verify presence in `artist.rs` (backdrop/sticky exist via `header_end`; bio dialog? — check).
- (P2) Search page pills miss Uploads filter (6 vs 7: `search.rs:56-95` vs `SearchFilter::ALL` 7).
- (P2) Settings/Collection/Feed/Explore details in §1 (#9-12).

States (hover/pressed/selected/disabled/playing/loading/empty/error/offline)
- Loading skeletons: present on most pages (playlist/album/home/collection/artist/feed ids verified). Missing: skeleton sweep animation parity (static blocks vs shimmer `skeleton.rs:37-72`) — P2.
- Offline: `offline_blank` per page + banner (`shell/offline.rs`, `mod.rs:1111`) — matches copy in complemento §5. P2: verify "Go online" action wiring everywhere.

## 3. Prioritized fix queue

P0 (breaks use)
1. Playlist/album track tables vs recs/credits placement (#1/#13) — `playlist.rs:345-371`, `album.rs:325-373`; add `Route::AlbumCredits`.
2. Shuffle/Repeat dead (`player_bar.rs:439-445,470-475`) — wire to `Player` shuffle/repeat or hide buttons.
3. Search dropdown: unreachable rows + Enter-ignores-selection (#6) — `top_bar.rs:306-366,593-643`.
4. Sidebar zero DnD (reorder / drop-into-playlist / folders) — `sidebar.rs` + `library.rs` (TidalFast `sidebar.rs:244-314,3500-3620`).
5. Max never plays (#4) — login-flow quality upgrade + `set_quality` audit (`login.rs:157-188`, `settings.rs:194-203`, `player.rs:2652-2662,3925-3931`).
6. Double-click search zooms window (#7) — `top_bar.rs:556-583` stop propagation.
7. Collection non-Tracks sections (#9) — runtime-check first (`collection.rs:398-447,659-770`).

P1 (wrong vs inventory)
8. No cover art in player bar (#3a) — `player_bar.rs:317-336`.
9. Volume: no mute/popup (#3b) — `player_bar.rs:723-798`.
10. Home/Feed horizontal scroll steals vertical wheel; no `<>` affordance (#2/#11) — `cards.rs:948-981`, reuse `explore.rs:133-212`.
11. Album/playlist header actions + quality badge gaps — `pages/header.rs`, `album.rs:202-228`, `playlist.rs:218-255`.
12. Settings tabs/filter + missing sections (Video quality, Storage, Updates, Advanced/proxy, client ids) (#12) — `pages/settings.rs`.
13. Account menu + Profile route; update badge/spinner; app menu — `top_bar.rs:777-849`, `router.rs`.
14. Sidebar sort parity (Recently added / Local custom order / Library order) (#10) — `library.rs:23-39`.
15. Window controls per-platform placement (#5) — `window.rs:59-74`, `mod.rs:1092-1110`.
16. Lyrics side panel / fullscreen parity (decision + gap note) — `now_playing.rs`.

P2 (polish)
17. TIDAL text vs logo mark (#8) — `sidebar.rs:257-291,864-908` (no trademarked assets).
18. Geist embed (#14) — `theme/mod.rs:85-94`, `assets/fonts/`.
19. Skeleton shimmer, search-field grow, login width/proxy, search Uploads pill, tooltips/shortcuts copy.
