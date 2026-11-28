# TidalFast egui inventory — slice B: pages & headers

Scope: `src/ui/collection.rs`, `artist.rs`, `home.rs`, `home_feeds.rs`,
`search.rs`, `library.rs`, `album_extras.rs`, `album_credits.rs`,
`page_options.rs`, `sticky.rs`, `scroll_anchor.rs`, `backdrop.rs`,
`cover_tilt.rs`. Out of scope per brief: `theme_*`, `look_dump`,
`anchor_look`, `css_motion`, `motion_events`. Luna/plugin internals are
reported only as drawn effects (hidden/rewritten elements), not as APIs.
`file:line` below is the primary evidence for each fact. Constants from
`theme`/`motion`/`widgets` modules outside this slice are marked
"not determined" where the value lives outside the slice.

---

## 1. Collection hero header (album / playlist / mix / radio)

- Layout: `hero()` — collection.rs:118. Top gap `HERO_TOP = 14.0`
  (collection.rs:72; comment: 24 under header total, collection.rs:69-71).
  Cover box `HERO_ART = 240.0` square at left (collection.rs:68, :156-159).
  Data column starts `cover.right() + 32.0`, centred on cover
  (collection.rs:160-161, :140-147). Trailing gap `HERO_GAP = 0.0`;
  controls row adds its own (collection.rs:74, :349).
- Cover: shadow `offset [0,16], blur 32, spread 0, black alpha 102`,
  radius `2.0` (collection.rs:412-424). Round variant (artist avatar
  heroes) uses `width/2` (collection.rs:409-413). Screen-reader label
  `"{kind}: {title}"`, kind e.g. `"Album"`, `"Playlist"` — kind is not
  painted (collection.rs:395-400).
- Liked-songs hero paints gradient cover instead of art
  (`hero.liked`, collection.rs:450). Animated `video_cover` paints over
  still when `settings.animated_covers` (collection.rs:470-481).
- Title: starts `32.0`-pt header font, shrinks by 2 until fits or `18.0`
  (collection.rs:183-197). Narrow page (`width <= HERO_NARROW = 720.0`,
  collection.rs:354) wraps word-by-word instead (collection.rs:168-181,
  :361-382). Block math: 40-pt title line + 10 + byline 44 + description
  + meta lines 31 apart (collection.rs:239-253). Title rect painted +
  screen-reader title (collection.rs:257-260).
- Byline: 20-pt row (collection.rs:506-509). Owner avatar 20×20 before
  first name (collection.rs:519-520), item spacing 10 then 0
  (collection.rs:518, :547). Names `semibold 14`, link colour
  `text×0.8`, plain names `secondary` (collection.rs:548-562). Click
  linked name → `Action::Open(page)` (collection.rs:555-557).
- "Add collaborator" (own playlist): 24-pt round button 8 after owner
  name (collection.rs:564-589). Fill dark: white alpha 26 hovered / 13
  else; light: `surface_active` (collection.rs:570-574). Tooltip /
  label `"Add collaborator"` (collection.rs:577). Click →
  `Action::ShowDialog(Dialog::Collaborators { playlist_id })`
  (collection.rs:584-588). Shown only when
  `add_collaborator.is_some()` i.e. own playlist (collection.rs:50-51, :566).
- Description: `medium 14`, colour `DESCRIPTION = #afafb6`
  (collection.rs:715, :205-214), max width `min(680)`, 2 lines
  ellipsized (collection.rs:209-213). 12-pt gap only before meta lines
  (collection.rs:243-245, :280-282).
- Meta lines: `semibold/bold 10` caps, tracking `1.2`
  (collection.rs:737-768). Colour `text×0.8` (`meta_style`,
  collection.rs:726-734). Overflow ends in `…`
  (collection.rs:751-757). Narrow wraps at spaces (collection.rs:772-792).
  Quality badge closes last line, 8 after text (collection.rs:303-326).
- Visibility: description only if non-empty (collection.rs:203-205);
  byline block skipped if empty, title drops 49/50 accordingly
  (collection.rs:263-276); meta block skipped if no meta and no badge
  (collection.rs:241-252); narrow wrap only `width <= 720`
  (collection.rs:155); stacked variant only for playlists narrower than
  `HEADER_NARROW` (see §2).
- Motion: none in hero itself (static paint). Colours: `palette.text`,
  `palette.secondary`, `#afafb6`, title colour override (mixes)
  (collection.rs:45-46, :165-167).

## 2. Stacked playlist hero (narrow)

- When: playlist header and page width `< HEADER_NARROW = 600.0`
  (collection.rs:1858, :1939-1941, :148-151).
- Layout: centred column — `STACKED_ART = 192.0` cover
  (collection.rs:356), 20 under it, title 40-pt line + extra rows,
  10, byline 44, description + 12, meta `31×(n-1)+16-5`
  (collection.rs:629-643). Cover centred, title/byline/meta centred
  (collection.rs:644-696). Round Play/Shuffle pills follow in controls
  row (see §6).
- Same strings/behaviours as §1 (title, byline, description, meta);
  meta uses single-line ellipsis variant here (collection.rs:624-628).

## 3. Quality badge (MAX / HIGH / LOW)

- Mapping `QualityBadge::of(tags)` (collection.rs:810-821): has
  `HIRES_LOSSLESS` → Max; else `LOSSLESS` → High; else only
  `HIGH`/`LOW` tags → Low; else none.
- Tiers `"max"`, `"high"`, `"low"` (collection.rs:824-831).
- Draw: 22 high, radius 8, `8` padding each side of `bold 8` caps
  tracked `0.96`, label colour at 10 % behind (collection.rs:833-872).
  Colours: Max `#ffd432`, High `#33ffee`, Low gray `0xb3`
  (collection.rs:844-847).
- No interaction; visibility: only when `badge.is_some()` and line not
  hidden (collection.rs:304-326).

## 4. Header actions row (Play / Shuffle / captioned buttons)

- Layout comment: Play + Shuffle `160×48` each, 16 apart, left;
  captioned buttons `80×48`, 8 apart, right; filter before captioned
  buttons (collection.rs:890-893). `HERO_CONTROLS_GAP = 48.0`,
  `HERO_TABLE_GAP = 48.0` (collection.rs:1576-1578). Compact (Liked /
  Downloaded / Tracks, `compact_actions_id`) uses 32 + filter 32
  (collection.rs:902-907).
- Pills: `header_pill_width` 160×48 (collection.rs:1583-1591; sizes
  collection.rs:1840-1842). Icon 16 drawn in 20 box + `semibold 16`
  label 8 apart (collection.rs:1671-1687). Play white/black `#101010`;
  Shuffle white 8 %→38 % on hover (collection.rs:1744-1772). Hover
  fill fades `0.2 linear`; pressed shrinks to `.97` (`PILL_PRESS_SCALE`,
  exact factor not determined — lives in motion module)
  (collection.rs:1595-1608). Disabled: fill ×0.4; disabled tooltips
  `"No playable tracks in this view"` (Play),
  `"No playable songs in this view"` (Shuffle)
  (collection.rs:1154, :1186, :1631-1635).
