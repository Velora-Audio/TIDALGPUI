# TidalFast egui inventory — slice A: shell (mod/widgets/titlebar/topbar/sidebar/cursor/skeleton/keys)

Project root: `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast`. All facts from the eight slice files; `src/app.rs` consulted only for action/visibility meaning. Luna/plugin/theme look code is out of scope and noted as themed overrides only.

---

## 1. Global window shell (`src/ui/mod.rs::show`)

- Order drawn: `keys::handle` → page backdrop → top `context-menu-line` strip → `titlebar::show` → signed-out branch (`login`, `update`, `toasts`, `window_controls`, `window_resize`) else main branch (`titlebar_drag` strip, `player_bar`, now-playing slide/backdrop, `sidebar`, lyrics panel, central page, `queue::floating_panel`, plugin slots, `dialogs`, `update`, `cancel_drag_on_escape`, `drag_ghost`, `toasts`, `window_controls`, `window_resize`, `cursor::apply`) — `src/ui/mod.rs:98-272`.
- Top strip: `egui::Panel::top("context-menu-line")`, `exact_size(plugin_dom::context_menu_line())`, `resizable(false)`, `show_separator_line(false)`, `Frame::NONE`, always present so panel ids below do not shift — `src/ui/mod.rs:114-119`.
- Signed-in gate: `signed_in = is_connected && user.is_some()`; `connecting = Connecting|Starting || (connected && user.is_none())`; if `!signed_in` show login + return — `src/ui/mod.rs:108-128`.
- Titlebar drag strip when system bar spans window: rect = full width × `theme::top_bar_height()+theme::titlebar_inset()` at window top — `src/ui/mod.rs:130-144`.
- Now-playing slide: `slide = now_playing::slide`; if `>=1.0` draw `now_playing::backdrop` only; if `>0` draw `backdrop_in` translated by `(1-slide)*height`, plus `now_playing_sliding` layer above page but under queue — `src/ui/mod.rs:148-167,313-340`.
- Floating player bar: if `page_runs_under || glass_filters_page`, `keep_room` then `show_over_page` after page; else `show` before page — `src/ui/mod.rs:172-180,196-200,247-251`.
- Content row shift under OS bar: `row_shift(ctx)`; `moved_row` child with clip `Rect(min.x, above_bar.top)` — `src/ui/mod.rs:187-216,1158-1164`.
- Central page: `CentralPanel` with `palette.window` fill; item_spacing `8,6`; scroll fade strength `0`; vertical `ScrollArea id ("page", page.encode())`, `auto_shrink false,false`; inner `Frame` margins `left/right PAGE_PADDING(24), top 4, bottom 48` — `src/ui/mod.rs:755-762,819-824,851-892`.
- Page max widths: feed `FEED_MAX_WIDTH 1500`, album/playlist `PAGE_MAX_WIDTH 1472` with 48pt side gutters, centred — `src/ui/widgets.rs:5370-5417`.
- Side panel fitting: `SIDEBAR_MIN_WIDTH 210.0` (`mod.rs:372`), sidebar range `210..=600`, lyrics `SIDE_PANEL_MIN_WIDTH`; `yielding_panel` clamps `chosen` to `min..max`, `max=min(max,room)`; window min width raised via `ViewportCommand::MinInnerSize` — `src/ui/mod.rs:344-356,396-464,1162-1197`.
- Header shadow once scrolled: `scrolled>0.5`, rect `page.top × 14pt`, gradient black alpha `110*dark else 36`, animated by `motion::tidal::HEADER` — `src/ui/mod.rs:1060-1081`.
- Backdrop scrolls with page via `scroll_backdrop` transform `-offset`, clipped to page — `src/ui/mod.rs:1035-1058`.

## 2. Toast stack (`src/ui/mod.rs:1474-1704`)

- Layout: centred on screen, newest lowest; `TOAST_GAP 8.0` (`mod.rs:1520`), sizes measured with `medium(13.5)` text wrap 340, count `semibold(12)`, action `semibold(13.5)` accent; card `MARGIN_X 16, MARGIN_Y 11`, `ICON 16, SPACE 8` — `src/ui/mod.rs:1552-1605`.
- Card: `CornerRadius 16`, fill `palette.overlay`, stroke `1.0 palette.outline Inside`, shadow `offset [0,4] blur 16 palette.shadow`; icon `CircleCheck/accent` (Info) or `CircleAlert/danger` (Error); count text `×{count} palette.dim`; action link `palette.accent` — `src/ui/mod.rs:1640-1688`.
- Behaviour: hover freezes clock (`hover_since`, wake 60s); click action runs `Action` and removes toast — `src/ui/mod.rs:1695-1703`.
- Motion: life Info `5500ms`, Error `8000ms` (`mod.rs:1476-1481`); fade in `TOAST_IN 0.18s` + slide 12pt, fade out `motion::tidal::TOAST`; reduced-motion = binary show/hide, no slide — `src/ui/mod.rs:1483-1523`.
- Visibility: only if `!app.toasts.is_empty()`; bottom offset = `player_bar::reserved_height+16` in main view, `20.0` on login — `src/ui/mod.rs:124,268,1541-1543`.

## 3. Window caption controls (`src/ui/mod.rs:1241-1400`)

