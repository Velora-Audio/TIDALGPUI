# F3.5 Final Review — Lacunas de paridade (fresh reviewer, read-only, static)

Scope: `git diff 92635c5..HEAD` (~23 code commits). Read: plan `docs/superpowers/plans/2026-11-27-f3-5-lacunas.md`,
ledger F3.5 rows, all reports in `.superpowers/sdd/2026-11-27-f3-5-lacunas/`, audit `docs/reviews/paridade-f0-f4.md`,
inventory `docs/reference/inventario-egui/` (a-shell, b-paginas §6–8/§13, c-reproducao §14–15/menus/queue, complemento).
No builds run (orchestrator verified check.sh / nix build / smoke). All file:line below are `crates/app/src/`
unless prefixed (`engine/`, `tidal/`).

## Verdict per area

| Area | Verdict |
|---|---|
| Review Focus 1 (optimism + rollback + generation) | PASS |
| Review Focus 2 (one shared menu, correct conditions) | PASS with I2 (panel rows don't use it) |
| Review Focus 3 (shortcuts never steal typing) | PASS |
| Review Focus 4 (playlist create/delete/duplicate/save-queue) | PASS (order kept; completeness limited by I1) |
| Review Focus 5 (filtered/sorted views play displayed order, marker survives) | PASS |
| Inventory conformance (this phase's surfaces) | PASS with MINORs (all deviations below; T6 concern "More sem item menu" was fixed by T7b) |
| Threads / secrets / leftovers | PASS with notes (no raw user input in logs; one documented `allow(dead_code)`; 2 benign unguarded flows) |
| Sign-out path | FAIL (I3: selection leak) — favorites/playlists/queue/pins OK |

Focus evidence: F1 — `favorites.rs:154-161,231-290` (optimistic wish, per-item generation, superseded refusal silent,
era guard), `playlists.rs:779,1490-1561` (fetch_era, per-playlist ordered queue, stale-list refetch), tests
`like_refusal_rolls_back_and_toasts`, `late_response_does_not_undo_user_toggle`, `refused_add_rolls_back_and_toasts`.
F2 — `shell/track_menu.rs:115-154` (`entries` pure; PlayNext suppressed on playing track :117; queueable excludes
blocked/greyed :104,120; Remove only with `queue_row` :123; album hidden on own route :132-136; Credits only playing
:137; multi-artist submenu in `fill`); used by table, player bar (`player_bar.rs:380-382` + block offer) and
now-playing suggestions (`now_playing.rs:1196,1279-1286`). F3 — `shell/keys.rs:36,80-113`
(`Shell && !Input && !Dialog`; Ctrl+F/W/Q/L/H always but input context wins; TrackList context excludes filter field;
dialogs disable shell text shortcuts; Esc order card→lyrics-fs→window-fs→now-playing :204-219). F4 — shared
`playlists.rs` store (sidebar/page/collection/menus read through it), delete confirm, duplicate prompt, `playlist_tracks`
(`queue_panel.rs:983-992`) preserves order minus repeats. F5 — `play_view` (`track_table.rs:771-781`) plays displayed
order from clicked occurrence; marker by track id (`track_table.rs:604-611`); unavailable rows omitted
(`playing_row_survives_filter`).

## IMPORTANT (must fix before closing)

**I1 — Silent 100-track truncations at three sites (data loss / playback stops, success feedback).**
TidalFast pages full contexts (`LoadMore`, `fetch_all`-style); ours caps at 100 with no notice.
- (a) Save queue as playlist: `queue_panel.rs:981-992` saves `player.queue_view()`, which the engine caps at
`QUEUE_VIEW_LIMIT = 100` (`engine/src/player.rs:61`, `engine/src/queue.rs:1027-1055`). A 500-track context saves
current + queued + 100 Next up with a success toast. Why IMPORTANT: user data silently incomplete.
Fix: add a `Player` path returning uncapped next-up ids for save (on-demand engine query bypassing the panel limit)
and use it in `playlist_tracks`.
- (b) Play from card/cover/sidebar: `player.rs:2003-2030` (`play_first_page`, `FIRST_PAGE = 100`, `player.rs:118`)
plays only the first 100 with no feed (`feed` is only set by in-page `play_context_with`, `track_table.rs:811-824`).
Playback of a >100-track playlist/album silently ends at track 100. Why IMPORTANT: wrong behaviour vs TF full-context play.
Fix: after the first page, background-fetch remaining windows and `extend_context` (same pattern as `feed_late_windows`).
- (c) Queue whole context (Play next / Add to queue on album/playlist/mix/artist): `player.rs:2046-2081`
("Só a primeira página (100 faixas) entra") + toast "Added to queue". Why IMPORTANT: incomplete action reported as done.
Fix: loop `first_page` over offsets (or reuse the fetch_all pattern at `player.rs:2772-2796`) before enqueueing.

**I2 — Queue panel rows never call "Remove from queue" (no row menu at all).**
`shell/queue_panel.rs` has zero `TrackMenu`/`more_button`/`on_right_click` usage (grep confirms); removal works only
via the X buttons (`remove_queued`/`remove_from_queue`, `queue_panel.rs:333-340`). Inventory requires row `…` → item_menu
and the same context menu (`c-reproducao.md:71`, `queue.rs:1302-1361`). The builder already supports it
(`queue_row: Option<usize>`, `track_menu.rs:123,160-167`) but no caller passes `Some`. Why IMPORTANT: missing menu
surface vs inventory (= missing item). Fix: attach `track_menu::more_button` + `on_right_click` to panel rows with
`queue_row = Some(occurrence)` (manual rows) — same as tables do.

**I3 — Selection survives sign-out / account switch (cross-account pick leak).**
`track_table.rs:520-533` clears selection only on route change; `set_owned`/delete clear it, but `Pages::session_changed`
(`pages/store.rs:565-596`) purges pages without touching picks, and nothing observes session in `TrackTable`.
Result: account B signing in on the same route inherits account A's source positions — wrong rows highlighted, and the
picked menu / Delete act on the wrong list (Delete is mitigated by per-account `owns()`, but Play next/Add pick wrong
tracks). Precedent: F3 review treated an inter-account memory leak as IMPORTANT. Fix: clear `selection` when pages
purge on sign-out (e.g. reset in the `_pages` observer when `pages.page()` data is gone, or observe session).

## MINOR (carry-forwards / polish / author sign-off)

**M1 — Collection grids read up to 1000/kind with no virtualisation** (`pages/collection.rs:56-60` `GRID_CAP`,
`read_all` :229-245, era-guarded fetch :389-429, once per account). Large libraries render ~1000 cards + covers.
Fix (F6/perf): virtualise grids or paginate; keep the 1000 cap as a documented ceiling meanwhile.

**M2 — Delete on a partly loaded playlist may scan the server per track** (`playlists.rs:1600-1633`
`chosen_positions` fallback: one full `positions_of` scan *per distinct track*; each `positions_of`
(`tidal/src/playlist_edit.rs:199-228`) itself pages the whole playlist). Sequential and correct, but O(tracks × pages)
requests on a 5000-track list. Fix: disable multi-Delete (tooltip "loading full list…") until the page is complete,
keeping single-row remove on the fast path.

**M3 — No drag-and-drop anywhere (sidebar rows, picked rows).**
Consequences, all disclosed in T7/T8 reports: no "Local custom order" sort, can't drop songs into a playlist/folder,
can't reorder sidebar. Side-effect condition bug: "Sort by recently played" is offered while the custom order it
belongs to doesn't exist (inventory ties it there). Fix: hide that sort entry until custom order exists (one-liner);
DnD itself is a design carry-forward.

**M4 — Artist item menu missing Bio and Credits→artist** (`shell/item_menu.rs:271-280` vs inventory
`c-reproducao.md:131`: artist menu = Bio, Go to artist radio (if `station_uri`), Block/Unblock, Credits → Open(Artist),
Follow/Unfollow, …). Both targets exist as pages. Fix: add `Bio` (opens artist About) and `Credits` rows.

**M5 — Album/Added/AddedBy sorts unreachable; `#` nuance.**
`SortColumn::Album` exists in data (`track_table.rs:175-182,241`) but no column header renders it; TF sorts
Title/Artist/Album/AddedBy/Added/Index/Duration (inventory `b-paginas.md:193-196`); TF `#` first-click reverses while
ours (`next_sort`, :198-202) always starts Asc. Fix: add the Album header (playlist/mix/search contexts); Added/AddedBy
need DTO dates — carry-forward.

**M6 — Sticky bar visuals/trigger/coverage** (`pages/header.rs:42,45,62-64`: `STICKY_AFTER = 416` const, 64 high, no
cover/byline/blurred wash/fade by design note; radio + artist pages have no bar — T8 concern, inventory artist trigger
is 440). Fix: measure the actions row bottom instead of the 416 const; reuse the builder for radio/artist.

**M7 — Invented UI copy needs author sign-off (no inventory strings):** "Added to queue" / "Link copied"
(track menu), "Added to {name}", "Removed from playlist", "Playlist created/updated/deleted",
"Playlist is now public/private", "Folder created/renamed", "Playlist moved", "Couldn't …" errors
(`playlists.rs:508-1031`), "Queue YYYY-MM-DD" (`queue_panel.rs:994-1014`), "Removed N tracks from playlist" (T8).
Behaviour is right; strings are new. Fix: author confirms or replaces.

**M8 — Ghost buttons instead of 160×48 pills / 80×48 captioned buttons** (`pages/header.rs:7-9`, intentional,
kit component). Visual parity carry-forward with F7/theme work.

**M9 — Lyrics fullscreen unscaled; no emulated fallback** (T8 concern; inventory scales font to `width*5.4%`
clamped 28–42, follower uses fixed `LYRIC_ROW_HEIGHT`; `toggle_fullscreen` is a no-op where GPUI has no real
fullscreen). Fix: scale lyric text in lyrics-fullscreen; document fallback.

**M10 — Move to folder only for own playlists.** Inventory allows it for "library playlists"
(`c-reproducao.md:126`); followed (foreign) playlists get no folder entry (T7b concern #6). Fix: confirm with author
whether followed playlists should be movable; else note as intentional.

**M11 — Now-playing current-track header still has no `…`** (T4 concern #3 still open; only suggested rows got the
shared menu). Player-bar `…` covers the playing track, so all actions are reachable. Fix: add one `more_button` call.

**M12 — Leftovers / test gaps (not behaviour):** `Toast::action` unused with `#[allow(dead_code)]` (`toast.rs:98`)
— documented for future Undo/Open, keep or remove the allow when wired; cover upload has no app E2E test (no file
picker in harness — `dialogs.rs:473-498`); `item_menu.rs:405-425` `read_tracks` and `queue_context` have no generation
guard — benign (fresh per-menu entity; additive enqueue), recorded as accepted.

## Threads, secrets, leftovers — verdict

- No user input logged raw: all `log::` sites use fixed PT strings (`playlists.rs:918,938,1220,1410-1414`,
`player.rs:1647,1978,2491,2543,2783,2841`, `favorites.rs:225,245-249`); `ApiError` Display carries status/substatus only
(pinned F1/F2). Playlist titles / filter text / search queries never appear in logs. PASS.
- `allow(dead_code)`: only one added in F3.5 (`toast.rs:98`, documented intentional); the rest pre-date it
(`blocks.rs`, `player.rs` F7 hooks, `tokens.rs`, `account_cache.rs`). No stale F3.5 allow. PASS with M12 note.
- Generation guards on every new async flow: favorites clicks+era, playlists era/fetch_era, collection grids era,
player generation/page_play, session vault era, dialogs opening counter — all present; the two exceptions are benign
(M12). PASS.
- No GPUI state touched off-thread: background work is `runtime::spawn`/`spawn_blocking` over plain data applied via
`cx.update`/`cx.spawn`; `session.rs:727` `tokio::spawn` touches only store/lock/generation. PASS.

## Known risks — rulings

| Risk | Verdict + one-line fix |
|---|---|
| 3× "first 100 tracks" caps | INCONSISTENT with TidalFast (TF pages full lists) and SILENT → I1 (IMPORTANT): (a) uncapped ids for save, (b) background-extend after card play, (c) loop offsets for context queueing |
| Collection grids ≤1000/kind, no virtualisation | ACCEPTABLE for F3.5 (once-per-account, capped, era-guarded) → M1 (virtualise later) |
| Queue panel rows don't call "Remove from queue" | GAP (X buttons work; menu surface missing) → I2 (wire builder with `queue_row=Some`) |
| No drag-and-drop (sidebar, picked rows) | GAP, disclosed → M3 (hide orphan sort entry now; DnD later) |
| Delete on partly loaded playlist scans per track | REAL but narrow → M2 (gate multi-Delete on full load) |
| Sign-out path | Favorites ✓ (`favorites.rs:292-308` clears + era bump), playlists store ✓ (`playlists.rs:1429-1464` clears + era + Reset), queue session ✓ purged, history ✓ cleared, pins/sorts ✓ per-account (`settings.rs:139,329-344` `library: BTreeMap<account, LibraryPrefs>`) — EXCEPT selection → I3 |

## Parity re-score — the 18 gaps of `docs/reviews/paridade-f0-f4.md`

| # | Gap | Before → After | Note |
|---|---|---|---|
| 1 | Toast/notice host | missing → **closed** | stacked, 5.5 s/8 s, hover-freeze, ×n, max 3 (`toast.rs`) |
| 2 | Favourites mutation + optimistic UI | missing → **partial** | like/follow/own-playlist hearts work; foreign playlist/mix state made outside the app invisible; unlike doesn't remove Liked/Collection rows (T3 concerns #2–3) |
| 3 | Row context menu | missing → **closed** | shared builder, right-click + `…`, all listed items; panel rows excepted (I2) |
| 4 | Playlist write API + Add-to-playlist picker | missing → **closed** | ETag flow, search/recent/new, duplicate prompt, remove-occurrence |
| 5 | Page header actions | missing → **closed** | Play/Shuffle/heart/Share/More/Refresh/artist row; Share = copy-link only (embed/invite need dialogs) |
| 6 | Playlist dialogs | missing → **closed** | create/edit/delete/duplicate/folder + save queue/radio |
| 7 | Global shortcuts + card | missing → **closed** | full map incl. B, list keys, card; exclusions are F7 (Ctrl+,) |
| 8 | Table selection | missing → **partial** | click/Shift/Ctrl/Ctrl+A/Delete/picked-menu/arrows done; no Ctrl+C/X/V, no drag, Shift replaces (no union), no Remove-from-Collection for followed |
| 9 | Dynamic window title | partial → **closed** | `window::title_for`, both windows |
| 10 | Sidebar | partial → **partial** | create/sort/folders/pin/hover-play/right-click done; no DnD/custom-order; flyout lacks Videos/Purchases/SaveLater/Downloaded |
| 11 | Collection | partial → **partial** | Mixes & Radio, per-section persisted sort, filters, empty states done; layout deviations + 1000-cap non-virtualised + reload-to-refresh likes |
| 12 | Filter + column sort + multi-disc | missing → **partial** | exact placeholders, Title/Artist/Duration/#, Volume headings, view-play done; no Album/Added/AddedBy headers; loaded-rows-only; late windows off for views |
| 13 | Profile menu/page + user_names | missing → **open** | out of phase (endpoints unverified) |
| 14 | Sticky bar | missing → **partial** | album/playlist/mix/Liked done; no radio/artist; const trigger; 64 h, no cover/fade |
| 15 | Full-screen Now Playing / Lyrics + Esc | missing → **closed** | real window fullscreen + lyrics fullscreen + ordered Esc; font-scale/fallback noted (M9) |
| 16 | Artist/Album extra sections | partial → **open** | Playlists/Credits sections, Other versions — not in phase (artist menu Bio/Credits rows: M4) |
| 17 | Blocked list UI + Block item | partial → **partial** | Block/Unblock items in bar + artist menu; list UI = F7 |
| 18 | bidi/RTL, colour emoji | missing → **open** | needs GPUI text-system spike |

Closed 8 (1, 3, 4, 5, 6, 7, 9, 15) · partial 7 (2, 8, 10, 11, 12, 14, 17) · open 3 (13, 16, 18).

## Findings index

IMPORTANT: I1 (100-track caps — save-queue / card-play / context-queue), I2 (queue panel has no row menu),
I3 (selection leak across sign-out). MINOR: M1–M12 as listed above.

F3.5 precisa de correções: I1, I2, I3
