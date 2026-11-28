# TidalFast egui inventory — complement (gaps left by slices A–D)

Fills the items the four slices marked "not determined". Code paths are relative to `labs/TidalFast/src/` unless shown otherwise. Each fact ends with `file:line`. Nothing here is inferred beyond what the cited lines show.

Slices: [a-shell.md](a-shell.md), [b-paginas.md](b-paginas.md), [c-reproducao.md](c-reproducao.md), [d-conta.md](d-conta.md).

---

## 1. Motion constants

Source of the values: `motion.rs`. Easing curves are CSS-style cubic-beziers (`motion.rs:17-19`, evaluated in `Bezier::at`, `motion.rs:24-76`).

### 1.1 Curves (`motion.rs:83-97`)

| Name | Bezier / value | Line |
|---|---|---|
| `ease::LINEAR` | (0, 0, 1, 1) | `motion.rs:83` |
| `ease::EASE` | (0.25, 0.1, 0.25, 1) — CSS `ease` | `motion.rs:85` |
| `ease::EASE_IN` | (0.42, 0, 1, 1) | `motion.rs:86` |
| `ease::EASE_OUT` | (0, 0, 0.58, 1) | `motion.rs:87` |
| `ease::EASE_IN_OUT` | (0.42, 0, 0.58, 1) | `motion.rs:88` |
| `ease::ENTER` | (0.26, 0.1, 0.48, 1) — market enter token | `motion.rs:90` |
| `ease::EXIT` | (0.52, 0, 0.74, 0) — market exit token | `motion.rs:92` |
| `ease::PANEL` | (0.32, 0.72, 0, 1) — player panel token | `motion.rs:95` |
| `ease::DIALOG` | (0.65, 0, 0.35, 1) | `motion.rs:97` |

### 1.2 Egui-wide

| Name | Value | Where | Line |
|---|---|---|---|
| `ANIMATION_TIME` | 0.15 s, egui `animation_time` (0 when reduced) | set in `apply` | `motion.rs:15`, `motion.rs:381-393` |
| `RECHECK` | 1 s, OS reduced-motion check interval | `motion.rs:10`, `motion.rs:349-363` |
| `ScrollAnimation` | egui default when not reduced; `none()` when reduced | `motion.rs:383-387` |

### 1.3 `tidal::*` transitions (`motion.rs:128-192`) and call sites in `src/ui/`

Call-site lines are the line where the constant is named.

| Constant | Duration / delay | Curve | Scale / value | Used at |
|---|---|---|---|---|
| `HOVER` | 0.2 s | EASE | — | `theme.rs:1055`; `sidebar.rs:764,1716,1722,1836,1842,1955,2123,2835`; `topbar.rs:755,851`; `explore.rs:418,501`; `home.rs:314`; `feed.rs:150`; `videos.rs:257`; `login.rs:276`; `quality_pill.rs:226`; `player_utility.rs:567`; `activity.rs:519,1197,1503` |
| `ICON` | 0.15 s | EASE | — | `widgets.rs:3929`; `compact.rs:374`; `theme.rs:951` |
| `HEADER_BUTTON` | 0.12 s | EASE | — | `collection.rs:2107` |
| `HEADER_BUTTON_HOVER` | — | — | 0.5 (kept share of colour) | `collection.rs:2106` |
| `PRESS` | 0.15 s | EASE | used by `press_scale` | `motion.rs:278`; `theme.rs:1065` |
| `HOVER_SCALE` | — | — | 1.1 | `theme.rs:925` |
| `PRESS_SCALE` | — | — | 0.9 | `theme.rs:957,1061` |
| `PILL_PRESS_SCALE` | — | — | 0.97 | `login.rs:233`; `collection.rs:1607,1716`; `theme.rs:1149` |
| `CARD_OVERLAY` | 0.3 s | EASE_IN_OUT | — | `widgets.rs:4638` |
| `CARD_BUTTON` | 0.1 s | EASE_IN_OUT | — | **defined `motion.rs:149`, no use in `src/ui/`** |
| `TAB` | 0.2 s | EASE | — | `now_playing.rs:606,612`; `activity.rs:1191` |
| `PILL` | 0.1 s | EASE | — | `widgets.rs:5905,5911`; `activity.rs:1243` |
| `KNOB` | 0.15 s | EASE | — | `widgets.rs:5713` |
| `HEADER` | 0.2 s | EASE | — | `mod.rs:1068` (top-bar veil); `sticky.rs:261`; `artist.rs:1649` |
| `NOW_PLAYING` | 0.4 s | PANEL | — | `now_playing.rs:35` |
| `SIDEBAR` | 0.3 s | PANEL | — | `sidebar.rs:1168` |
| `PANEL` | 0.5 s, delay 0.05 s | PANEL | — | `queue.rs:700`; `now_playing.rs:335` |
| `PANEL_SHIFT` | — | — | 40 px | `queue.rs:710`; `now_playing.rs:337` |
| `DIALOG` | 0.2 s | DIALOG | — | `dialogs.rs:44` |
| `DIALOG_SCALE` | — | — | 0.95 | `dialogs.rs:47` |
| `BACKDROP` | 0.35 s | DIALOG | — | `dialogs.rs:18` |
| `TOAST` | 0.5 s | EASE | — | `mod.rs:1486,1506,1619` |
| `REVEAL` | 0.08 s | EASE | — | `skeleton.rs:169` |
| `CONTENT` | 0.4 s | EASE | — | `login.rs:54` (the only use in `src/ui/`) |
| `LYRICS_LINE` | 0.46 s, delay 0.09 s | Bezier(0.4, 0, 0.2, 1) | — | `lyrics_follow.rs:72,103`; `compact.rs:670` |
| `SYNC_ENTER` | 0.2 s | Bezier(0.16, 1, 0.3, 1) | — | `lyrics_follow.rs:292` |