- Visibility: `windows_chrome_visible = on_windows && !fullscreen` (`mod.rs:1148-1150`); `visible_here = custom_titlebar && !fullscreen` (`mod.rs:1166-1169`); titlebar present ⇒ controls live there, else reserved in topbar/queue/lyrics (`controls_reservation`, `mod.rs:1171-1239`).
- Windows group: 3 × `46.0pt` wide (`CAPTION_BUTTON_WIDTH`, `mod.rs:1130`), height `titlebar::HEIGHT 28` (`mod.rs:1134`); icons `Minus / Copy-or-Square / X` at `12pt palette.secondary`; tooltips `"Minimize"`, `"Maximize"/"Restore"` (maximized state), `"Close"` — `src/ui/mod.rs:1260-1369`.
- Linux group: left+right groups, `margin 14, top 14, spacing 8`; buttons `28pt` circle radius `14`, fill `surface_hover`, glyph `16pt palette.text` from SVG or `Minus/Square/Copy/X` — `src/ui/mod.rs:1251-1357`.
- Hover/press (Windows only): Min/Max `white 55 → white 32`; Close `rgb(232,17,35) → rgb(174,13,26)` — `src/ui/mod.rs:1380-1400`.
- Click: sends `Minimized(true) / Maximized(!maximized) / Close` viewport commands — `src/ui/mod.rs:1369-1371`.
- Narrow-window rule: if `topbar_width < 510+controls`, controls push topbar down by `WINDOWS_WINDOW_CONTROLS_HEIGHT (36+5 Linux, 28 Win)` instead of inline — `src/ui/mod.rs:1136-1139,1185-1197,1825-1849`.

## 4. Window drag + resize (`src/ui/mod.rs:1083-1463`)

- `titlebar_drag(rect)`: skipped when fullscreen or native bar; `Sense::click_and_drag`; double-click toggles `Maximized(!maximized)` (custom bar only); drag-start or macOS primary-press sends `StartDrag`; cursor forced arrow via `cursor::keep_arrow` — `src/ui/mod.rs:1085-1112`.
- Resize: enabled only `custom_titlebar && !fullscreen && !maximized` (`mod.rs:1426-1428`); border `5.0pt`, corner `10.0pt` (`mod.rs:1120-1123`); 8 directions with `ResizeNwSe/NeSw/Horizontal/Vertical` cursors; press sends `BeginResize(dir)` — `src/ui/mod.rs:1402-1463`.
- Spans-window rule: `on_macos || custom_titlebar` (`mod.rs:1116-1118`).

## 5. Custom titlebar + app menu (`src/ui/titlebar.rs:1-204`)

- Strip: `Panel::top("title-bar")`, `exact_size HEIGHT 28.0` (`titlebar.rs:17`), no separator; fill transparent when now-playing open else `palette.window`; hidden on Linux, in fullscreen, or when Luna hides `BAR` — `src/ui/titlebar.rs:22-48`.
- Layout left→right, spacing `4`, left pad `6`: 28×28 menu button (`MENU_BUTTON`, `titlebar.rs:20`) + app name — `src/ui/titlebar.rs:57-63,98`.
- Menu button: 3 lines `12pt` wide at `dy -4/0/+4`, stroke `1.2`; hover/open fill `rect.shrink(2) r4 surface_hover`; glyph `secondary → text` on hover; tooltip/access `"Menu"` — `src/ui/titlebar.rs:95-124`.
- Name: text `super::plugin_dom::text(key,"Tidalfast")`, font `semibold(12)`, colour `palette.secondary` — `src/ui/titlebar.rs:65-70`.
- Menu popup: `menu_frame`, align `BOTTOM_START`, fixed `232` wide — `src/ui/titlebar.rs:125-131`.
- Content strings/actions: `File > New playlist (Dialog::CreatePlaylist) | Settings (Open Settings) | Sign out (SignOut) | Quit (Quit)`; `View > Home | Search (FocusSearch) | Play queue (ToggleQueuePanel) | Toggle sidebar (ToggleSidebar) | Full screen (ToggleWindowFullscreen)`; `Playback > Play/Pause (TogglePlay) | Next | Previous | Shuffle (ToggleShuffle) | Repeat (CycleRepeat)`; `Help > Keyboard shortcuts (Dialog::Shortcuts) | Check for updates (CheckForUpdates)`; separator; `Plugins (Open Plugins)` only if `luna_enabled` — `src/ui/titlebar.rs:136-204`.
- Menu rows `42pt` high (see §8); submenus `220` wide — `src/ui/titlebar.rs:143-199`.

## 6. Top header bar (`src/ui/topbar.rs:176-566`)