- Play label/icon from `play_face` (collection.rs:1401-1418):
  `"Starting…"`, `"Pause"` + PauseFilled, `"Play"` + PlayFilled.
  Click (not `play_pending`): context-here → `Action::TogglePlay`;
  filtered/radio view → `Action::PlayFromRow`; else
  `Action::PlayContext` (collection.rs:1351-1383). Shuffle label
  `"Shuffle"` (collection.rs:1163); click → `ShufflePlayView` /
  `ShufflePlay` (collection.rs:1388-1398).
- Round pills (stacked narrow): `ROUND_PILL = 58.0`, icon 24, tooltip =
  label (collection.rs:1848, :1695-1736).
- Captioned buttons `header_action` (collection.rs:1782-1824): `80×48`,
  20-pt icon over `semibold 12` caption (collection.rs:1774-1776,
  :2153-2179). Colour `tint` at rest → half under pointer over 120 ms
  (`HEADER_BUTTON`, exact curve value not determined — motion module)
  (collection.rs:2094-2109). Icon-only mode (narrow): caption in
  tooltip (collection.rs:1810-1813, :2088-2092). Focus ring drawn
  (collection.rs:2180).
- Set per page type: album → Add/Added, Download, Credits, Share, More
  (collection.rs:1239-1253, :1254-1261); playlist → Edit, Public/Private,
  Add/Added, Download, Share, More, Refresh (collection.rs:1303-1342,
  :1439-1457); radio → Save as playlist instead of item menu
  (collection.rs:1262-1273, :1424-1435); Liked/Tracks → pills only
  (collection.rs:1040-1046). Captions: `"More"`, `"Share"`,
  `"Credits"`, `"Save as playlist"`, `"Add"`/`"Added"`,
  `"Public"`/`"Private"`, `"Edit"`, `"Download"`/`"Downloading"`/
  `"Downloaded"` (collection.rs:1210-1334, :1498-1503).
- Actions: Add → `ToggleSaved`; Download → `DownloadCollection` /
  `RemoveCollection` / `RemoveOffline`; Save as playlist → `SaveRadio`;
  Credits → `ShowAlbumCredits`; Edit → `Dialog::EditPlaylist` via
  `playlist_dialog`; Public toggle → `SetPlaylistPublic`; Share/More →
  popups (collection.rs:1202-1342, :1484-1543, :4590-4598).
- Responsive `header_fit` (collection.rs:1953-2057): ≥ `HEADER_MEDIUM
  = 800` (collection.rs:1861) all but Credits/Share; gaps shrink, then
  captions go (`ICON_BUTTON_WIDTH = 48`, collection.rs:1850); <
  `HEADER_NARROW = 600` (collection.rs:1858) only first button (+More
  only if `NARROW_HEADER_KEEPS_MORE`, false — collection.rs:1867);
  pills narrow to `NARROW_PILL_WIDTH = 114`, min `MIN_PILL_WIDTH = 96`
  (collection.rs:1843-1846). Share moves into More when nothing fits
  (collection.rs:1962-2002).
- States: loading/offline rows drawn disabled (`disabled_actions_row`,
  collection.rs:4101-4108); pinned bar repeats controls once scrolled
  away (collection.rs:950-958; see §20). Empty view disables Play /
  Shuffle via `can_start` (collection.rs:1136, :1166).

## 5. More / Share / Refresh menus

- More (`more_menu`, collection.rs:1421-1458): radio → single item
  `"Save as playlist"` (fixed `MENU_WIDTH`, exact px not determined —
  menus module) → `SaveRadio`; else `context_menu_items`; plus
  `"Refresh"` / `"Refreshing…"` (collection.rs:1447-1449) →
  `Action::Reload(page)` when playlist reload offered
  (collection.rs:1439-1456).
- Share (`share_menu`, collection.rs:1462-1469): own playlist → invite +
  link; else link + embed (comment collection.rs:1460-1461; items in
  menus module, out of slice — exact strings not determined here).
- Popup frames via `widgets::menu_frame(&palette)` (e.g.
  collection.rs:1215-1217); widths not determined in slice.

## 6. Playlist filter field

- `filter_field` (collection.rs:1054-1112): full width, `40 + borders`
  high (≈42, comment "42 high", collection.rs:1052), radius 12,
  1-pt white 10 % border (26 focused / 77 — alpha values
  collection.rs:1076-1080). Search glyph 16 at x+21, text from x+41
  (collection.rs:1083-1093). Placeholder `"Filter playlist on title,
  artist or album"`, compact pages `"Filter tracks"`
  (collection.rs:971-975). Text `regular 14`, hint `secondary`
  (collection.rs:1102-1110). Typing filters table (`needle`,
  collection.rs:2617); filtered Play plays on-screen rows
  (collection.rs:1358-1359).

## 7. Track table

- `Table` struct (collection.rs:2189-2212): items, row offset,
  pagination, context, show_album/cover flags, `numbered` (no `#` for
  mixes, collection.rs:2197), added/added-by columns, page, loading,
  error, filter, volumes.
- Rows 48 high (`COMPACT_ROW_HEIGHT` + theme row border; value lives in
  theme — collection.rs:2629-2642). Virtualised; neighbour kept for Tab
  (collection.rs:2300-2332, :2926). Multi-disc: `"Volume {number}"`
  `bold 16` headings — 36 first, 64 after — each with own 36 header row
  (collection.rs:2260-2298, :2556-2570).
- Header click cycles ascending → descending → list order; `#` returns
  to list order / first click reverses (collection.rs:2574-2603) →
  `LoadMore` on sort (collection.rs:2596); sort columns Title/Artist/
  Album/AddedBy/Added/Index/Duration (collection.rs:3277-3336).
- Row states: hover fill (in widgets, out of slice); selected rows kept
  per view string (collection.rs:2763-2794); `Escape` clears
  (collection.rs:2966); offline whole table dimmed 55 %
  (collection.rs:2545-2549); per-row placeholders: `"Unavailable"`,
  `"You're offline. Reconnect to load more tracks."`, skeleton row,
  `"Retry"` button → `RetryWindow` (collection.rs:2815-2831,
  :3180-3214). Empty table: `"Nothing here yet"` /
  `"Added tracks appear here."` (collection.rs:3017-3024).
- Drag/drop (editable playlists): auto-scroll during drag
  (collection.rs:2730-2731); drop slot from fixed row height, accent
  2-pt line (collection.rs:2734-2776, :2969-2976); drop → `MoveInPlaylist`
  / `InsertInPlaylist` (collection.rs:2977-3006); multi-row from same
  playlist refuses (collection.rs:2738-2742).