Notes:
- `motion.rs:182-183`: pages themselves open without a transition; only skeleton content fades (`REVEAL`).
- Menus: no motion call in `widgets.rs:814-1284` (menu rows), so menu hover is not animated there (`widgets.rs` motion calls are at 3923–5955 only).

### 1.4 Non-`tidal` transitions in `src/ui/` (literal values)

| Where | Duration | Curve | Used for |
|---|---|---|---|
| `compact.rs:29` (`CHROME`) | 0.2 s | EASE_OUT | compact mode chrome, `compact.rs:197` |
| `player_background.rs:49` (`SCALE`) | 1.2 s | PANEL | background image scale |
| `player_background.rs:51` (`CROSSFADE`) | 0.65 s | Bezier(0.45, 0, 0.55, 1) | new cover fades over old, `player_background.rs:240` |
| `widgets.rs:4322` | 0.2 s | EASE_IN_OUT | underline |
| `widgets.rs:5091` | 0.3 s | EASE | "View all" colour |
| `widgets.rs:5154` | 0.1 s | ENTER | section arrow circle fill |
| `widgets.rs:5184-5185` (`SHELF_SLIDE`) | 0.35 s | EASE_IN_OUT | shelf paging, `widgets.rs:5266` |
| `login.rs:240` | 0.2 s | LINEAR | login button hover |
| `collection.rs:1601`, `:1710` | 0.2 s | LINEAR | header button hover |
| `artist.rs:99`, `:2320` | 0.3 s | EASE | artist colour |
| `settings.rs:305` | 0.1 s | ENTER | settings tab underline |
| `plugins_store.rs:1836` | 0.28 s | ENTER | store appear |
| `plugins_store.rs:1964` | 0.1 s | ENTER | store row |
| `mod.rs:1522` (`TOAST_IN`) | 0.18 s | — | toast slide 12 pt (`mod.rs:1619`) and fade-in (`mod.rs:1490-1491`) |
| `topbar.rs:17` (`SEARCH_GROW_SECONDS`) | 0.1 s | — | search field grow, `topbar.rs:392` |
| `topbar.rs:589` | 0.4 s | — | header tab margin |
| `topbar.rs:611` | 0.3 s | — | header tab opacity |
| `sidebar.rs:904` | 0.4 s | — | sidebar shift |
| `sidebar.rs:1036` | 0.3 s | — | moved row |
| `sidebar.rs:2823` | 0.12 s | — | reorder neighbour slide |
| `queue.rs:345`, `collection.rs:2858` | 0.12 s (via `motion::seconds`, no curve) | — | duration only |

### 1.5 Skeleton shimmer (`skeleton.rs`)