- Box: `56pt` tall header; code adds `4pt` top pad + `window_controls.topbar_top`; content height `theme::top_bar_height()+inset`; empty area drags window when custom bar without titlebar (`titlebar_drag` over `width × content+top`) — `src/ui/topbar.rs:182-216`.
- Inner margins: left pad `HEADER_LEFT 16`, right `HEADER_RIGHT 12`, gap after avatar `HEADER_GAP 16`, item spacing `ITEM_SPACING 8` — `src/ui/topbar.rs:37-51`.
- Left→right: `NAV_ARROWS` (70×36 pill, see §7) → plugin slots → right-to-left block: avatar, search, badges, spinner, offline — `src/ui/topbar.rs:301-566`.
- Search sizing: ideal `SEARCH_IDEAL/MAX 280`, focus growth `+120 → 400` animated `SEARCH_GROW_SECONDS 0.1` (`topbar.rs:17,34-36,389-398`); floor `SEARCH_FLOOR 130`, absolute min `SEARCH_MIN 80` (`topbar.rs:42-45`); badges collapse to icon chips `27pt` (`BADGE_CHIP = 15+12`, `topbar.rs:67`) before field shrinks; `least_width` reserves lead + 80 + right controls + spinner + 2 chips — `src/ui/topbar.rs:77-116`.
- Offline dot: `ICON_BUTTON_SIZE 31 (19+12)` circle r`14.5`; dark fills `rgb(28,92,178)→hover(38,110,205)`; light `rgb(41,121,255)→(66,133,244)`; glyph `WifiOff 19 white`; tooltips `"Offline mode is on. Turn it off in Settings or with Go online."` vs `"Tidalfast is offline. Reconnecting automatically when connection returns."`; shown iff `!network_reachable` — `src/ui/topbar.rs:364-369,497-532`.
- Busy spinner: `15pt palette.secondary`, only after threshold; hints `"Updating My Collection…"`, `"Checking for updates…"`, `"Waiting for TIDAL…"` — `src/ui/topbar.rs:361,537-544`.
- Update badge: `badge()` pill height `text+12`, radius `14`, fill `accent*0.16`, icon `Info 13 accent` at left+14, label `medium(12.5) accent` at left+24, padding `32`; labels `"Update ready"`, `"Downloading update…"`, `"Update to {version}"`; tooltip `"Version {version} is available."`; click ⇒ `Action::ShowUpdate` — `src/ui/topbar.rs:27-30,130-174,344-358,546-564`.
- Avatar: `AVATAR_SIZE 32` circle; image `pick_image(user.images, art_px(32))` else initial letter `bold(13)` on `surface_active`; hover white `25` wash; tooltip = display name; click opens account menu `BOTTOM_END gap 10` — `src/ui/topbar.rs:791-870`.
- Search behaviour: typing (or emptying) sets `dropdown=true`, `typed_at`, clears highlight on selection; `Enter` (when not `enter_taken`) ⇒ `Action::Search(query)`; `Escape` surrenders focus — `src/ui/topbar.rs:464-484`.
- Keys: `Ctrl/Cmd+F` or `/` focuses (`FocusSearch`); arrows/space suppressed while `text_edit_focused` — `src/ui/keys.rs:53,91-110`.

## 7. Back/forward pill (`src/ui/topbar.rs:687-788`)

- Chip: `2+34*n × 36`, radius `18`, fill `frosted_chip`; hidden plugin rows (`Gone`) take no room, `Invisible` keep room — `src/ui/topbar.rs:699-712`.
- Buttons: `32pt` circles at `left+2+34*slot, top+2`;Sense click if enabled else hover; tooltips `"Back"`/`"Forward"`; disabled chevron `text*0.15`, else `text`; hover white `20` wash animated `motion::tidal::HOVER`; click ⇒ `Action::Back/Forward`; mouse buttons Extra1/Extra2 also navigate (`keys.rs:139-151`) — `src/ui/topbar.rs:715-788`.
- Motion: `background-color .2s, color .2s` — `src/ui/topbar.rs:750`.

## 8. Account menu (`src/ui/topbar.rs:882-956`)

- Popup width `232`, rows `42` apart, spacing `0`; strings: `"Profile"` ⇒ `Open(Profile(id))` (if user id), `"My Activity"` ⇒ `Open(MyActivity)`, `"Manage subscription"` ⇒ `OpenUrl(ACCOUNT_URL https://account.tidal.com)`, `"Settings"` ⇒ `Open(Settings)`, `Help > Check for updates | Keyboard shortcuts | Get Support (https://tidal.com/help)`, `Legal > Terms and Conditions (…/terms) | Privacy Notice (…/privacy) | Marketplace Terms and Conditions (…/terms-marketplace)`, red `"Log out"` (`LOG_OUT_COLOR rgb(255,66,66)`, `topbar.rs:60`) ⇒ `SignOut`, cyan `"Luna Settings"` (`rgb(51,255,238)`, `topbar.rs:61`) ⇒ `Open(Plugins)` iff `luna_enabled` — `src/ui/topbar.rs:54-61,882-956`.

## 9. Theme header tab (`src/ui/topbar.rs:568-658`)

- Used only when no window controls/drag (`topbar_width==0`, `inset==0`, no custom-bar gap) and theme provides `HeaderTab`; margin animated `0.4s`, opacity `0.3s`; rect = `tab.rect(page, content=top_bar_height)` clipped to page; painted `Middle` order under menus; inner `bar_contents` with opacity; disabled when `<0.05` — `src/ui/topbar.rs:568-658`.

## 10. Sidebar full panel (`src/ui/sidebar.rs:1150-1268,2479-3074`)