- Keyboard: `↑/↓` move focus display-order, `Shift` extends; `Ctrl/Cmd+A`
  select all; Cut/Copy/Paste/Delete(RemoveFromPlaylist), `Backspace` on
  macOS; dead when text field focused, dialog open, or popup open
  (collection.rs:3046-3178).
- Click behaviours live in `widgets::track_row` (out of slice — row
  internals not determined here); table passes playing context, sort
  numbers (sorted: `row+1`; volumes: per-volume from 1),
  added/added-by columns (collection.rs:2865-2894).

## 8. Playlist / album / Liked / Downloaded / Top-songs pages

- Playlist (`playlist`, collection.rs:3528-3760): hero (kind
  `"Collaborative Playlist"` / `"Public Playlist"` / `"Playlist"`,
  collection.rs:4000-4006; creator byline + `"N tracks (H:MM:SS)"` +
  `"{count} save(s)"` + `"with {name}"` / `"and {count} other(s)"`,
  collection.rs:3572-3590, :4466-4495, :4566-4587); filter + sortable
  table; `Added` date column hidden for TIDAL mixes/epoch dates
  (collection.rs:3658-3664); `Added by` only when made together
  (collection.rs:3665); Recommended songs when editable (see §9).
  Loading: hero + disabled actions + 12 skeleton rows
  (collection.rs:3703-3730). Failed: same + `error_row` or offline
  empty (collection.rs:3732-3757). Empty+offline: `"You're offline"` /
  `"Tidalfast will reconnect automatically when your connection
  returns."` (collection.rs:3549-3560).
- Album (`album`, collection.rs:3762-3974): hero via `album_hero`
  (collection.rs:4112-4171) — artists byline with first-artist avatar
  (collection.rs:4176-4190), `"N tracks (time)"` + year (or full date
  `"September 27, 2011"`-style on Credits page via
  `activity::long_date`, collection.rs:4131-4143), animated video cover
  (collection.rs:4150), quality badge (collection.rs:4164). No album
  column, no cover column (collection.rs:3861-3862). Volume grouping
  when complete (collection.rs:3837-3841). Footer: release date
  `regular 12.5 secondary` (collection.rs:3876-3883), copyrights
  `regular 11.5 dim` merged `©`/`℗` (collection.rs:3886-3912), album
  shelves (see §10). Same offline/loading/failed states as playlist
  (collection.rs:3802-3813, :3917-3971).
- Liked (`liked`, collection.rs:4224-4335): no cover; 27-pt title
  `"Tracks"` 24 under header (collection.rs:4251-4262). Pills-only
  actions + `"Filter tracks"` (collection.rs:4283-4300). Table shows
  `Added` column (collection.rs:4325). Same offline empty copy.
- Downloaded (`downloaded`, collection.rs:4340-4446): title
  `"Downloaded"` 27 bold (collection.rs:4357-4366) + usage line
  `"{count} track(s) · {bytes}"` `semibold 14 secondary`
  (collection.rs:4449-4463, :4368-4373). Queue/kept-shelves panels
  (downloads module, out of slice). Empty: `"No downloads yet"` /
  `"Turn on Download on an album, playlist or mix to play it without a
  connection."` (collection.rs:4382-4391); with extras but no tracks,
  `"Tracks"` section title only (collection.rs:4413-4416).
- Top Songs (`top_songs`, collection.rs:3457-3526): `"Your top tracks"`
  bold 30 + `"Your most-played tracks from the last four weeks."`
  regular 13.5 secondary (collection.rs:3460-3475). 10 skeleton rows /
  `error_row` to `Page::TopSongs` (collection.rs:3481-3488).

## 9. Recommended songs (editable playlists)

- `recommended_songs` (album_extras.rs:38-135): nothing when offline
  (album_extras.rs:47-49) or when TIDAL has zero suggestions
  (album_extras.rs:65-67). Layout: 40 above, 24-pt `"Recommended
  songs"` bold 16 heading, 8 below (album_extras.rs:68-77); error →
  message + `"Try again"` pill → `LoadPlaylistRecommendations refresh`
  (album_extras.rs:78-88); loading → 5 skeleton rows
  (album_extras.rs:90-92); then suggestion rows, 16 + centred
  `"Refresh list"` pill → refresh, 24 below (album_extras.rs:122-134).
- Row (`recommended_row`, album_extras.rs:190-331): table-height row,
  hover fill white26 radius 5 (album_extras.rs:209-214); `#` cell,
  42 cover radius 2 (album_extras.rs:223-234); title `semibold 14` +
  explicit badge (album_extras.rs:252-257); artist links, album link →
  `Open(Album)` (album_extras.rs:259-275); duration
  `semibold 14` (album_extras.rs:277-285); `+` button 24 in table's
  second-button slot (or row end when narrow), tooltip `"Add {title} to
  the playlist"` → `AddToPlaylist` (album_extras.rs:287-317).
  Click cover/`#`, or double-click row → `PlayUris` position
  (album_extras.rs:323-330). Right-click → item menu
  (album_extras.rs:319-322).

## 10. Album shelves

- `shelves` (album_extras.rs:360-428): titles `"Other versions"`,
  `"More albums by {artist}"` (fallback: shelf title),
  `"Related albums"`, `"Related artists"` (album_extras.rs:335-353).
  Lazy: requested when footer within 600 px (or at open while plugins
  run) (album_extras.rs:369-381); loading → 40 + skeleton shelf
  (album_extras.rs:383-387); empty shelf not drawn
  (album_extras.rs:391-393); 40 above each shelf, `View all` → explore
  path (album_extras.rs:394-424). Cards reuse home cards (§14).

## 11. Album Credits page

- Page (`page`, album_credits.rs:51-71): inset 28 inside album column
  (album_credits.rs:37, :60-66). Header = album hero with full release
  date and **no** Credits button (`credits_page_id` set,
  album_credits.rs:94-102; `credits_shown` none on page,
  collection.rs:1029-1032). Loading without preview: skeleton header
  (album_credits.rs:111-113); failed album: `error_row` to
  `Page::AlbumCredits` (album_credits.rs:105-110).
- Tabs (`tabs`, album_credits.rs:131-182): `"Credits"` / `"Info"`,
  `medium 16`, 40 apart, 32-high row; open in accent over 2-pt accent
  line 6 under text (album_credits.rs:129-181); hover → text colour;
  focus ring; click switches `credits_tab`. Tabs sit 32 under controls
  (i.e. `32 - HERO_TABLE_GAP` after controls, album_credits.rs:117),
  20 above content (album_credits.rs:120).