| Name | Value | Line |
|---|---|---|
| `SWEEP` | 1.2 s per pass | `skeleton.rs:14`, `:43` |
| `BAND` | 420 pt highlight width | `skeleton.rs:16`, `:46` |
| base fill | white 18 (dark) / black 16 (light) | `skeleton.rs:19-25` |
| highlight | white 16 (dark) / white 90 (light) | `skeleton.rs:27-33` |
| reduced motion | static (no sweep) | `skeleton.rs:37-39` |

### 1.6 Springs and damped follows (outside `motion.rs`)

| Name | Value | Where |
|---|---|---|
| `STIFFNESS` | 200 | `cover_tilt.rs:29` |
| `DAMPING` | 30 | `cover_tilt.rs:30` |
| `PERSPECTIVE` / `MAX_TILT` / `EDGE` | 1000 / 5 / 0.15 | `cover_tilt.rs:23,26,28` |
| `OMEGA` | 11 | `lyrics_follow.rs:27` |
| `MAX_STEP` | 1/30 s | `lyrics_follow.rs:29` |
| `STOP_DISTANCE` / `STOP_SPEED` | 0.5 / 8 | `lyrics_follow.rs:31,33` |
| `MOVED_BY_HAND` | 2.0 | `lyrics_follow.rs:35` |
| `LINE_SCALE_INACTIVE` / `LINE_OPACITY_INACTIVE` / `LINE_REST_AT` / `LINE_GAP` | 0.9 / 0.55 / 0.25 / 30 | `lyrics_follow.rs:18,20,22,24` |
| Sync button press | `press_scale(…, 1.0, 0.96)` | `lyrics_follow.rs:307` |

---

## 2. Search filter pills — `SearchFilter` (`model.rs:884`)

Order is `SearchFilter::ALL` (`model.rs:898-906`). Labels from `SearchFilter::label` (`model.rs:908-920`), all through `gettext`. Default is `All` (`model.rs:885-886`).

| # | Variant | Visible label | Line |
|---|---|---|---|
| 1 | `All` (default) | Top results | `model.rs:912` |
| 2 | `Songs` | Tracks | `model.rs:913` |
| 3 | `Artists` | Profiles | `model.rs:914` |
| 4 | `Albums` | Albums | `model.rs:915` |
| 5 | `Playlists` | Playlists | `model.rs:916` |
| 6 | `Uploads` | Uploads | `model.rs:917` |
| 7 | `Videos` | Videos | `model.rs:918` |

---

## 3. Settings — defaults, ranges, labels

Struct: `settings.rs:322-564`. Defaults: `settings.rs:581-680` (`impl Default for Settings`). Labels and controls: `ui/settings.rs`. "Ctrl" is the control line. Not every field has a UI row; fields without one are listed at the end.

### 3.1 General / Appearance

| Field | Default | Options / range | Label (`ui/settings.rs`) |
|---|---|---|---|
| `theme` | `Dark` (`settings.rs:599`) | Dark / Light / Follow system (`settings.rs:208-218`) | "Theme" (`:839`), choices `:932-942` |
| `language` | `System` (`settings.rs:600`) | System or a locale tag (`settings.rs:167-206`) | "Language" (`:856`, `:2303-2332`) |
| `accent_from_art` | `true` (`settings.rs:602`) | — | "Colour from album art" (`:840`, ctrl `:1009`) |
| `player_background` | `Blur` (`settings.rs:603`) | Color / Blur (`settings.rs:125-135`) | "Player background" (`:914`), choices `:974-975` |
| `zoom` | `1.0` (`settings.rs:650`) | 50 %–250 % in steps of 0.1 (`ui/settings.rs:1029,1038`) | "Interface zoom" (`:870`) |
| `custom_titlebar` | `false` (`settings.rs:651`) | — | "Use Tidalfast's title bar" (`:841`, ctrl `:1056`) |
| `animated_covers` | `false` (`settings.rs:618`) | — | "Animated covers" (`:842`, ctrl `:1074`) |
| `audio_metadata` | `false` (`settings.rs:606`) | — | "Audio metadata" (`:843`, ctrl `:1098`) |
| `hide_uploads_tab` | `false` (`settings.rs:607`) | — | "Hide Uploads tab" (`:844`, ctrl `:1117`) |
| `collection_in_sidebar` | `false` (`settings.rs:608`) | — | "Show collection in sidebar" (`:845`, ctrl `:1136`) |
| `middle_click_autoscroll` | `false` (`settings.rs:619`; Linux default, `settings.rs:389-391`) | — | "Middle-click autoscroll" (`:1294`, ctrl `:1347`) |