- Panel: `Panel::left("sidebar")`, resizable, `default sidebar_width`, range `yielding_panel(210..=600 vs topbar least + lyrics)`, no separator; margins `left/right 0, top titlebar_inset+linux_controls+padded, bottom 8 (0 with expanded art)`; divider `1pt palette.hairline` at right edge — `src/ui/sidebar.rs:1183-1229,1087-1127`.
- Collapse: animated `motion::tidal::SIDEBAR`; `collapse>=0.5` shows rail (§11) else contents; width `full+(72-full)*collapse` — `src/ui/sidebar.rs:825-884,1162-1172`.
- Head: `58pt` row; logo `24pt palette.text` at `left+36,top+30`; collapse hit `28pt` at `right-34,top+16`; icon `ArrowLeftToLine 16`; tooltip `"Hide sidebar (Ctrl+B)/(Cmd+B)"` (platform); click ⇒ `ToggleSidebar` — `src/ui/sidebar.rs:2485-2510`.
- Navigation (fixed, `40pt` rows): `"Music"` (`Music`, `Home`), `"Explore"` (`Globe`, explore page), `"Feed"` (`Bell` + counter), `"Upload"` (`ArrowUp`, hidden if `hide_uploads_tab`), `"Collection"` (`Collection` + chevron, or 9 inline rows if `collection_in_sidebar`) — `src/ui/sidebar.rs:2182-2348,2461-2475`.
- Nav row: full width ×40, pill `left+16..right-16` radius `12`; icon box `18pt` at left+20, label `semibold(14)` at left+40, chevron `16` at right-16; hover/selected blend `motion::tidal::HOVER` (`background-color .2s, color .2s`); idle ink `secondary` (themed: `text*0.55`); fills `nav_hover/nav_selected` (themed: TIDAL tokens) — `src/ui/sidebar.rs:1657-1801,1791-1801,2350-2357`.
- Collection inline mode: heading `"Collection"` `medium(14) tertiary` at `left+18,top+35` in `54pt` box; 9 rows order Mixes&Radio, Playlists, Albums, Tracks, Videos, Profiles, Purchases, Save for Later, Downloaded last — `src/ui/sidebar.rs:2215-2283,1984-2010`.
- List header `"All playlists"`: `54pt` box; title `medium(14) tertiary` at left+18; create `24pt` at left+192 tooltip `"Create a playlist"` ⇒ popup `"Playlist"(NotePlus)/"Folder"(FolderPlus)` ⇒ `Dialog::CreatePlaylist/FolderName`; sort `24pt` at left+220 tooltip `"Sort playlists"` ⇒ sort menu (Library order, Recently played, Name, Recently added, Local custom order, TIDAL order; unsupported shelves/missing order hidden) — `src/ui/sidebar.rs:2372-2456,506-554`.
- Rows area: `ScrollArea("sidebar-list")`; loading ⇒ `skeleton::list_rows(8, 52, 36)`; error ⇒ `error_row`; empty ⇒ `"Nothing here yet."` (no filter) / `"No matches."` (filter) `subtle` +12 pad — `src/ui/sidebar.rs:2689-2722`.
- Library row (list): `52pt` high (`DEFAULT_ROW_HEIGHT`, `sidebar.rs:12`), inset `10` sides; cover `36pt` (`ROW_ART`, `sidebar.rs:3102`) at left+8+indent, radius `2` (artist `18`); texts: title `semibold(14)` / subtitle `regular(12)` at `center∓8/+10`; indent `14/depth`; hover/selected fill radius `12`; drop target outline `accent 1.5 + fill 18%`; undroppable dragged dim `panel*0.5`; playing name `playing_name/accent`, icon `Volume2 16` at right-16; pinned `Pin 13 secondary` — `src/ui/sidebar.rs:2767-3038`.
- Folder row: plate `36pt` radius `2` fill `#1c1c1c` (dark) + ink white35; glyph `Folder 32` collapsed / `ChevronDown 16` open; subtitle `"{count} item(s)"`; click toggles `ToggleFolder`; playlist drop on folder ⇒ `MoveToFolder` — `src/ui/sidebar.rs:376-447,3081-3100,312-325,249-256`.
- Cover hover play: dark veil `black 204`, glyph `PlayFilled/PauseFilled 12-26` (34% width), accent on hover; click plays (`PlayContext` or `TogglePlay` if current); double-click row (non-folder, grid off) also plays — `src/ui/sidebar.rs:78-149,2997-3000,334-345`.
- Reorder: drag `DragEntry` threshold; line `2pt accent` at slot; animate neighbours `±4pt 0.12s`; drop ⇒ `ArrangeLibrary` (pins/order) or `MoveToFolder` — `src/ui/sidebar.rs:262-271,2811-2824,3050-3068,3500-3620`.
- Drop songs: Liked/playlist accept (`liked || editable && addable`); tracks ⇒ `SetSavedMany/AddToPlaylist`; contexts (album/playlist only) ⇒ `SetSavedMany/AddContextToPlaylist`; hover prepares tint `PrepareTint` — `src/ui/sidebar.rs:244-246,272-314,257-261`.
- Context menus: owned playlist ⇒ `context_menu_items + Pin/Unpin + Sort by recently played` (custom order); folder ⇒ `Rename/Delete folder`; Liked ⇒ `Play now + Pin/Unpin` — `src/ui/sidebar.rs:3383-3498`.
- Expanded art (bottom): side `min(width, 45% height) max 80`; gap `10`; radius `8`, shadow blur `28` (black120 dark/40 light); click ⇒ `Open(Album)`; chevron `20pt` collapse `surface*0.9` ⇒ `art_expanded=false`; grid mode paints mask gradient `transparent→panel 64pt` — `src/ui/sidebar.rs:1270-1342,3076`.

## 11. Collapsed rail (`src/ui/sidebar.rs:630-806`)

- Width `RAIL_WIDTH 72`, buttons `40×40` (`RAIL_BUTTON_WIDTH`), playlist boxes `52²` (`RAIL_ROW_BOX`) at 10 from edge; head `58`: logo `24` → hover `ArrowRightToLine 20`; tooltip `"Show sidebar (Ctrl+B)/(Cmd+B)"` ⇒ `ToggleSidebar` — `src/ui/sidebar.rs:13-17,630-672`.
- Buttons: Music, Explore, Feed(+dot), Upload, Collection(flyout); selected/hover fill radius `12`; playlist cover `36` radius `2` in `52` box radius `12`; playing veil black150 + `Volume2 16 playing_name`; tooltip = name; skeleton `8 rows` when loading — `src/ui/sidebar.rs:673-805`.
- Feed dot: `6pt` circle, `9pt` from top/right, fill `204,0,35`; no number — `src/ui/sidebar.rs:1607-1616`.

## 12. Collection flyout + Feed counter