- Credits tab (`credits_tab`, album_credits.rs:470-582): grid
  `repeat(auto-fill, minmax(350px, 1fr))`, gap 24, 56 narrower at right
  (album_credits.rs:9-13, :495). Card: body `surface` (dark:
  `#242429` band, white 10 % band line, `#303036` dividers;
  light: `surface`/`surface_hover`/`hairline`/`outline`,
  album_credits.rs:392-411). Band 72 with number `medium 14` quiet 60 %
  at x+24/y+26 (album_credits.rs:41, :524-528); title `medium 14` one
  line at y+19, explicit E badge 16 at +7 (album_credits.rs:315-342,
  :529-537); artists one line quiet at y+39 (album_credits.rs:538-542);
  `"More"` 24 button at right (`MENU_RIGHT = 67`,
  album_credits.rs:46) → track item menu (album_credits.rs:544-571).
  Roles below band: label caps `semibold 10` tracking 1.2 lh 16 dim,
  18 under band, names `medium 14` lh 20 text 6 under label, 17 after
  last, 1-pt dividers with 5/6/12 spacing (album_credits.rs:199-257,
  :415-468). People sorted a–z; artist names with id are links →
  `Open(Artist)` with pointing hand (album_credits.rs:227-244,
  :434-456). Layout cached per width × credits × text scale
  (album_credits.rs:274-283). Loading: 24 + spinner 32
  (album_credits.rs:479-483); failed: message + `"Try again"` →
  `ShowAlbumCredits` (album_credits.rs:585-593); no tracks:
  `"No credits for this album."` regular 14 secondary
  (album_credits.rs:485-492).
- Info tab (`info_tab`, album_credits.rs:617-783): column max 752
  (album_credits.rs:49), 24 in from page (album_credits.rs:621).
  `"Album Review"` semibold 16, review `medium 14` lh 20 full text,
  artist/album links semibold+underlined → Open (album_credits.rs:656-739);
  `"(Album review from {source})"` medium 14 (album_credits.rs:741-752);
  `"Additional Credits"` semibold 16 with release roles
  (album_credits.rs:754-775). Same empty/loading/failed handling
  (album_credits.rs:628-640, :693-700). Painted text + screen-reader
  label `"Info"` (album_credits.rs:779-782).

## 12. Artist page

- Hero (`artist_hero_own`, artist.rs:504-551): text at foot of portrait —
  `ARTIST_NAME_TOP = 253` blank (artist.rs:554; comment: 259 under top
  bar, 315 in page at 56, artist.rs:513-514). Name 38-high box, 32-pt
  title font, hover sense + screen label `"Artist: {name}"`
  (artist.rs:516-528). Fans 24-high: `"{compact} fan(s)"` semibold 16
  secondary (artist.rs:529-550); compact count + locale decimal mark,
  own profile uses `fans_label` (`"{count} fan(s)"` plain count,
  artist.rs:2144-2154; `followers_label`, artist.rs:474-494).
- Bio (`artist_bio`, artist.rs:560-618): 4 under fans, ≤680 wide,
  `semibold 16` lh 24 at 80 % white, max 2 lines + ellipsis
  (artist.rs:589-599); links underlined → open artist/album
  (artist.rs:662-700, :632-643); `"Read more"` semibold 16 →
  `Dialog::ArtistBio` (artist.rs:605-615). No bio → 0 height
  (artist.rs:561-563).
- Actions (`artist_actions`, artist.rs:891-1029): controls 92 under fan
  count minus bio height, min 16 (artist.rs:896, :1032); 40 below
  (artist.rs:1028). Pills Play (`"Play"`/`"Starting…"`)/Shuffle
  (`"Shuffle"`) 160 wide or per fit; right: Follow/Following (Plus cyan
  when following — `"Follow"`/`"Following"` artist-context,
  artist.rs:1008-1020, colours palette.accent/text), Artist radio
  (`"Artist radio"` → `Open(Radio)`, artist.rs:994-1006), Share
  (`"Share"` → share popup, artist.rs:978-992), More (`"More"` → artist
  menu, artist.rs:964-977). Narrow: Follow + More only (artist.rs:897-906
  + `header_fit`). Pending play disables (artist.rs:915, :929).
- Top Tracks (artist.rs:53-208): 19-pt heading 26 high + `"View all"` →
  `Open(ArtistTopTracks)` when >5 (artist.rs:59-117; colour fades
  secondary→text 0.3 EASE, artist.rs:93-100). 16 below heading. Rows:
  54 high, numbered display 1–5, cover, no `#`, album shown
  (artist.rs:138-164); header via `table_header`; BPM/KEY columns when
  analysed (artist.rs:137, :190-195). Offline: dimmed 55 %
  (artist.rs:181-184). Empty: `"No popular tracks to show."`
  (artist.rs:198); loading: 5×54 MIX skeletons (artist.rs:200-202);
  failed: `error_row` (artist.rs:203-206). 40 below section
  (artist.rs:208).
- Discography (`discography`, artist.rs:1036-1149): shelves `"Albums"`,
  `"EPs & Singles"`, `"Compilations"`, `"Live albums"`,
  `"Appears on"` (artist.rs:1050-1106), skipped when empty
  (artist.rs:1117-1119). Skeleton shelf while any list loads
  (artist.rs:1108-1113). Card: `"year • kind"` under title, explicit /
  upload marks (artist.rs:1165-1194); play → TogglePlay/PlayContext;
  click → Open(Album); drag source; right-click album menu
  (artist.rs:1195-1221). `View all` only when shelf overflows a row →
  `Open(ArtistSection)` (artist.rs:1120-1140). 40 after each shelf
  (artist.rs:1140).
- Playlists shelf `"Playlists"` (artist.rs:215-245), Videos `"Videos"`
  (artist.rs:247-275), Related `"Fans also like"` (artist.rs:277-338,
  portrait cards), Credits `"Credits"` + `"View all"` when >5 →
  `ArtistSection::Credits` (artist.rs:340-393, table limit 5,
  artist.rs:391). Each shelf 40 spacing (artist.rs:244, :275).
- Loading page: name/fans/bio skeletons (artist.rs:400-405) then
  controls skeleton or disabled actions (artist.rs:419-424), 40, heading
  skeleton, 16, 5 track skeletons (artist.rs:425-429); offline →
  `"You're offline"` + `"Tidalfast will reconnect automatically when
  your connection returns."` (artist.rs:407-417). Failed: hero if
  preview + offline empty or disabled actions + `error_row`
  (artist.rs:431-458).
- Top Tracks full page (`top_tracks`, artist.rs:1295-1397): 14 top gap,
  32-high 27-pt title `"Top Tracks"` / own `"Uploaded tracks"`
  (artist.rs:1314-1333) + 15-pt artist link → Open(Artist)
  (artist.rs:1335-1340); pills-only actions with Reload
  (artist.rs:1359-1370); full table numbered, album shown
  (artist.rs:1371-1396).