### 3.2 Playback

| Field | Default | Options / range | Label |
|---|---|---|---|
| `tidal_quality` | `"LOSSLESS"` (`settings.rs:626`) | Low (AAC 96 kbps), High (AAC 320 kbps), Lossless (16-bit, 44.1 kHz), Max (up to 24-bit, 192 kHz) (`ui/settings.rs:449-470`) | "Audio quality" (`:446`, ctrl `:499`) |
| `adaptive_streaming` | `true` (`settings.rs:627`) | — | "Adaptive streaming" (`:448`, ctrl `:518`) |
| `bit_perfect` | `false` (`settings.rs:597`) | — | "Bit-perfect (exclusive mode)" (`:447`, ctrl `:534`) |
| `video_quality` | `Auto` (`tidal_engine/hls.rs:58`) | Auto, 1080p, 720p, 480p, 360p (`hls.rs:66-88`) | "Video quality" (`:548`, options `:560-574`) |
| `normalisation` | `false` (`settings.rs:587`) | — | "Normalize volume" (`:601`, ctrl `:698`) |
| `crossfade_ms` | `0` (`settings.rs:598`) | 0 to 12 s (`MAX_CROSSFADE_MS` = 12 000, `tidal_engine/types.rs:192`), 0.5 s steps; 0 shows "Off" (`ui/settings.rs:716-724`, `:135-141`) | "Crossfade" (`:606`, ctrl `:714-736`) |
| `gapless` | `true` (`settings.rs:589`) | — | "Gapless playback" (`:603`, ctrl `:760`) |
| `autoplay` | `true` (`settings.rs:588`) | — | "Autoplay" (`:602`, ctrl `:754`) |
| `audio_buffer_ms` | `100` (`settings.rs:591`; `sink.rs:151`) | Windows only: 50, 100, 200 ms (`ui/settings.rs:782-792`) | "Output buffer" (`:648`) |
| `release_device_when_paused` | `true` (`settings.rs:663`) | — | "Release the device when paused" (`ui/audio_output.rs:240`, ctrl `:242`) |
| `audio_device` | `None` (`settings.rs:590`) | device list | "Output device" (`:610`; ctrl `:2091-2103`) |
| `report_plays` | `true` (`settings.rs:639`; serde default `:459`) | — | "Report plays to TIDAL" (`:607`, ctrl `:744`) |
| `allow_explicit` | `true` (`settings.rs:604`) | — | "Allow explicit content" (`:608`, ctrl `:770`) |
| `allow_ai` | `false` (`settings.rs:605`) | — | "Allow AI content" (`:609`, ctrl `:778`) |
| `eq_on` | `false` (`settings.rs:652`) | — | "Equalizer" (`:1484`, ctrl `:1521`); "Presets" `:1496`, "Preamp" `:1498`, "Bands" `:1500`, "Parametric" `:1501`, "Headphone correction (AutoEQ)" `:1502` |

### 3.3 Downloads

| Field | Default | Options / range | Label |
|---|---|---|---|
| `download_quality` | `""` (`settings.rs:594`) | "Same as streaming" (`""`), then Low / High / Lossless / Max (`ui/settings.rs:1590-1603`) | "Download quality" (`:1536`) |
| `download_metered` | `false` (`settings.rs:595`) | — | "Download over metered connections" (`:1543`, ctrl `:1625`) |
| `download_concurrency` | `2` (`settings.rs:596`) | 1 to 6 (`ui/settings.rs:1647`) | "Downloads at once" (`:1550`); help "How many tracks download at the same time." (`:1551`) |
| `offline_mode` | `false` (`settings.rs:634`) | switch | "Offline mode" (`:1558`, ctrl `:1576`) |
| `audio_cache` | `true` (`settings.rs:592`) | switch | "Audio cache" (`:1681`, ctrl `:1749`) |
| `audio_cache_mb` | `1024` (`settings.rs:593`) | 4 GB (4096), 1 GB (1024), 512 MB (512) (`ui/settings.rs:1758`) | under "Audio cache" |
| — | — | — | "Remove all downloads" (`:1554`) |

### 3.4 Window, system, updates, proxy, accounts