- Flyout: opens while row/flyout hovered/focused (`expand 4`); `Foreground` area at `anchor_x=row.right-12`; frame `menu_frame`; rows `190×40`; icon `16` at left+20, label `semibold(14)` at left+40; hover white26 `0.2s`; click row ⇒ `Open(page)`, click Collection ⇒ `Open(LikedSongs)`; 9 items as §10 — `src/ui/sidebar.rs:2061-2169`.
- Feed counter (full): pill `h18 w=max(18,text+8)`, `8` from row right, centred; radius `9`, fill `FEED_COUNTER_FILL rgb(204,0,35)` (`sidebar.rs:1555`), number `regular(12) white`; hidden at 0 — `src/ui/sidebar.rs:1521-1603`.

## 13. Popup menu primitives (`src/ui/widgets.rs:814-1284`)

- Frame: fill `menu_bg`, border `menu_border`, radius `12`, inset `4` (`MENU_INSET`), shadow `0,4,20 black77`; light theme keeps own surface — `src/ui/widgets.rs:1196-1239`.
- Row: `MENU_ITEM_HEIGHT 42` (`widgets.rs:1284`); width = widest row clamped `192..312` (`MENU_MIN_CONTENT/MAX`, `widgets.rs:1254-1257`), never wider than screen; label `semibold(12)` 12 from left/right, 1-line ellipsis; hover/highlight fill `action_hover` (themed white38 else `menu_hover`) radius `9`; disabled `dim`; tint (Log out red) supported — `src/ui/widgets.rs:845-958`.
- Icon row (create): need `+44+12`; icon `16` at left+24 centre, label at left+44 — `src/ui/widgets.rs:979-1039`.
- Submenu row: `need+22`; chevron `16→12pt` `8` from end, grey `menu_chevron`; hover/open paints `menu_hover`; keyboard Space/Enter opens, Space toggles (`widgets.rs:8264-8385`) — `src/ui/widgets.rs:1072-1185`.
- Separator: row `9pt`, line `1pt menu_separator` inset `6` — `src/ui/widgets.rs:1187-1194`.
- Choice row: same + accent `Check 16` at right-16 when selected — `src/ui/widgets.rs:962-975`.
- Behaviour: click closes (`ui.close()`), submenu-with-field uses `CloseOnClickOutside`; `menu_id(salt,key)` dedups per card; focus ring + autoscroll rows — `src/ui/widgets.rs:1042-1070,2405-2417`.
- Playlist picker: width `SUBMENU_WIDTH`, filter `search_field_as(CHOOSER_SEARCH)` hint `"Filter playlists"`, list max `320`; Up/Down move, Enter adds ⇒ `AddToPlaylist`; empty ⇒ `"No editable playlists"` / `"No matching playlists"` — `src/ui/widgets.rs:1313-1446`.

## 14. Track rows (`src/ui/widgets.rs:1453-2400,2597-2900,3107-3900`)

- Heights: TIDAL `48` (artist Top Tracks `54` via `with_row_height`); compact/queue `theme::COMPACT_ROW_HEIGHT`; classic `theme::ROW_HEIGHT` — `src/ui/widgets.rs:1696-1713`.
- Columns wide (`>800`): `# 42`, cover cell `54`, title/artist/album computed (`title=artist+58`, album `0.7-0.9×artist`, mins `150/120/110`), `Added by 130 (>920)`, `Date added 12.5% (>760)`, `time 77 (104+DJs)`, actions `100 (130 no-#)`; narrow `<800`: artist beside title, no time/buttons; `<600`: title only; Top Tracks thirds; BPM `102`+KEY `34` via `with_dj_columns` — `src/ui/widgets.rs:2625-2630,2688-2783,2647-2677`.
- Header: `36pt`, headings `semibold(12)` capitals `text*0.6` (`TITLE/#`, `ARTIST`, `ALBUM`, `ADDED BY`, `DATE ADDED`, `TIME`, `BPM`, `KEY`); active accent + triangle; click ⇒ sort; tooltips `"Sort by {column}"`, `"Sort by playlist order"`, `"Sort by duration"` — `src/ui/widgets.rs:2822-3105`.
- TIDAL cells: hover/picked fill white `26/38` radius `5`; `#` → hover play `16`/spinner/`AudioLines` accent/number `medium(14) dim (accent if current)`; cover `42` radius `2` + veil `black140` on hover/playing; title `semibold(14)` (accent if current), artist/album `14`, added `date`, time `14`; buttons `3×24` (`Ellipsis`, `RowAdd 24`, `Heart`) white60, appear on hover/menu-open/focus; tooltips `"More"`, `"Add to playlist"`, `"Add/Remove from My Collection"` — `src/ui/widgets.rs:3337-3899`.
- Classic (queue/compact): number/play `44/32`, cover `44/36`, heart `36`, duration `44/56`, more `36`; picked fill `secondary 20/30% r6`, hover `surface_hover 70% r6`; pending spinner; cover carries play when no `#` — `src/ui/widgets.rs:1961-2339`.
- States: disabled (`!row_playable`, content-filtered, offline-not-kept) ⇒ whole row `opacity 0.5` (`DISABLED_ROW_OPACITY`, `widgets.rs:1476`), no hover; current ⇒ accent title/number; playing ⇒ pause glyph/`AudioLines`; picked ⇒ selection action — `src/ui/widgets.rs:1455-1477,1783-1788,1859-1888`.
- Interactions: single body click = focus + `RowPick Only/Toggle/Range` (Cmd/Ctrl/Shift); control click or double-click/accessible click ⇒ `PlayFromRow{context,uri,index}`; `TogglePlay` if current; drag after threshold carries `DragTrack{items,from,source_playlist}`; right-click ⇒ `item_menu` or `picked_menu` (multi) — `src/ui/widgets.rs:1741-1777,1890-1956`.
- Scroll: `scroll_during_drag` edge `48pt`, `900pt/s`, only when enabled+focused+primary-down over list — `src/ui/widgets.rs:2343-2370`; `load_more_when_near_end` within `900pt` ⇒ `LoadMore(page)` — `src/ui/widgets.rs:802-811`.