- Section pages (`section`, artist.rs:1401-1618): 27-pt title per
  section (`"Albums"`, `"EPs & Singles"`, `"Compilations"`,
  `"Live albums"`, `"Appears on"`, `"Videos"`, `"Fans also like"`,
  `"Playlists"`, `"Credits"`, artist.rs:1408-1418) + artist link;
  grids via `virtual_collection_cards` (album 102 / artist 74 text
  heights, library.rs usage pattern) or track table (Credits) or video
  grid; footer handles loading/error/empty + near-end loading
  (artist.rs:1606-1617; empty copy `"No popular tracks to show."`,
  artist.rs:1615).

## 13. Artist sticky header

- Pinned once big header scrolled away: `STICKY_AFTER = 440.0`
  (artist.rs:1638), fade via `HEADER` (name only — motion module,
  artist.rs:1645-1650). Bar: translucent, cover wash + 62 % window veil,
  1-pt white-18 bottom line; blocks pointer (artist.rs:1689-1715).
  Inner padding `PAGE_PADDING` (value out of slice, artist.rs:1716).
- Left: 20 gap? spacing 16; portrait cover + bold-20 name + semibold-12
  fans (own: `"2 fans"`-style via `fans_label`), hidden when narrow
  (artist.rs:1735-1794; fit in sticky.rs). Right (right-to-left): Play,
  Shuffle, Follow/Following, Artist radio, Share, More; captions drop,
  then Share, then title (artist.rs:1796-1901; `fit`, sticky.rs:184-240).
  Own profile variant: More/Share/Edit + Play/Shuffle only with uploads
  (artist.rs:1722-1731, :1805-1827). Buttons → same actions as §12
  (TogglePlay, ShufflePlay, ToggleSaved, Open(Radio), share/more
  popups, artist.rs:1835-1899). Pinned-bar button tooltips/labels:
  `"Play"`, `"Shuffle"`, `"Follow"`/`"Following"`, `"Artist radio"`,
  `"Share"`, `"More"` (artist.rs:1663-1678).

## 14. Artist backdrop

- `backdrop` (artist.rs:1228-1282): portrait 575 square ×3 side by side
  centred (artist.rs:1291, :1250); image at 575 px
  (artist.rs:1229-1236); base fill `#0c0c0c` 40 % → page colour vertical
  gradient (artist.rs:1243-1249); middle copy dimmed 20 %, sides 60 %,
  each 480-high veil fading to page colour (artist.rs:1251-1276);
  copies 615 high, shifted −20 y (artist.rs:1253-1254). Out-of-range
  copies skipped (artist.rs:1255-1257). No text, no interaction;
  not drawn without artist image (artist.rs:1234-1236).

## 15. Biography / reader dialog

- Shared reader (`reader_dialog`, artist.rs:801-889): 24-high row with
  `"Close"` icon button → CloseDialog (artist.rs:814-831); 80 avatar
  (round 40 artist / 2 album, artist.rs:833-842) + name `medium 14` +
  subtitle `medium 14 secondary` (`"Biography"` for artists,
  artist.rs:777) with 16 gap, 12 below (artist.rs:843-857); body scrolls
  (max 82 % window − chrome, min 120, artist.rs:861), paragraphs
  `medium 14` lh 20 with links → open + CloseDialog
  (artist.rs:866-884); source line (`"Artist bio from {source}"` /
  `"(Album review from {source})"` on credits side) `medium 14
  secondary` (artist.rs:885-888, :780-783).
- Artist bio dialog (`bio_dialog`, artist.rs:735-785): loading → 24 +
  spinner 32 + 24 (artist.rs:746-750); no bio → CloseDialog + toast
  `"No biography for this artist"` (artist.rs:753-757).

## 16. Own artist profile

- Detected via `own_artist_id` (artist.rs:36-45). Differences: fans via
  `fans_label` (artist.rs:531-534, :2144-2154); bio or `"Add bio"` link
  → `OpenUrl(edit_profile_url)` (artist.rs:2157-2171, :2061-2063);
  controls Edit/Share/More, no Follow/radio; Play/Shuffle only with
  uploaded songs (artist.rs:2173-2237); Report omitted (artist.rs:2265-2267).
- Body (`own_profile`, artist.rs:2332-2397): `"Albums"` shelf, `"Uploaded
  tracks"` heading + View all (→ ArtistTopTracks) + 5-row table,
  `"Playlists"` shelf; empty → User icon + `"Your profile is empty"` /
  `"Start creating playlists, adding your social profiles, or uploading
  a track."` (artist.rs:2335-2350); loading → shelf skeleton
  (artist.rs:2337).

## 17. Home page

- Offline (home.rs:19-40): centred WifiOff 54 dim + 16 +
  `offline_title` bold 28 + 8 + `offline_hint` regular 14 secondary
  (exact strings live in downloads module — not determined in slice).
- Feed column ≤1500 (1540 w/ padding), ≤92 % window minus sidebar
  (240 or rail width — rail value out of slice), centred, 40 between
  blocks (home.rs:41-49). Themed feed card variant caps width
  (home.rs:53-55).
- Tabs (`tabs`, home.rs:113-132): `"For you"` / `"Staff Picks"` /
  `"Uploads"` (labels home_feeds.rs:50-56; tabs list home_feeds.rs:22,
  `visible_tabs` home_feeds.rs:25-28 — Uploads hidden by setting,
  home.rs:88-90). `14/22 medium`, 16 apart, active white + 2-pt
  underline, grey rest, hairline under (home.rs:110-112). Click sets
  `home_tab` (home.rs:127-131); Staff Picks/Uploads render feeds
  instead of For-you blocks (home.rs:93-96).
- Shortcut tiles (`quick_access`, home.rs:272-480): 3-column grid, gap
  8 (home.rs:275-279). Source: feed `SHORTCUT_LIST` module, else first
  6 library playlists; loading → nothing (home.rs:156-186). Tile 60
  high (home.rs:148), radius 6 (home.rs:350), cover 44 (8 in, radius 2;
  round for artists) (home.rs:150, :317-371). Title `semibold 12`,
  subtitle `regular 12` (secondary); single-line clips
  (home.rs:385-414). Subtitles: `"Created by me"` /
  `"Created by {owner}"` / `"Playlist"` / mix subtitle / artist names /
  `"Artist"` (home.rs:188-270). Hover: fill fades (`0.2s`, colours
  `nav_hover`/`#1c1c1c`, home.rs:306-314); play circle 32 appears
  (white on `#dddddd`, black glyph, `PlayFilled`/`PauseFilled`,
  `"Play"`/`"Pause"`) → TogglePlay/PlayContext (home.rs:415-458).
  Click tile → Open page; right-click → context menu
  (home.rs:460-476). Videos in shortcut module skipped (home.rs:268).
- TIDAL shelves (home.rs:483-546): loading → 3 skeleton shelves
  (home.rs:487-493); failed → `"For you"` shelf + `error_row` to Home
  (home.rs:495-507); shortcuts layout skipped (grid is at top,
  home.rs:511-514); pending shelf holds place (home.rs:515-522);
  `"View all"` → explore path (home.rs:523-544).