| Field | Default | Options / range | Label |
|---|---|---|---|
| `keep_playing_in_background` | `false` (`settings.rs:631`) | switch | "Keep music playing when the window closes" (`ui/settings.rs:1148`, ctrl `:1197`) |
| `launch_at_login` | `false` (`settings.rs:632`) | switch | "Launch at login" (`:1150`, ctrl `:1210`; help `:1177`) |
| `start_minimized` | `false` (`settings.rs:633`) | switch | "Start minimized" (`:1151`, ctrl `:1222`) |
| `mac_notch_widget` | `false` (`settings.rs:635`) | switch | "MacBook notch widget" (`:1149`, ctrl `:1236`) |
| `plugins.luna_enabled` | `false` (`plugins/settings.rs:12`) | switch | "Enable TidaLuna plugins" (`:1247`, ctrl `:1263`) |
| `check_for_updates` | `true` (`settings.rs:638`) | switch | "Automatic update checks" (`:1914`, ctrl `:1953`) |
| `download_updates_automatically` | `false` (`settings.rs:640`) | switch | "Download updates automatically" (`:1915`, ctrl `:1965`) |
| `update_channel` | `Stable` (`settings.rs:641`) | Stable / Beta / Dev (`:1918-1920`) | "Update channel" (`:1916`, ctrl `:1993`) |
| `proxy_mode` | `System` (`settings.rs:228-229`, `:669`) | Off / System / HTTP / SOCKS5 (`settings.rs:224-246`) | "Mode" (`:1407`) |
| `proxy_host`, `proxy_port`, `proxy_username`, `proxy_password` | empty (`settings.rs:671-674`) | shown when mode is HTTP or SOCKS5 (`:1442-1450`) | Host / Port / Username / Password — see a-shell §17 |
| `tidal_client_id` | `""` (`settings.rs:623`) | — | "Client ID" (`:1359`) |
| `tidal_client_secret` | `""` (`settings.rs:624`) | — | "Client secret" (`:1364`) |
| `tidal_pkce_client_id` | `""` (`settings.rs:625`) | — | "Browser sign-in client ID (Max)" (`:1369`) |

### 3.5 Fields without a row in `ui/settings.rs`

| Field | Default | Note |
|---|---|---|
| `anonymous_install_id` | `true` (`settings.rs:676`) | No UI row; set in `settings.json` (`install_id.rs:8`). |
| `home.made_for_you`, `home.recommendations` | `visible: true` (`settings.rs:154-157`) | Read by `ui/home.rs:99,105`; no toggle label found in `ui/settings.rs`. Toggle location not traced. |
| `resampler_quality` | `System` (`settings.rs:664`) | No row found in `ui/settings.rs`. |
| `sidebar_grid`, `library_by_you`, `appimage_integration` | `false`, `false`, `true` (`settings.rs:612,649,620`) | No row found in `ui/settings.rs`. |

Note: settings with no UI row are not user-visible in the settings screen; the rows above are.

---

## 4. Share menu and Download menu

Share menu builder: `ui/menus.rs`. Widths: `MENU_WIDTH` 232 (`menus.rs:29`), `SUBMENU_WIDTH` 192 (`menus.rs:31`), `SHARE_WIDTH` 345 (`menus.rs:33`).

### 4.1 Share

| Item | Label | Condition | Action | Line |
|---|---|---|---|---|
| Submenu | "Share" (icon `Share`) | always, on track / album / playlist / mix / artist / video menus | — | `menus.rs:481-487` |
| Heading | "Share with anyone" + "Music shared from TIDAL can be opened on other services" | kind is track, album, artist or video | — | `menus.rs:306-337`, `menus.rs:359-368` |
| Invite | "Invite as collaborator" + "Every invite link can be used once." | own playlist | `InviteCollaborator(id)` | `menus.rs:390-439`, `menus.rs:448-452` |
| Copy link | "Copy link" (icon `Link`) | always | `CopyLink(uri)` | `menus.rs:453-461` |
| Copy embed code | "Copy embed code" (icon `Code`) | not artist and not own playlist | `ShowDialog(Dialog::Embed{…})` | `menus.rs:345-346`, `menus.rs:462-477` |
| Width | 345 with heading or invite; 192 otherwise | — | — | `menus.rs:381-387` |

Call sites: `menus.rs:1220`, `menus.rs:1612`, `menus.rs:1712`, `menus.rs:1767`, `menus.rs:1788`, `menus.rs:1798`, `videos.rs:432`. Page header Share popup: `sticky.rs:493-498` and `collection.rs:1462-1469`.

### 4.2 Download