## 15. Cards & shelves (`src/ui/widgets.rs:3956-5333`)

- Constants: `CARD_WIDTH 204, CARD_ART 204, CARD_GAP 16, CARD_MIN_WIDTH 170, CARD_TEXT_HEIGHT 52` (`widgets.rs:16-25`); columns = fit `≥170 +16` (8 across 1500, 5 across 1085); `MODULE 158/24` — `src/ui/widgets.rs:4096-4123`.
- Shelf card: cover full width radius `2` (artist circle, capped `200` in shelf `SHELF_PORTRAIT_MAX`, `widgets.rs:4133`), title `11` below `semibold(14)`, subtitle next `22` line `regular(14)`; hover foot gradient `transparent→black178` + play `36 white/black` at `left+26,bottom-26` (portrait centred), overlay `opacity .3s ease-in-out`; underline title on hover `.2s`; badges `E 8+16` + marks; ring white38 `1pt` — `src/ui/widgets.rs:4176-4409,4025-4074`.
- Collection card: cover radius `3`/circle; title `+14 semibold(14) white`, subtitle `14 semibold #afafb6` (≤N lines), meta `10 semibold caps +1.2 #afafb6`; play `40` at `left+36,bottom-36`; overlay black166 — `src/ui/widgets.rs:4764-5009`.
- Collection grid: cards `≥212` (`COLLECTION_CARD_MIN`, `widgets.rs:4645`), `16` gaps; wide card `232`, aspect `(232+text)/232` — `src/ui/widgets.rs:4659-4754`.
- Section header: `26pt` row; title `19 bold`; arrows `24` circles (bg white26→51 `.1s`, glyph `#afafb6`/white38 disabled) at right, `34` apart; `"View all"` `semibold(14) secondary→text .3s` 16 before arrows; returns `(-1,0,1)+clicked` — `src/ui/widgets.rs:5011-5081`.
- Shelf: header + `16` + one row + `40`; paging = one page, smooth `0.35s ease-in-out` (`SHELF_SLIDE`, `widgets.rs:5184`); arrows hidden when all fit or `arrows=false`; `View all` optional — `src/ui/widgets.rs:5189-5333`.

## 16. Search fields (`src/ui/widgets.rs:6032-6316`)

- Base: `36pt` pill, radius `18` (themed clamp), fill `palette.chip`; glyph `Search 14 secondary` at left+18; text `regular(14)` from left+44 to right-36; focus ring `1pt text Inside`; clear `X 15+pad` at right-17, tooltip `"Clear"`, refocuses field — `src/ui/widgets.rs:6153-6307`.
- Hints: header `"Search"`; picker `"Filter playlists"`; placeholders rewritable by plugins; RTL reordered — `src/ui/topbar.rs:429,_widgets.rs:1379,6245-6262`.
- Looks: `Header` (full themed pill), `Pill` (plain), `Own(field,input)` (chooser/store anchors) — `src/ui/widgets.rs:6032-6056`.

## 17. Settings & forms (`src/ui/widgets.rs:6318-6677`)

- Switch: `42×26`, knob `18` at `left+12→right-13` animated bool; on `#e4e4e7`/text, off `#313038`/surface_active (dark), disabled `*0.4`; label = access name — `src/ui/widgets.rs:6318-6356`.
- `setting_row`: text (`semibold 14` + `medium 12 secondary`, gap 4) left, control right in `260` (`SETTING_CONTROL_WIDTH`); separator hairline `setting_card_line` (`#18181b` dark) with `16` pads; card fill `#0e0e10` dark; wide control (>260) wraps text first; `<140` text forces control below — `src/ui/widgets.rs:6366-6464,6514-6536`.
- Combo: `tidal_combo_style` height `32`, pad `12,7`, fill `#18181a`/surface radius `8`, hover `#242427`; chevron `ChevronUp/Down 14` — `src/ui/widgets.rs:6466-6512`.
- `labeled_field`: caption `medium(13)` +6 + box `surface r8 pad 12,10`, font `regular(14)`, hint `dim`; proxy form 2×2 Host `127.0.0.1`/Port `1080`/Username/Password, gap `12`, half ≥80; endpoint change clears password; notes for Http/Socks proxy — `src/ui/widgets.rs:6538-6677`.

## 18. Pills, tabs, sliders, text (`src/ui/widgets.rs:5528-6030`)

- `tidal_pill`: `h40`, pad `16`, `semibold(14)`; dark rest white20→hover38, chosen white/ink `#101010`; light black14→28/chosen ink/white; anim `PILL 0.1s`; focus ring — `src/ui/widgets.rs:5878-5957`.
- `underline_tabs`: `36` row, hairline `palette.hairline`; labels `medium(14)` 16 apart, active `text + 2pt underline`, idle `secondary`; horizontal scroll, active scrolled in — `src/ui/widgets.rs:5747-5876`.
- `thin/railed_slider`: hit `width×16`, bar `4` radius `2` (rail `white38/black40` or themed), fill accent, knob `6 text` fade `KNOB 0.15s`; drag previews (`Dragging`), release/click commits (`Committed`), wheel `step` notches `50pt`, arrows/accesskit ±step — `src/ui/widgets.rs:5576-5726`.
- `text_edit`: right-click menu `"Cut"`/`"Copy"` (disabled w/o selection) ⇒ `RequestCut/Copy`, `"Paste"` ⇒ `RequestPaste`, `"Select all"`; selection preserved while menu opens; refocus before command — `src/ui/widgets.rs:5959-6030`.