- Cards (`tidal_card`, home.rs:617-755): video → video shelf card
  (home.rs:629-631); circular artist covers with playing state
  (home.rs:671-700); detailed variant adds meta (track count via
  `tracks_and_time` / year) + 102 text (home.rs:555-566, :613);
  play/click/drag/right-click as tiles (home.rs:725-754).
- Recently played (home.rs:757-842): dedup by id, 16 max; loading/failed
  use `"Recently played"` shelf + skeleton/`error_row` (home.rs:759-783);
  empty → nothing (home.rs:790-792). Click album → Open(Album); play →
  PlayUris single (home.rs:810-822); right-click item menu
  (home.rs:823-839).
- Top artists (home.rs:844-923): `"Your top artists"` + `"Artist"`
  subtitle, portrait cards; same loading/failed/empty pattern
  (home.rs:846-873); play toggles context (home.rs:892-902).
- Track lists (home.rs:954-1056): loading → linked title + 48-row
  PLAYLIST skeletons (home.rs:965-983); failed → title + `error_row`
  (home.rs:985-990); empty → nothing (home.rs:992-994). Title `bold 17`
  link → page (home.rs:995-1001). Rows numbered w/ cover + album
  (home.rs:1005-1027). `"Your top tracks"` limit 10 + `"Show more top
  tracks"` → TopSongs (home.rs:1037-1050); `"Recommended for you"`
  limit 20 (home.rs:1052-1056).

## 18. Home Staff Picks / Uploads tabs

- `show` (home_feeds.rs:69-113): loading → 3 skeleton shelves
  (home_feeds.rs:80-85); failed → `error_row` to Home
  (home_feeds.rs:73-78); shortcuts skipped (home_feeds.rs:89-91);
  pending holds place (home_feeds.rs:92-98). Layouts: promos →
  Featured; `Compact` → song grid; else card shelf (home_feeds.rs:99-111).
- Shelf heading (home_feeds.rs:117-178): title + optional `"View all"`,
  optional ⓘ 16 with subtitle tooltip (home_feeds.rs:135-159),
  optional subtitle `regular 14 secondary` 22 high (home_feeds.rs:160-176).
- Compact song grid (home_feeds.rs:201-242): rows 72, cover 56, ≤3
  columns ≥200 wide, gap 32 (home_feeds.rs:31-40); columns by width
  (home_feeds.rs:43-45); max 3 rows, fill down columns first
  (home_feeds.rs:219-239). Song cell: cover radius 2; hover black-140 +
  PlayFilled 18 (home_feeds.rs:287-297); title `semibold 14`
  (accent if current) + explicit `E` badge + mark icons + upload arrow
  (home_feeds.rs:299-330); artists `regular 14 secondary`
  (home_feeds.rs:331-345); `"…"` white-35 % → text on hover
  (home_feeds.rs:346-355). Click → `PlayUris` at position; `…` and
  right-click → item menu (home_feeds.rs:357-373). `E` badge:
  radius 4, dark `#e6e6e6`/`#101010` else secondary/window, `bold 10
  "E"` (home_feeds.rs:376-393).
- Featured promos (home_feeds.rs:448-585): Module (250 boxes, gap 24) /
  Feed (300 cards, gap 16, 1–8 across) with arrows when overflowing
  (home_feeds.rs:396-443); image aspect 550×400, radius 4, skeleton
  fallback, hover black-40 (home_feeds.rs:47, :519-538); kicker caps
  `semibold 10` accent tracking 1.2 (home_feeds.rs:540-558); title
  `semibold 18` 1–2 lines, text `semibold 14 secondary` ≤2 lines
  (home_feeds.rs:498-576); heights per line counts
  (home_feeds.rs:483-491). Click → item page / explore path / URL /
  video plays with `"Home"` from (home_feeds.rs:589-618).

## 19. Search

- Pills row (search.rs:26-53, :196-247): 15 top gap (`HERO_TOP+1`,
  search.rs:27); order Top results, Profiles, then Tracks/Albums/
  Playlists as ranked hits show them (uploads count as tracks,
  Uploads follows Tracks), Videos last (search.rs:295-339). 40-pt
  pills (room 12 for scrollbar, search.rs:189-191), gap 8, horizontal
  wheel+drag scroll, cut at padding, no arrows (search.rs:34-43,
  :202-217). Lit only for non-All filter (search.rs:221-224).
  `data-test` names `search-pill-top/tracks/artists/albums/playlists/
  uploads/videos` (search.rs:177-187); exact visible labels live in
  `SearchFilter::label` (model module — not determined in slice).
  Hairline white-20 1 px, 24 above (12 row room) + 8 below
  (search.rs:49-53). Offline mode → `"Search needs a connection. Turn
  off offline mode to search TIDAL."` (search.rs:74-79). Loading keeps
  old results + 6 skeleton rows 84/64 (search.rs:84-99); errors via
  `error_row` (search.rs:89-107). `"Did you mean {query}?"` link →
  `Search(suggestion)` (search.rs:249-293; shown unless equal
  ignoring case/trim, search.rs:165-174). No results →
  `"No results for “{query}”"` + `"Check the spelling, or try fewer
  words."` (search.rs:115-125). `"Go to genre"` card 66 high radius 4
  white 22→36 hover, genre + go lines (search.rs:341-394) →
  `Open(Shelf)` (search.rs:385-392).
- Top results (`all`, search.rs:487-726; row search.rs:742-931): rows
  80 high / 84 apart, radius 8 hover white-26 (search.rs:737-770);
  64 image 8 in (round 32 profiles, else 3) (search.rs:771-781); hover
  black-100 veil + PlayFilled 16 (search.rs:782-794). Title `semibold
  14` + explicit/AI badges + upload arrow (search.rs:815-844);
  second line `"Kind · names"` (artist links clickable),
  `semibold 14 #afafb6` (search.rs:846-880); album year caps 10
  tracking 1.2 (search.rs:881-897). Blocked (explicit/AI filter):
  greyed, no play (search.rs:823-827, :909-915). Click → Open page /
  PlayUris / video URL (search.rs:909-916); right-click → item menu;
  video row has no menu (search.rs:917-930). Kinds `"Album"`,
  `"Track"`, `"Playlist"`, `"Video"`; artist rows kindless
  (search.rs:502-505). Playlist meta `"{count} track(s)"` caps;
  video meta duration (search.rs:695-720).
- Filtered views: Songs/Uploads → `"Tracks"` section + full track rows
  (search.rs:974-1025); Artists → `"Artist"` portrait cards; Albums →
  `"year • artists"` cards; Playlists → `"By {owner}"`/`"Playlist"`
  cards; Videos → 16 gap + video grid from `"Search"`
  (search.rs:1027-1196). All cards: play toggles context, click opens,
  drag source, right-click menu (search.rs:1039-1066, :1098-1126,
  :1158-1185).