| Context | Label | Condition | Action | Line |
|---|---|---|---|---|
| Single track | "Remove download" / "Download" | "Remove download" if kept or pending | `RemoveOffline([uri])` / `DownloadOffline{uris, context: None}` | `menus.rs:763-776` |
| Album, playlist, mix, artist top tracks | "Remove download" / "Download" | "Remove download" if `downloads.collection(uri)` exists | `RemoveCollection(uri)` / `DownloadCollection(head)` | `menus.rs:1447-1457`; call sites `menus.rs:1222,1613,1714,1769,1789` |
| Multi-select | "Remove download" / "Download" | "Remove download" if every track is kept or pending | `RemoveOffline(uris)` / `DownloadOffline{uris, context: None}` | `menus.rs:1288-1300` |
| Page header toggle (album, playlist, mix only) | caption "Downloaded" / "Downloading" / "Download" | "Downloaded" when all kept; "Downloading" while busy; tooltip "Remove download" when kept | `RemoveCollection` / `RemoveOffline` / `DownloadCollection` | `collection.rs:1471-1543` (captions `:1498-1503`, tooltip `:1526-1529`) |

---

## 5. Offline and downloads copy

Module: `ui/downloads.rs`.

| Shown when | Title | Hint / body | Line |
|---|---|---|---|
| Empty page, offline mode **on** | "Offline mode is on" | "Only your downloads are available. Turn off offline mode to use TIDAL again." | `downloads.rs:36-39`, `:46-51` |
| Empty page, offline (connection lost) | "You're offline" | "Tidalfast will reconnect automatically when your connection returns." | `downloads.rs:36-41`, `:46-57` |
| Empty page, offline mode on (`offline_blank`) | — | "This needs a connection. Turn off offline mode to use TIDAL again." + button "Go online" → `SetOfflineMode(false)` | `downloads.rs:63-90` (button `:84-88`) |
| Top banner, offline mode on | — | "Offline mode is on. Only your downloads play, and Tidalfast makes no requests to TIDAL." + "Go online" | `downloads.rs:95-98`, `:109`, `:125-128` |
| Inline note, connection lost (not offline mode) | — | "You're offline. Only downloaded tracks play until you reconnect." | `downloads.rs:147-173` |
| My Collection → Downloaded, nothing kept | "No downloads yet" | "Turn on Download on an album, playlist or mix to play it without a connection." (icon `Download`) | `collection.rs:4380-4389` |
| Queue, empty download queue | "Download queue · {count}" header | — | `downloads.rs:191` |

Where drawn:
- Banner: `ui/mod.rs:824`.
- Page empty state: `ui/mod.rs:895-896`, `home.rs:27,34` (title and hint), `collection.rs:2540-2541`.
- Queue: `queue.rs:164`, `queue.rs:442`.
- Search: `search.rs:79`, `search.rs:412` (`offline_blank_with`, own hint).
- Inline note: `collection.rs:4374` (`offline_note`).

---

## 6. Row, card and menu internals

Already documented in `a-shell.md`; link instead of repeating.

| Topic | Where in a-shell.md |
|---|---|
| Menu row (height 42, width clamp 192–312, icon 16, submenu chevron) | §13 Popup menu primitives (`widgets.rs:814-1284`; `MENU_ITEM_HEIGHT` at `widgets.rs:1284`, `MENU_MIN_CONTENT`/`MAX` at `widgets.rs:1254-1257`) |
| Track row (heights, columns, hover fill, playing indicator, `…`, heart, duration) | §14 Track rows |
| Explicit "E" badge, AI badge, downloaded mark | §19 Badges & marks (`widgets.rs:2509-2595`) |
| Card (size 204, title/subtitle lines, play-on-hover button) | §15 Cards & shelves (`widgets.rs:16-25`, `:4176-4409`) |
| Keyboard shortcut in menu rows | Not present: `menu_item` takes `(icon, label)` only (`widgets.rs:814`). Shortcut text appears in tooltips and the shortcuts dialog (a-shell §22). |

---

## Not determined

- `home.made_for_you` / `home.recommendations` toggle label and location: not in `ui/settings.rs`; not traced further.
- `resampler_quality`, `sidebar_grid`, `library_by_you`, `appimage_integration`: no settings row found in `ui/settings.rs`.
- `plugins.luna_enabled` default is `false` (`plugins/settings.rs:12`); `mac_notch_widget` platform gating not checked.