## 19. Badges & marks (`src/ui/widgets.rs:2509-2595,3998-4074`)

- `"E"` `16² r4`: dark `#e6`+`#101010`, light `secondary`+`window`, glyph `bold(10)` — `src/ui/widgets.rs:2509-2535`.
- `"AI"` `22×16` same colours — `src/ui/widgets.rs:2553-2571`.
- Upload arrow `16² r4` fill `text*0.1`, glyph `ArrowUp 14 secondary`; boxed editors-pick gold `rgb(255,196,77)` stroke `1.2` + glyph `12`; purchase `Tag` same chip; order upload→tag, `11` after title then `18` apart (`marks_width`) — `src/ui/widgets.rs:2537-2549,4045-4074`.
- Downloaded: kept ⇒ `Download 14 accent`; pending ⇒ progress ring `r6`; else nothing — `src/ui/widgets.rs:2575-2595`.
- Empty/error: `empty_state` pad `48`, icon `40 dim`, title `semibold(16)`, body `regular(13.5) secondary` wrapped; `error_row`: `CircleAlert 16 danger` + `regular(13) secondary` + `"Go online"` (offline ⇒ `SetOfflineMode(false)`) else `"Retry"` (⇒ `Reload(page)`) — `src/ui/widgets.rs:5449-5499`.

## 20. Skeleton screens (`src/ui/skeleton.rs:1-554`)

- Base fill dark white18 / light black16 (`base`, `skeleton.rs:19-25`); sweep band `420pt` over `1.2s` (`SWEEP/BAND`, `skeleton.rs:14-16`), highlight white16/white90; round shapes brighten whole; reduced-motion = static; real content fades `REVEAL .4s ease` via `loading`/`fade_in` same id — `src/ui/skeleton.rs:37-72,156-173`.
- Variants (all `Sense::hover`, only visible painted): `block(size,radius)`; `text_line(fraction,line,font)` bar `0.72*font`; `card` (cover + 1-2 bars, `CARD_TEXT_HEIGHT`, 8/22 gaps); `shelf` (header or `200×26` bar + `16` + N cards + `40`); `collection_grid(rows,text,circular)`; `track_row(height, ALBUM/PLAYLIST/MIX)` bars in `tidal_columns`; `page_header` (cover `240 (160 narrow artist)` + title/meta bars + `controls` + `48×2`); `controls` (2× `160×48 r24` + 3× `24` dots + captions); `list_rows(rows,height,image,round)` wobble `0.62/0.48/0.7/0.55`; `lines(rows,height,font,centred)` fractions `0.7…`; `pills(height)` widths `96,72,112,124,168,80,104,76` gap `20` r`12` — `src/ui/skeleton.rs:114-554`.

## 21. Cursor (`src/ui/cursor.rs:1-68`)

- After every frame: if widget set non-default cursor (I-beam, splitter) keep it; else if primary down + any drag payload ⇒ `Grabbing`; else if hovered enabled click-sensing widget (not `keep_arrow`) ⇒ `PointingHand`; else `Default` — `src/ui/cursor.rs:12-68`.
- `keep_arrow`: titlebar drag rect, player-bar background, modal containers (`keep_arrow_around`) — `src/ui/cursor.rs:25-47, mod.rs:1097`.

## 22. Keyboard (`src/ui/keys.rs:1-273`)

- Global (not in text field): `Space Play/Pause(TogglePlay)`; `Alt+←/→ Back/Forward`; `Ctrl/Cmd+←/→ Previous/Next`; `Ctrl/Cmd+↑/↓ Volume±5`; `Shift+←/→ Seek∓10s`; `M Mute`; `S Shuffle`; `R Repeat`; `Q Queue`; `L Lyrics`; `/ or Ctrl/Cmd+F Search`; `B` (no modifiers, not typing) like/unlike playing ⇒ `ToggleSaved(uri)`; `Esc` closes dialog → leaves lyrics fullscreen → leaves emulated fullscreen → closes now-playing — `src/ui/keys.rs:77-167`.
- Always: `Ctrl/Cmd+F FocusSearch`; `Ctrl/Cmd+B ToggleSidebar`; `Ctrl/Cmd+, Settings`; `Ctrl/Cmd+Q Quit`; `Ctrl/Cmd+W CloseWindow`; `Ctrl/Cmd+L Tracks`; `Ctrl/Cmd+H (Win) / Cmd+Shift+H (mac) Home`; `Ctrl+Shift+A/B` go playing artist/album; `Ctrl/Cmd+/ or ? Shortcuts`; `?` Shortcuts; mac `Cmd+U` queue (else `Ctrl+Shift+Q`); track-list keys (`Shift+↑/↓` extend, `Delete` remove, `Ctrl+A/C/X/V` select/copy/cut/paste) handled by lists, listed in dialog — `src/ui/keys.rs:33-111`.
- Shortcuts dialog rows (key — action): `Space Play or pause`; `Ctrl+←/→ Previous or next`; `Shift+←/→ Seek 10 seconds`; `Ctrl+↑/↓ Volume up or down`; `M Mute or unmute`; `B Add or remove the playing track from My Collection`; `S Toggle shuffle`; `R Cycle repeat`; `Q Show the queue`; `L Show the lyrics`; `Esc Lyrics: leave full screen`; `Shift+↑/↓ Track list: extend or shrink the selection`; `Delete Remove from this playlist`; `Ctrl+A/C/X/V Track list: select all / copy links / cut / paste`; `Ctrl+F or / Search`; `Ctrl+B Show or hide the sidebar`; `Alt+←/→ Back or forward`; `Ctrl+H Home`; `Ctrl+L Tracks`; `Ctrl+Shift+A/B Go to the playing artist/album`; `Ctrl+, Settings`; `Ctrl+/ or ? Keyboard shortcuts`; `Ctrl+W Close the window`; `Ctrl+Q Quit` (Cmd variants on macOS) — `src/ui/keys.rs:172-273`.
- Tooltips showing shortcuts: rail/panel collapse `"Show/Hide sidebar (Ctrl+B)/(Cmd+B)"`; quit/help use `QUIT_SHORTCUT/SIDEBAR_SHORTCUT` (`keys.rs:15-16`) — `src/ui/sidebar.rs:645-650,2496-2505`.