- Recent (search.rs:396-439): offline+empty → offline blank with
  `"Search needs a connection…"` / `"Connect to the internet to search
  tracks, artists, and playlists."` (search.rs:400-414); empty →
  Search icon + `"Search TIDAL"` / `"Find tracks, artists, albums, and
  playlists."` (search.rs:415-424); else ≤10 rows + `"Recent Searches"`
  header (see dropdown) in ≤680 column (search.rs:425-439).
- Dropdown (search.rs:1364-1485): while field focused; field-width,
  17 under pill (search.rs:1261-1262, :1311-1317); frame themed popup
  bg, 1-pt white-10 stroke, radius 12, margin 8, shadow `[0,8]/24`
  (search.rs:1405-1421); height = rows capped above player bar +12
  margin (search.rs:1247-1262). `↑/↓` walk rows, wrap to typed text;
  `Enter` takes highlighted; `Esc`/outside-click closes
  (search.rs:1289-1308, :1373-1384, :1469-1480). Rows: `"Recent
  Searches"` bold 15 header + 24 clear circle → `ClearRecentSearches`
  (search.rs:1524-1564); recent item 72 / cover 48 (round 24 artist,
  else 4), title bold 14, `"Kind · names"` semibold 14 `#afafb6`
  (artist: name only), click/Enter → RememberOpened + Open/Play/URL
  (search.rs:1605-1673, :1568-1603); suggestion 56: grey circle 14 +
  glyph, matched part secondary / rest text (search.rs:1677-1745),
  click → `Search`; direct hit 72 as condensed top-result + `"…"`,
  artist names as overlay links, queueing remembers entry
  (search.rs:1749-1988). Recent limits: 10 empty field / 3 typed,
  16 hits max (search.rs:1215-1227, :1330-1337).

## 20. Library grids (My Collection)

- Pages `Albums` / `Artists` / `Playlists` / `Mixes & Radio`
  (library.rs:25-56): titles `"Albums"`, `"Profiles"`,
  `"Playlists"`, `"Mixes & Radio"`; empties `"No saved albums"` /
  `"Saved albums appear here."`, `"No followed artists"` /
  `"Followed artists appear here."`, `"Playlists"` /
  `"Create a playlist"`, `"No mixes yet"` /
  `"Mixes and radios you add to your collection appear here."`;
  filters `"Filter albums"`, `"Filter profiles"`, `"Filter playlists"`
  (none on Mixes) (library.rs:28-56).
- Layout: 14 top, 32-high 27-pt title, `"…"` 24 button 16+12 after
  title centred on line (library.rs:57-70; page_options.rs:57-86,
  tooltip `"More"`, white-60 → text hover). 32 below title, filter,
  36 below filter (library.rs:73-82). Cards via
  `virtual_collection_cards` with text heights 102 / 74 / 102 / 111
  (library.rs:15-20). Album card: artists + year + marks; artist:
  round, name only; playlist: creator + caps count; mix: subtitle ≤2
  lines (library.rs:98-133, :167-198, :241-292, :343-378). Play button
  toggles context, click opens, drag source, right-click menu
  (library.rs:428-449 + per-card call sites).
- States: offline+empty → WifiOff empty (library.rs:300-311, :465-476);
  Playlists filter-no-match → `"No matching playlists"`
  (library.rs:296-298); loading → collection skeleton
  (library.rs:326-328, :479); failed → `error_row`
  (library.rs:322-325, :481-483); empty → icon empty
  (library.rs:484-486); near-end auto-loads more (library.rs:487).
  Sort needing whole list triggers `LoadMore` (library.rs:419-425).

## 21. Page options ("…" sort menu)

- Button (page_options.rs:57-86): 24 square, 16+12 after title,
  white-60 → text hover, focus ring, tooltip `"More"`, cursor hand →
  popup menu.
- Menu (page_options.rs:88-130): Albums/Artists/Mixes → sort choices
  directly; Playlists → `"Create playlist"` → `Dialog::CreatePlaylist`,
  `"Create folder"` → `Dialog::FolderName`, `"Sorting"` submenu with
  choices. Choice → `SetPageSort`. Labels (page_options.rs:41-53):
  `"Created date"` (playlists added), `"Date added"`, `"Alphabetical"`
  (playlists name), `"A-Z"`, `"Updated date"`, `"Artist"`,
  `"Release date"`, `"Mix type"`. Choices per shelf
  (page_options.rs:362-382): Albums 4, Artists 2, Mixes 3, Playlists 3.
  Filtering: album name/artist, artist name, mix none, playlist
  name/owner (page_options.rs:161-252); non-Added sorts need whole list
  (page_options.rs:151-153).

## 22. Collection sticky bar

- `sticky.rs:show` (sticky.rs:249-352): pinned when controls bottom <
  page top (sticky.rs:242-245); fades via `HEADER` (name only — motion
  module, sticky.rs:257-268). Bar 88: 64 cover + 12 above/below
  (sticky.rs:25-27). Blocks pointer (sticky.rs:273-278). Fill window +
  dark-only blurred cover wash (450-high area, 0.4) + 10-pt
  black-90/28 → transparent gradient (sticky.rs:292-310).
- Identity (sticky.rs:371-477): 64 cover radius 4 (round when hero
  round), themed scale/translate support (sticky.rs:359-368); title
  `bold 20` (+ colour override) + byline (avatar 20, `semibold 14`,
  link 80 %) centred on cover (sticky.rs:423-476); hidden when narrow
  (sticky.rs:418-420).
- Buttons right-to-left: More, Share, Credits (album), Save as playlist
  (radio), Edit + Public/Private (own), Add/Added, Shuffle, Play
  (sticky.rs:479-581) with captions `"More"`, `"Share"`,
  `"Credits"`, `"Save as playlist"`, `"Edit"`, `"Public"` /
  `"Private"`, `"Add"`/`"Added"`, `"Shuffle"`, `"Play"`/`"Pause"`/
  `"Starting…"` (via `play_face`). Fit (sticky.rs:184-240): labelled
  68 → icon-only 44 → drop Share → drop title (`MIN_TEXT = 140`,
  `SNUG = 36`, `GAP = 8`); icon-only buttons close to 36 before title
  clips; squashed to 28 min. Pills-only (Tracks) = Play + Shuffle
  (sticky.rs:107-130).

## 23. Scroll anchor (invisible)

- No drawn surface (scroll_anchor.rs:1-15). `begin` / `block(top,
  bottom, acted)` / `settle` / `finish` keep the in-view block in place
  across height changes (content above grows/shrinks) and restore tab
  scroll positions (scroll_anchor.rs:67-100, :106-237). Threshold
  `EPSILON = 0.5`, up to `PASSES = 3` redraws (scroll_anchor.rs:21-24).
  Anchor: acted block first, then below, then above nearest; only
  in-view blocks; no shift at page top (scroll_anchor.rs:147-177).
  No strings, colours, motion curves; not determined: exact host
  wiring (caller side).