## 23. Drag ghost + covers (`src/ui/widgets.rs:27-137,481-541,2451-2507`)

- Ghost: for `DragTrack` (`"{count} items"`/`name`), `DragEntry` (title), `DragContext` (title); hidden when button up; `Tooltip` area at pointer `+16,6`, opacity `0.9`, frame `overlay/outline r theme::RADIUS pad 10,6 shadow 0,4,16`; row `cover 24 r4 + medium(13)` max `280` — `src/ui/widgets.rs:2384-2396,2451-2507`.
- Escape with payload clears it (`cancel_drag_on_escape`) — `src/ui/widgets.rs:2442-2448`.
- `cover`: square `size`, radius, fallback icon `0.42*size (12-64)` on `surface_hover/active` (dark/light); hidden when off-screen; `paint_cover_ring` white38 `1pt Inside`; `paint_shadow` (dark only) offset `0,10` blur `28` black120 — `src/ui/widgets.rs:27-39,300-364,4166-4174,639-651`.
- `playing_cover(url,key,rect,radius)`: holds last cover `2.0s` (`PLAYING_COVER_HOLD`, `widgets.rs:454`) across song change; themed radius/shadow/opacity/filter — `src/ui/widgets.rs:481-540`.
- `virtual_rows(count,height)`: `item_spacing.y=0`, keeps 1 neighbour, spacers for skipped; `virtual_wrapped_cards` groups by `card_columns`; ids `grid.with(index)` stable on scroll — `src/ui/widgets.rs:734-800`.

---

## Index

| Surface | File | Lines | Purpose |
|---|---|---|---|
| Global shell + page panel | `src/ui/mod.rs` | 98-272, 737-1023 | Frame, slide, sidebar/page/queue/dialogs |
| Toast stack | `src/ui/mod.rs` | 1474-1704 | Notifications above player bar |
| Caption controls | `src/ui/mod.rs` | 1241-1400 | Min/max/close (Win+Linux) |
| Drag strip + resize | `src/ui/mod.rs` | 1083-1463 | Borderless drag, 8-way resize |
| Titlebar + app menu | `src/ui/titlebar.rs` | 16-204 | 28pt bar, hamburger, File/View/Playback/Help |
| Header bar | `src/ui/topbar.rs` | 176-566 | Nav, search, badges, avatar |
| Back/forward pill | `src/ui/topbar.rs` | 687-788 | 70×36 history pill |
| Account menu | `src/ui/topbar.rs` | 882-956 | Profile/subscription/settings/help/legal/logout |
| Header tab (themed) | `src/ui/topbar.rs` | 568-658 | Glass tab over page |
| Sidebar panel + rows | `src/ui/sidebar.rs` | 1150-1268, 2479-3074 | Nav, All playlists, folders, art |
| Icon rail | `src/ui/sidebar.rs` | 630-806 | 72pt collapsed bar |
| Collection flyout / feed badge | `src/ui/sidebar.rs` | 1521-1616, 2061-2169 | Flyout, red counter/dot |
| Menu primitives | `src/ui/widgets.rs` | 814-1284 | Frame, rows, submenus, widths |
| Playlist picker | `src/ui/widgets.rs` | 1313-1446 | Filter + Up/Down/Enter chooser |
| Track rows + header | `src/ui/widgets.rs` | 1453-2400, 2597-3900 | TIDAL/classic cells, sort, DnD |
| Cards + shelves | `src/ui/widgets.rs` | 3956-5333 | Shelf/collection cards, headers, paging |
| Search fields | `src/ui/widgets.rs` | 6032-6316 | Header/pill/own pills + clear |
| Settings + proxy form | `src/ui/widgets.rs` | 6318-6677 | Switch, rows, combos, fields |
| Pills/tabs/sliders/text | `src/ui/widgets.rs` | 5528-6030 | Filter pills, tabs, slider, edit menu |
| Badges/empty/error | `src/ui/widgets.rs` | 2509-2595, 3998-4074, 5449-5499 | E/AI/upload/offline, states |
| Skeletons | `src/ui/skeleton.rs` | 1-554 | Blocks, cards, rows, headers, sweep |
| Cursor policy | `src/ui/cursor.rs` | 1-68 | Hand/grabbing/arrow rules |
| Shortcuts | `src/ui/keys.rs` | 18-273 | Global keys + dialog rows |
| Drag ghost + covers | `src/ui/widgets.rs` | 27-137, 481-541, 2451-2507 | Ghost chip, cover paint, hold |