## 24. Backdrop filter (invisible effect)

- No TIDAL strings; purely visual GPU effect (backdrop.rs:1-23).
  `Backdrop::parse`: `none` / `blur(0)` / `brightness(1)` → no-op
  (backdrop.rs:84-94). Drawn only with OpenGL 3 / GLES 3 (`available`,
  backdrop.rs:48-59); otherwise brightness folded into fill + opaque
  blur stand-in (backdrop.rs:20). Effect: copy window under box, halve
  while wide, separable Gaussian (≤16 taps, σ>3 worked smaller;
  backdrop.rs:33-39, :438-470), colour functions in order, composited
  inside rounded corners at painter opacity (backdrop.rs:472-627).
  Only themed boxes with a backdrop filter add a callback
  (backdrop.rs:96-128). No interaction.

## 25. Cover tilt (now-playing effect)

- No text; effect on whatever is painted while guard lives
  (cover_tilt.rs:1-16, :175-233). `perspective: 1000px`, max 5°/axis,
  lean grows centre → 15 % edge band then fades across band
  (cover_tilt.rs:22-28, :94-100). Spring back stiffness 200 / damping
  30 (cover_tilt.rs:29-30); reduced-motion disables
  (cover_tilt.rs:195-216). Glare: white radial `.15 → 0` at 0/10/20/35/
  50/65/80 % (cover_tilt.rs:37-45), centred opposite pointer, 16-grid
  mesh (cover_tilt.rs:378-408). Covers subdivided 8-grid; shadows
  follow tilt (cover_tilt.rs:278-362). Edge: 1-px white-18 inset line
  (cover_tilt.rs:261-274). Hover-tracked 0–1 pointer mapping
  (cover_tilt.rs:196-206). Not in this slice: which cover hosts it
  (now-playing surface lives outside slice).

---

## Index

| Surface | File | Lines | Purpose |
|---|---|---|---|
| Collection hero header | collection.rs | 118-350 | Album/playlist cover + title + byline + meta |
| Stacked narrow playlist hero | collection.rs | 597-712 | Centred 192-cover header < 600 pt |
| Hero cover (shadow/liked/video) | collection.rs | 386-483 | 240 art, radius 2, black-102 shadow |
| Byline + Add collaborator | collection.rs | 509-591 | Owner avatar, linked names, invite button |
| Quality badge MAX/HIGH/LOW | collection.rs | 805-872 | 22-high tier badge after meta |
| Actions row pills + buttons | collection.rs | 894-1345 | Play/Shuffle + Add/Share/More/Credits/Edit/Download |
| More/Share/Refresh menus | collection.rs | 1421-1469 | Header overflow menus |
| Download toggle + ring | collection.rs | 1484-1573 | Keep/remove collection, progress ring |
| Playlist filter field | collection.rs | 1054-1112 | 42-high radius-12 filter with glyph |
| Track table | collection.rs | 2189-3040 | Virtual rows, volumes, sort, select, dnd |
| Playlist page | collection.rs | 3528-3760 | Hero + filter + table + recommendations |
| Album page | collection.rs | 3762-3974 | Hero + volumes table + copyrights + shelves |
| Liked Songs page | collection.rs | 4224-4335 | Cover-less Tracks + Added column |
| Downloaded page | collection.rs | 4340-4446 | Offline store usage + tracks |
| Top Songs page | collection.rs | 3457-3526 | Four-week top tracks list |
| Recommended songs | album_extras.rs | 38-135 | Editable-playlist suggestions + refresh |
| Album shelves | album_extras.rs | 335-428 | Other/More/Related shelves with View all |
| Credits page + tabs | album_credits.rs | 51-182 | Inset page, Credits/Info tabs |
| Credits cards grid | album_credits.rs | 470-582 | Per-song role cards with menus |
| Info tab (review) | album_credits.rs | 617-783 | Album Review + Additional Credits |
| Artist hero + bio | artist.rs | 504-618 | Name, fans, 2-line bio + Read more |
| Artist actions | artist.rs | 891-1029 | Play/Shuffle/Follow/Radio/Share/More |
| Top Tracks section | artist.rs | 53-208 | 5 numbered rows + View all |
| Discography shelves | artist.rs | 1036-1149 | Albums/Singles/Comp/Live/AppearsOn |
| Playlists/Videos/Related/Credits | artist.rs | 215-393 | Secondary artist shelves |
| Bio/reader dialog | artist.rs | 735-889 | Biography/review overlay |
| Own profile | artist.rs | 2049-2397 | Uploader's albums/tracks/playlists, Add bio |
| TopTracks + section pages | artist.rs | 1295-1618 | Full-page lists and card grids |
| Artist sticky header | artist.rs | 1638-1902 | Pinned bar after 440 pt scroll |
| Artist backdrop | artist.rs | 1228-1291 | Triple-portrait 480-high wash |
| Home page + tabs | home.rs | 17-132 | Feed column, offline, For/St …/Uploads |
| Shortcut tiles | home.rs | 147-480 | 3-col 60-high quick access grid |
| TIDAL shelves + cards | home.rs | 483-755 | Feed shelves, standard/detailed cards |
| Recent/Top/Recommendations | home.rs | 757-1056 | History, artists, track lists |
| Staff Picks/Uploads feeds | home_feeds.rs | 69-113 | Tab feed dispatcher + headings |
| Compact song grid + row | home_feeds.rs | 201-393 | 72-row songs with E badge and … menu |
| Featured promo cards | home_feeds.rs | 448-618 | Editorial wide cards with kicker |
| Search pills + states | search.rs | 17-161 | Filter pills, did-you-mean, genre, empty |
| Top-result rows | search.rs | 487-931 | Mixed 80-high ranked rows |
| Filtered search views | search.rs | 974-1196 | Songs/artists/albums/playlists/videos |
| Recent searches page | search.rs | 396-439 | ≤10 opened items + header |
| Search dropdown | search.rs | 1364-1988 | Recent/suggestion/hit rows, keyboard |
| Library grids | library.rs | 25-401 | Albums/Profiles/Playlists/Mixes cards |
| Library footer/states | library.rs | 451-488 | Loading/error/empty/more |
| Page options menu | page_options.rs | 55-130 | … sort/create menu + labels |
| Sort/filter logic | page_options.rs | 150-252 | Per-shelf orders and matching |
| Sticky collection bar | sticky.rs | 249-352 | Pinned cover+title+actions bar |
| Sticky fit + identity | sticky.rs | 162-477 | Responsive button rules, cover/title |
| Scroll anchor | scroll_anchor.rs | 67-237 | Invisible scroll-position keeper |
| Backdrop filter | backdrop.rs | 84-128 | GPU blur/recolour behind themed boxes |
| Cover tilt | cover_tilt.rs | 90-276 | 5° perspective lean + glare on cover |
