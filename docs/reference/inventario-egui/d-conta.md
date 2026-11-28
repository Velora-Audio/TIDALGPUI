# TidalFast egui inventory — slice D (conta): login, profile, settings, equalizer, blocked, downloads, save_later, activity, explore, feed, uploads, purchases, videos, now_playing_video, release_notes, update

Conventions: every fact ends with `file:line`. Codebase root: `labs/TidalFast/src/ui/`. Motion durations/curves live in `crate::motion::tidal::*` and `crate::motion::Transition`, whose numeric values are outside this slice → reported as "not determined". Out-of-scope theming (`theme_*`, `anchor_look`, `css_motion`, `motion_events`, Luna/plugin DOM paint helpers) is noted only where the slice calls it to decide what is drawn.

---

## 1. Login — sign-in screen, idle state (`login.rs:12`)

- Full-window `CentralPanel` filled `Color32::BLACK`; palette forced to `Palette::dark()` regardless of app theme (`login.rs:17-20`).
- Window-drag rect: on macOS only top strip `TOP_BAR_HEIGHT + titlebar_inset`; otherwise whole rect (`login.rs:23-34`).
- Centered column `COLUMN_WIDTH = 340.0`, clamped to `rect.width() - 48.0` (`login.rs:35`, `login.rs:201`); column vertically centered slightly above middle: `add_space((height - measured)/2 - 16, min 24.0)` (`login.rs:68`).
- Item spacing `8.0` inside scroll (`login.rs:66`); scroll id `"login-scroll"`, `auto_shrink [false,false]` (`login.rs:61-63`).
- Draw order: 56px-high logo slot (`login.rs:71`), `theme::logo(..., 56.0, palette.text)` (`login.rs:72`), gap 20 (`login.rs:73`), heading "Log in to Tidalfast" 24px bold centered (`login.rs:156`, `login.rs:203-213`), gap 14 (`login.rs:157`), white pill "Log in" 48px high full column width (`login.rs:162-164`, `login.rs:218-256`), quiet text button "Log in with Max (hi-res)" (`login.rs:165-171`, `login.rs:259-283`).
- Failed sign-in: `theme::text(message, regular 13.0, palette.danger)` + gap 4 above the pill (`login.rs:158-161`); shown only when `AuthStatus::Failed` (`login.rs:158`).
- Click "Log in" → `Action::SignIn(SignInKind::Lossless)` (`login.rs:163`); click "Log in with Max (hi-res)" → `Action::SignIn(SignInKind::Max)` (`login.rs:170`).
- State crossfade: `motion::appear(ctx, ("login-state", state), tidal::CONTENT)` applied as `ui.set_opacity(fade)` (`login.rs:51-56`); numeric duration/curve not determined.
- Colours: black bg, `palette.text` logo/heading, `palette.danger` error, pill `palette.primary_fill` + `palette.on_primary()` label (`login.rs:242-252`).

## 2. Login — device-code waiting state (`login.rs:75-101`)

- Shown when `AuthStatus::WaitingForCode { code, url }` (`login.rs:75`); heading "Waiting for you to approve in your browser" (`login.rs:80`).
- Code rendered `theme::text(code, bold 40.0, palette.text)` (`login.rs:83`), gap 12 (`login.rs:82`), spinner 20px (`login.rs:85`), gap 16 (`login.rs:86`).
- Link "Didn't open? Open the sign-in page again" (`login.rs:89`), regular 13.0 `palette.secondary`; click → `ctx.open_url(new_tab(url))` (`login.rs:95`).
- Text button "Cancel" (`login.rs:98`) → `Action::CancelSignIn` (`login.rs:99`).
- Layout gaps: 12 after heading, 12/16 around spinner as above (`login.rs:82-86`); then gap 8 before Cancel (`login.rs:97`).

## 3. Login — redirect-paste state (`login.rs:102-144`)

- Shown when `AuthStatus::WaitingForRedirect { url }` (`login.rs:102`); heading "Paste the address from your browser" (`login.rs:107`).
- Single-line `TextEdit`, size `[column_width, 48.0]`, hint `"https://tidal.com/android/login/auth?code=…"` (`login.rs:114-121`), vertical center, symmetric margin 18 horizontal (`login.rs:118-119`), temp state id `"login-pkce-redirect"` (`login.rs:110-113`).
- Pill "Continue" full width (`login.rs:123`); effective only when trimmed input non-empty (`login.rs:124`); click → `Action::SubmitRedirect(pasted)` (`login.rs:127`).
- "Cancel" text button clears field + `Action::CancelSignIn` (`login.rs:129-132`).
- Same "Didn't open?…" link → opens url in new tab (`login.rs:133-142`).

## 4. Login — connecting state (`login.rs:145-154`)

- Shown when no auth-code state but `connecting == true` (`login.rs:45-49`, `login.rs:145`): spinner 24px `palette.text` (`login.rs:146`) + gap 4 (`login.rs:147`) + "Connecting to TIDAL…" medium 15.0 `palette.secondary` (`login.rs:148-153`).

## 5. Login — proxy expander (`login.rs:174-197`, `login.rs:285-352`)

- Link "Proxy Settings" regular 12.5 `palette.dim`, toggles `bool` temp `"login-proxy-open"` (`login.rs:174-188`); when open, gap 8 then `proxy_fields` (`login.rs:189-192`).
- `proxy_fields`: mode soft-buttons row for each `ProxyMode::ALL`, label via `choice.label(locale)` medium 13.0, +24px text padding each, 6px gaps, centered (`login.rs:289-320`); selected = `app.settings.proxy_mode == choice` (`login.rs:310`); click non-manual → `Action::ProxyEdited` + `Action::ApplyProxy`, marks settings dirty (`login.rs:313-318`, `login.rs:345-351`).
- Manual mode → `widgets::proxy_manual_form(host/port/username/password)` (`login.rs:323-331`); any change → `Action::ProxyEdited` + dirty (`login.rs:345-348`); scope note (`login.rs:335`); "Apply settings" pill → `Action::ApplyProxy` (`login.rs:338-342`, `login.rs:350-351`).
- Test-only guarantee: proxy link centered under sign-in; expanded content reachable by scrolling in a 760×520 window (`login.rs:354-448`).

## 6. Login — pill button component (`login.rs:217-256`)

- Size `[width, 48.0]`, `Sense::click` (`login.rs:224`); label semibold 16.0, galley no-wrap (`login.rs:221`); fill rounded `rect.height()/2` (`login.rs:247`).
- Press: `motion::press_scale(ctx, response, 1.0, tidal::PILL_PRESS_SCALE)` (`login.rs:229-234`); hover fill blend `primary_fill(false)→primary_fill(true)` over `Transition(0.2, LINEAR)` (`login.rs:236-246`); durations: 0.2s stated, curve LINEAR (`login.rs:240`).
- Accessibility label Button + focus ring (`login.rs:225-227`, `login.rs:254`).

## 7. Login — quiet text button component (`login.rs:259-283`)

- Size `[galley.x + 32, 40.0]` (`login.rs:264`); label semibold 15.0 (`login.rs:263`); colour animates `secondary→text` on hover via `tidal::HOVER` (`login.rs:270-277`); focus ring (`login.rs:281`).

## 8. Profile page — loaded (`profile.rs:20-146`)

- Top gap `collection::HERO_TOP` (`profile.rs:38`); fade-in `skeleton::fade_in(ui, ("profile", id))` (`profile.rs:37`).
- Picture: `PICTURE = 240.0` (`profile.rs:17`); 160.0 when `available_width ≤ 720.0` (`profile.rs:39-43`); row allocated `[width, size]` (`profile.rs:44`); image request `art_px(size)` (`profile.rs:57`); drawn round (`size/2` radius) via `paint_themed_cover`, fallback `Icon::User` (`profile.rs:52-63`).
- Name beside picture, vertically centered: bold 32.0, 1 line max, `row.right() - left` width (`profile.rs:83-95`); block math `40.0 + 30.0 if counts` (`profile.rs:80`); name y then `y += 50.0` (`profile.rs:96`).
- Counts row: each `"<n>"` bold 14.0 text + 6px gap + label semibold 14.0 secondary + 20px gap (`profile.rs:97-113`); labels "Followers" / "Following" via pgettext (`profile.rs:66-75`); only non-None counts shown (`profile.rs:76-79`).
- "My Activity" pill row (own profile only, `app.user_id() == Some(id)`): gap 48, horizontal `widgets::tidal_pill("My Activity")`, click → `Action::Open(Page::MyActivity)` (`profile.rs:115-127`); gap 48 after (`profile.rs:127`).
- "Playlists" section header (no View-all link) + gap 16 (`profile.rs:129-130`); grid of playlist cards via `home::tidal_card(..., true)` (`profile.rs:139-145`); empty → subtle "No public playlists yet." (`profile.rs:131-137`).
- Colours: `palette.text` name/numbers, `palette.secondary` count labels (`profile.rs:83-113`).

## 9. Profile — loading / error (`profile.rs:22-36`)

- `NotLoaded|Loading` → `skeleton::loading(("profile", id))` + `skeleton::page_header(..., true)` + `skeleton::collection_grid(..., 1, DETAILED_CARD_TEXT, false)` (`profile.rs:30-35`).
- `Failed(message)` → gap `HERO_TOP` + `widgets::error_row(..., Some(Page::Profile(id)))`, returns (`profile.rs:24-29`).

## 10. Settings — page shell: title, tabs, filter (`settings.rs:252-266`, `settings.rs:268-390`)

- Column max `COLUMN_WIDTH = 816.0`, centered (`settings.rs:215`, `settings.rs:253-265`).
- Title "Settings" 28px semibold-ish (`headline_font(28.0)`) top gap 19, then gap 11 (`settings.rs:376-383`).
- Tabs row: General / Playback / Downloads / Account / About (`settings.rs:285-290`); item spacing x 24 (`settings.rs:284`); each tab hit `[galley.x, 35.0]`, label semibold 14.0 (`settings.rs:295-301`); top padding 6 for galley (`settings.rs:315-316`); selected = `tab == choice && filter empty` (`settings.rs:292`); colour blends `secondary→text` (`tidal::ENTER`-based `tab_fade 0.1s`, `settings.rs:304-314`); underline 2px `palette.text`, grows `height .1s` (`settings.rs:317-328`); hairline 1px `palette.hairline()` under tabs (`settings.rs:354-363`); click → switch tab + clear filter (`settings.rs:337-340`).
- Filter at right: `widgets::search_field(..., "Search settings", min(240, avail))` (`settings.rs:342-352`); tab state id `"settings-tab"` (`settings.rs:230`), filter id `"settings-filter"` (`settings.rs:15`); demo override env `TIDALFAST_SETTINGS_TAB` (`settings.rs:240-250`); default tab General (`settings.rs:221-228`, `settings.rs:274-276`).
- First heading gap 44 after tabs (`settings.rs:390`); non-empty filter shows matches from every tab (`settings.rs:385-389`).

## 11. Settings — section card component (`settings.rs:182-212`)

- Heading: 16px semibold, indented 16 from card edge (`settings.rs:188-191`); gap 17 below (`settings.rs:192`).
- Card: fill `widgets::setting_card_fill`, 1px border `setting_card_line`, radius 16 (`settings.rs:198-201`); inner margin x `SETTING_CARD_MARGIN_X`, y `SETTING_ROW_PADDING` (widgets constants, values not determined in slice) (`settings.rs:202-205`); gap 48 before next heading (`settings.rs:211`).

## 12. Settings — Account section (`settings.rs:402-444`)

- Section "Account", visible on Account tab or filter match "Sign out Account" (`settings.rs:402-406`).
- Row: 56px cover `art_px(56.0)` radius 28, fallback `Icon::User` (`settings.rs:412-415`); name semibold 16.0 text (`settings.rs:418`); plan line regular 13.0 secondary (`settings.rs:422-433`): "TIDAL HiFi" / "TIDAL HiFi Plus" / "TIDAL Premium" / "TIDAL {other}" / "TIDAL Free, playback needs a subscription" / "" (`settings.rs:419-432`).
- "Sign out" pill right-aligned (`settings.rs:435-439`) → `Action::SignOut` (`settings.rs:437`).
- Gap 10 after row (`settings.rs:441`).

## 13. Settings — Audio quality (`settings.rs:446-546`)

- Section "Audio quality" on Playback tab (`settings.rs:494`); description: "Max plays hi-res FLAC when you signed in with “Log in with Max (hi-res)” and TIDAL has it." (`settings.rs:474-478`).
- Four radio rows via `quality_choice` (`settings.rs:497-506`): Low — "AAC 96 kbps, the least data" (`settings.rs:450-454`); High — "AAC 320 kbps" (`settings.rs:455-459`); Lossless — "16-bit, 44.1 kHz" (`settings.rs:460-464`); Max — "Up to 24-bit, 192 kHz" (`settings.rs:465-470`); labels via pgettext streaming-quality (`settings.rs:449-470`). Click unselected → set `tidal_quality` + `Action::RestartEngine` (`settings.rs:500-505`).
- "Adaptive streaming" switch — "Automatically adjust audio quality based on your network conditions" (`settings.rs:479-485`) → + `RestartEngine` (`settings.rs:507-526`).
- "Bit-perfect (exclusive mode)" switch — long description about holding device, EQ/normalisation/crossfade off, volume moves device control (`settings.rs:486-492`) → + `RestartEngine` (`settings.rs:527-541`); plus `audio_output::details` below when matched (`settings.rs:542-544`).
- Row visual: 42px click row, hover fill, radio circle (filled 10/4 when selected, 9px 1.5 stroke otherwise), name semibold 14.0 at top+1, detail medium 12.0 at top+25 (`settings.rs:2245-2296`).

## 14. Settings — Video quality (`settings.rs:548-576`)

- Section "Video quality" (`settings.rs:548`); description "Music videos play at this resolution or the closest below. Auto picks the best that fits the window." (`settings.rs:549-555`).
- Options `VideoQuality::ALL`: Auto — "The best that fits the window" (`settings.rs:562-565`), others `other.label()` with empty detail (`settings.rs:566`); same `quality_choice` radio; change → `RestartEngine` (`settings.rs:568-573`).

## 15. Settings — Playback on this computer (`settings.rs:578-817`)

- Status row "Status: {status}" where status ∈ Ready / Connecting / Unavailable / Not signed up (`settings.rs:578-599`, `settings.rs:612-616`); details: "TIDAL plays on this computer." / "Starting playback…" / error text / "Sign in to TIDAL to play music." (`settings.rs:578-599`).
- Status control: "Try again" pill → `RestartEngine` when failed (`settings.rs:675-680`); else "Reconnect" soft button (Refresh icon) when `local_ready` → `RestartEngine` (`settings.rs:680-692`).
- "Normalize volume" switch — "Set the same volume level for all tracks." (`settings.rs:617-620`, `settings.rs:693-705`) → dirty playback (`settings.rs:702-704`).
- "Crossfade" slider row width 300 (`settings.rs:706-739`): value `crossfade_ms/1000`, max `MAX_CROSSFADE_MS/1000`, step 0.5 (`settings.rs:715-724`); value box shows "Off" at 0 else "{s:.1} s" (`settings.rs:135-141`); parser accepts "Off" case-insensitive or strips "s" (`settings.rs:143-149`); disabled when `bit_perfect` (`settings.rs:714`); change → dirty (`settings.rs:732-736`); description "Adjust the length of fading and overlap in between tracks." (`settings.rs:621-627`).
- "Output device" — "The speakers or headphones to play on." (`settings.rs:628-631`); combo "System default" + thread-loaded device names, width 240 (`settings.rs:2069-2112`); skeleton text line while loading (`settings.rs:2100`); change → `OutputDeviceChanged(previous)` + dirty (`settings.rs:2102-2107`).
- "Report plays to TIDAL" switch — history/recommendations explanation (`settings.rs:632-638`, `settings.rs:743-752`) → `Command::SetPlayReporting` immediately (`settings.rs:748-750`).
- "Autoplay" switch — "Keep playing similar content when your queue ends." (`settings.rs:639-642`, `settings.rs:753-758`) → dirty.
- "Gapless playback" switch — "Play tracks without silence between them." (`settings.rs:643-646`, `settings.rs:759-764`) → dirty.
- "Allow explicit content" switch — E-badge explanation (`settings.rs:657-663`, `settings.rs:765-776`); "Allow AI content" switch — AI-badge explanation (`settings.rs:664-670`, `settings.rs:777-781`); both immediate `changed` only.
- Windows-only "Output buffer" 50/100/200 ms pills (`settings.rs:647-654`, `settings.rs:782-798`).
- Footer: dirty → "Apply and restart playback" pill → `RestartEngine`, clears dirty, + note "Restart local playback to apply these settings." (`settings.rs:800-810`); clean → subtle "Playback settings applied." (`settings.rs:811-814`).

## 16. Settings — Blocked row (`settings.rs:819-836`)

- Section "Blocked" on Playback tab (`settings.rs:821`); row "Blocked — View and edit your blocked content." (`settings.rs:822-825`); "View" soft button (`settings.rs:830`) → `Action::ShowBlocked` (`settings.rs:833`).

## 17. Settings — Appearance (`settings.rs:838-1145`)

- "Theme" combo width 200 (`settings.rs:924-962`): options `ThemeChoice::ALL` via `choice.label(locale)` (`settings.rs:939-948`); description "Follow system uses your desktop's light or dark appearance." (`settings.rs:847-853`); change → `Action::SetTheme` (`settings.rs:947`).
- Last row "Player background" picker width `PICKER_WIDTH` (constant value not determined), labels "Color"/"Blur" via pgettext (`settings.rs:913-919`, `settings.rs:964-986`).
- "Language" combo width min(200, avail), height 1000 menu (`settings.rs:2301-2339`): "System" first then each locale native name (`settings.rs:2317-2321`); description "System follows your computer's language. Untranslated text stays in English." (`settings.rs:855-861`); change → `Action::SetLanguage` (`settings.rs:2328`).
- "Colour from album art" switch, macOS only (`settings.rs:997`) — "Use the current cover's colour in the notch player." (`settings.rs:862-868`) (`settings.rs:998-1017`).
- "Interface zoom": "+" / "−" soft buttons, "{pct:.0}%" medium 13.5 (`settings.rs:1018-1047`); step 0.1, clamp 0.5–2.5 (`settings.rs:1029-1038`); applies `set_zoom_factor` + dirty (`settings.rs:1041-1044`); description "Ctrl+Plus and Ctrl+Minus work anywhere; Ctrl+0 resets." / Cmd variant on mac (`settings.rs:869-882`).
- "Use Tidalfast's title bar" switch, only Linux or `windows_controls_visible()` (`settings.rs:886-890`, `settings.rs:946`) → `Action::SetCustomTitlebar` (`settings.rs:1058`).
- "Animated covers" switch — "Play TIDAL's moving album covers, silently, where covers are shown large." (`settings.rs:891-897`, `settings.rs:1063-1084`); disabling calls `video_cover::stop_all()` (`settings.rs:1078-1080`).
- "Audio metadata" switch — "Show additional fields (e.g. BPM) in track lists." (`settings.rs:898-901`, `settings.rs:1087-1105`).
- "Hide Uploads tab" switch (`settings.rs:902-905`, `settings.rs:1106-1124`); "Show collection in sidebar" switch (`settings.rs:906-912`, `settings.rs:1125-1143`).
- Defaults: not determined from slice (settings struct outside slice).

## 18. Settings — Window and tray (`settings.rs:1147-1244`)

- "Keep music playing when the window closes" switch — "Tidalfast hides to the system tray. Quit from the tray menu or with Ctrl+Q." (Cmd+Q on mac) (`settings.rs:1148-1166`, `settings.rs:1192-1203`).
- "Launch at login" + "Start minimized" switches, only when `autostart::supported()` (`settings.rs:1175-1188`, `settings.rs:1204-1229`).
- "MacBook notch widget" switch, macOS only (`settings.rs:1167-1174`, `settings.rs:1230-1242`) — "Show interactive Now Playing widget when hovering over the notch."
- All set `changed = true` (`settings.rs:1193-1242`).

## 19. Settings — Plugins (TidaLuna) (`settings.rs:1246-1283`)

- Section name "Plugins (TidaLuna)" (`settings.rs:1246`); row "Enable TidaLuna plugins — Run TidaLuna plugins inside Tidalfast. Off by default; turning it off unloads them and keeps them installed." (`settings.rs:1247-1254`); switch sets `plugins.luna_enabled` (`settings.rs:1258-1268`); when enabled, "Manage" soft button (ChevronRight) → `Action::Open(Page::Plugins)` (`settings.rs:1269-1280`).

## 20. Settings — Advanced + Proxy (`settings.rs:1285-1482`)

- Collapsed behind "Advanced" soft-button toggle (ChevronRight/Down), id `"settings-advanced-open"` (`settings.rs:1315-1336`); hidden entirely while filtering — instead all matching rows show (`settings.rs:1314`, `settings.rs:1337`); spacing 17 open / 48 closed (`settings.rs:1334`).
- Linux-only "Middle-click autoscroll" switch — "Middle-click a list, then move the pointer to scroll it. Off by default, because a middle click usually pastes on Linux." (`settings.rs:1295-1303`, `settings.rs:1341-1354`).
- "TIDAL client": three secret text fields "Client ID" / "Client secret" (password) / "Browser sign-in client ID (Max)", 220px wide, surface fill radius 6, hint dim (`settings.rs:1304-1310`, `settings.rs:1355-1396`); description "Optional: a TIDAL client to sign in with instead of the built-in one. Leave empty to use the built-in one; changes apply at the next sign-in." (`settings.rs:1304-1310`).
- Proxy section: "Mode, host, port, username and password" / "Off, System, HTTP or SOCKS5 proxy for network requests." (`settings.rs:1285-1292`); label row "Mode — Off ignores environment variables. System uses them, and the OS proxy on macOS and Windows." (`settings.rs:1404-1413`); four mode soft-buttons Off/System/HTTP/SOCKS5 (`settings.rs:1416-1440`); non-manual → `ProxyEdited` + `ApplyProxy`, clears proxy-dirty (`settings.rs:1429-1437`); manual → host/port/user/pass form (`settings.rs:1442-1458`) + scope note (`settings.rs:1457`) + "Apply settings" pill → `ApplyProxy` if config ok, clears dirty (`settings.rs:1460-1468`); else status subtle "Not using a proxy." / "Using the system proxy." (`settings.rs:1470-1479`).

## 21. Settings — Downloads (`settings.rs:1533-1678`)

- "Offline mode" switch first in section (`settings.rs:1568-1582`) — "Play only your downloads and make no requests to TIDAL until you turn it off." (`settings.rs:1557-1563`).
- "Download quality" combo width 200 (`settings.rs:1583-1616`): "Same as streaming" (empty string) + Low/High/Lossless/Max labels (`settings.rs:1590-1609`); description "Downloads are kept inside Tidalfast for offline listening, never as files to copy." (`settings.rs:1535-1541`).
- "Download over metered connections" switch — "Off: downloads wait while the system reports a metered or charged connection." (`settings.rs:1542-1548`, `settings.rs:1617-1631`).
- "Downloads at once" combo width 80, options 1–6 (`settings.rs:1632-1656`) — "How many tracks download at the same time." (`settings.rs:1549-1552`).
- "Remove all downloads" — second line `collection::offline_usage(app)` (`settings.rs:1553-1556`); "Remove all" trash soft button → `Action::RemoveAllDownloads` (`settings.rs:1657-1676`).

## 22. Settings — Storage (`settings.rs:1680-1828`)

- Rows show folder paths: "Artwork cache — Stored in {folder}" (`settings.rs:1684-1690`); "Audio cache — Stored in {folder}" (`settings.rs:1691-1696`); "Play history — Tracks played here are stored in {file}. This file is never uploaded." (`settings.rs:1697-1705`); "Downloaded — Stored in {folder}" (`settings.rs:1706-1711`); sizes measured on background thread, placeholders `skeleton::block(56×14, r4)` until known, re-measured if older than 30s (`settings.rs:1714-1717`, `settings.rs:2132-2240`).
- "Clear artwork" trash button → `Action::ClearArtCache` + remeasure (`settings.rs:1719-1733`) + size text medium 13.0 secondary or `format_bytes` (`settings.rs:2225-2240`).
- Audio cache row: switch + 4 GB / 1 GB / 512 MB pills when on (`settings.rs:1734-1779`); change → dirty + `RestartEngine` note (`settings.rs:1807-1827`).
- "Clear history" → `Action::ClearPlayHistory` (`settings.rs:1780-1792`); Downloaded row button (label = offline usage) → `Action::Open(Page::Downloaded)` (`settings.rs:1793-1805`).

## 23. Settings — About (`settings.rs:1830-1911`)

- Logo 40px + "Tidalfast {CARGO_PKG_VERSION}" semibold 15.0 + "Tidalfast is not affiliated with TIDAL." regular 13.0 secondary (`settings.rs:1830-1832`, `settings.rs:1850-1871`); credits: "Based on Spotifast by Carmine Paolino (MIT)", "OpenH264 Video Codec provided by Cisco Systems, Inc." (`settings.rs:2344-2347`).
- Buttons (spacing 8): "Check for updates"/"Checking…" (Refresh; disabled while `update_checking`) → `Action::CheckForUpdates` (`settings.rs:1873-1885`); "What's new" → `Dialog::WhatsNew{since:None}` (`settings.rs:1886-1889`); "Keyboard shortcuts" → `Dialog::Shortcuts` (`settings.rs:1890-1894`); "Source code" → opens `CARGO_PKG_REPOSITORY` (`settings.rs:1895-1900`); "Licenses" → `{repo}/blob/main/LICENSE` (`settings.rs:1901-1909`).

## 24. Settings — Updates (`settings.rs:1913-2004`)

- "Automatic update checks" switch — "Checks for a new version once a day. No personal data is sent." (`settings.rs:1914`, `settings.rs:1922-1929`, `settings.rs:1948-1959`).
- "Download updates automatically" switch — "Downloads in the background. You choose when to restart." (`settings.rs:1915`, `settings.rs:1930-1936`, `settings.rs:1960-1971`).
- "Update channel" Stable/Beta/Dev pills right-to-left (`settings.rs:1916-1921`, `settings.rs:1972-2003`) — "Stable gets tested releases. Beta and Dev get new features earlier and may be rougher." (`settings.rs:1937-1943`); click → `Action::SetUpdateChannel` (`settings.rs:1997`); width = summed button widths + 12 (`settings.rs:1972-1976`).

## 25. Settings — no-results state (`settings.rs:2006-2015`)

- When filter non-empty and nothing visible: `empty_state(Search icon, "No settings for “{query}”", "Try fewer words, or check the spelling.")` (`settings.rs:2006-2015`).

## 26. Equalizer — card contents (`equalizer.rs:77-148`)

- Part of Settings → Playback → Equalizer section (switch `eq_on` → `Action::ToggleEq`, `settings.rs:1511-1531`); description "Shape the sound of playback on this computer with ten sliders or parametric bands. It does not affect other devices." (`settings.rs:1484-1492`).
- Bit-perfect banner (warning colour): "Bypassed while bit-perfect is on: the music reaches the device untouched." + gap 8 (`equalizer.rs:81-92`); shown when `settings.bit_perfect` (`equalizer.rs:81`).
- Mode pills Graphic / Parametric (pgettext "equalizer view"), 6px spacing, gap 10 below (`equalizer.rs:93-111`); click → `Action::SetEqMode` (`equalizer.rs:107`).
- Order: graph, gap 10, preamp, gap 10, crossfeed, gap 10, mode sliders/table, gap 14, presets, gap 14, import/export, gap 14, autoeq, gap 14, per-device switch (`equalizer.rs:111-147`).
- "Remember for each output device" switch + label regular 14.0 + subtle "Choosing another output device brings back the equalizer it had." (`equalizer.rs:129-147`) → `Action::SetEqPerDevice` (`equalizer.rs:133`).

## 27. Equalizer — response graph (`equalizer.rs:150-396`)

- Area `min(760, avail) × 190`, `Sense::click_and_drag` (`equalizer.rs:157`); inner plot shrunk 34 horizontal / 14 vertical (`equalizer.rs:158`); log axis 20–20000 Hz (`equalizer.rs:160`); range = graphic `RANGE_DB` or widest parametric band rounded up to 6 dB steps, capped `PARAMETRIC_RANGE_DB` (`equalizer.rs:39-47`).
- Handles: parametric → per-band (hz, gain or 0 for gain-less); graphic → 10 fixed `BANDS` freqs (`equalizer.rs:168-189`); grab radius 14px (`equalizer.rs:193-200`); drag-start grabs nearest + selects (parametric) (`equalizer.rs:201-206`); click selects (`equalizer.rs:207-209`).
- Double-click: on handle → reset band to 0 dB (`SetEqBands` / `SetEqBand`) (`equalizer.rs:210-217`); on empty graph (parametric, < MAX_BANDS) → add `Band(Peak, hz, db, Q1.0)` + select (`equalizer.rs:218-228`).
- Drag: moves freq (rounded Hz) + gain (0.1 dB) clamped `±RANGE_DB` (`equalizer.rs:232-251`).
- Wheel over band/hovered with selection → Q × 1.1^(delta/40), clamped MIN_Q..MAX_Q (`equalizer.rs:262-281`); consumes `smooth_scroll_delta` (`equalizer.rs:268-272`).
- Paint: surface fill radius `RADIUS` (`equalizer.rs:287`); gridlines + labels `"{db:+.0}"` regular 10.5 dim, zero line dim else outline (`equalizer.rs:291-307`); freq labels 20…20K via `hertz()` ("60", "1K", "16K") regular 10.5 dim (`equalizer.rs:308-318`, `equalizer.rs:63-74`); per-band faint curves parametric (`equalizer.rs:323-341`); main 2px curve accent when on else dim (`equalizer.rs:342-344`); handles 5px, 7px active, 9px 1.5 text ring when active (`equalizer.rs:345-353`); tooltip above/below handle: "Hz dB Q" / "Hz Q" / graphic "+dB" regular 11.5 (`equalizer.rs:354-384`).

## 28. Equalizer — preamp row (`equalizer.rs:398-452`)

- Label "Preamp" regular 14.0 (`equalizer.rs:403-409`); slider `±RANGE_DB` step 0.1 suffix " dB" 1 decimal (`equalizer.rs:417-420`); disabled when auto (`equalizer.rs:411`); change → `Action::SetEqPreamp` (`equalizer.rs:421-423`); "Automatic" switch (`equalizer.rs:425-428`) → `Action::SetEqAutoPreamp` (`equalizer.rs:427`); caption "Automatic" regular 13.0 secondary (`equalizer.rs:429-434`).
- Status: boost+preamp > 0.05 → warning "{db} dB past full scale; the limiter catches the catches the peaks." (`equalizer.rs:438-448`); else subtle "No boost goes past full scale." (`equalizer.rs:450`); boost computed at 48 kHz (`equalizer.rs:436-437`).

## 29. Equalizer — crossfeed row (`equalizer.rs:454-488`)

- Title "Headphone crossfeed" regular 14.0 + subtle "Blends some of each side into the other at low pitches, as speakers do, so music on headphones sounds less hard-panned." + gap 4 (`equalizer.rs:458-472`); pills Off/Light/Medium/Strong (pgettext) (`equalizer.rs:473-486`) → `Action::SetEqCrossfeed` (`equalizer.rs:484`).

## 30. Equalizer — graphic mode (`equalizer.rs:490-514`)

- Winamp preset chips (`PRESETS` names) (`equalizer.rs:492-503`); click → `Action::ApplyEqPreset` (`equalizer.rs:502`); gap 10 (`equalizer.rs:504`); 10 vertical sliders 14px gaps (`equalizer.rs:505-513`).
- Slider: 30×118 hit, 4px track, fill 0→value accent (dim when off), 0-line 1px + 3px ticks, 7px text handle, hover value "+dB" regular 11.0 secondary, label regular 11.5 secondary (`equalizer.rs:838-889`); drag/click sets 0.1 dB; double-click resets 0 (`equalizer.rs:845-857`) → `Action::SetEqBand` (`equalizer.rs:510`).

## 31. Equalizer — parametric mode (`equalizer.rs:516-633`)

- Parametric preset chips → `Action::ApplyParametricPreset` (`equalizer.rs:519-530`); 7-col grid spacing (10,6): headers ""/Type/Frequency/Gain/Q/"" regular 11.5 dim (`equalizer.rs:535-549`).
- Per band: on-checkbox (`equalizer.rs:552`); kind combo width 110 with Peak/Low shelf/High shelf/Low pass/High pass/Notch/Band pass/All pass (`equalizer.rs:49-61`, `equalizer.rs:553-562`); freq DragValue MIN_HZ..MAX_HZ speed 0.5%, " Hz" (`equalizer.rs:563-570`); gain ±PARAMETRIC_RANGE_DB step 0.1 " dB", disabled for gain-less kinds (`equalizer.rs:571-578`); Q MIN_Q..MAX_Q step 0.01 2 decimals (`equalizer.rs:579-584`); focus/drag selects band (`equalizer.rs:585-590`); trash button deletes (`equalizer.rs:591-593`); any change → `Action::SetEqBands` (`equalizer.rs:602-604`).
- "Add band" (Plus) when < MAX_BANDS → appends `Band::default`, selects (`equalizer.rs:606-623`); hint subtle "Drag a band on the graph; the mouse wheel sets its width. Double-click the graph to add one." (`equalizer.rs:624-631`).

## 32. Equalizer — user presets / import / AutoEQ (`equalizer.rs:635-833`)

- "Your presets" regular 14.0 (`equalizer.rs:638-643`); chips of `eq_presets` names (`equalizer.rs:645-658`); click applies (`ApplyUserEqPreset`) + fills name box (`equalizer.rs:655-657`); name field hint "Preset name" width 180 (`equalizer.rs:663-667`); "Save" (Check) → `SaveEqPreset` (`equalizer.rs:671-683`); "Rename" (Pencil, enabled when renamed) → `RenameUserEqPreset` (`equalizer.rs:684-701`); "Delete" (Trash) → `DeleteUserEqPreset` + clears (`equalizer.rs:702-715`).
- "Equalizer APO and AutoEQ profiles" (`equalizer.rs:722-727`): multiline box hint `"Preamp: -6.3 dB\nFilter 1: ON PK Fc 105 Hz Gain 6.5 dB Q 0.70"` mono, 3 rows, ≤760 wide (`equalizer.rs:729-735`); "Import" (Download) → `ImportEq` (`equalizer.rs:741-752`); "Copy as Equalizer APO" (Copy) → `ExportEq` (`equalizer.rs:753-763`).
- "Headphone correction (AutoEQ)" (`equalizer.rs:770-775`); loaded line "Loaded: {headphone}" (`equalizer.rs:777-784`); "Find your headphones" / "Loading the headphone list…" (Headphones icon) → `LoadAutoEqIndex` (`equalizer.rs:786-804`) + note "Downloads the AutoEQ project's list from GitHub once, then only the profile you pick." (`equalizer.rs:795-801`); search box hint "Search headphones" width 280 (`equalizer.rs:806-810`); up to 8 results as flat buttons "{name} · {source}" (`equalizer.rs:811-821`) → `LoadAutoEq(headphone)` (`equalizer.rs:830-832`); overflow note "{count} more; type more of the name." (`equalizer.rs:822-829`); results disabled while busy (`equalizer.rs:816`).

## 33. Blocked dialog (`blocked.rs:12-116`)

- Header: "Blocked" bold 20.0 + right-aligned X icon button 16.0 tooltip "Close" → `Action::CloseDialog` (`blocked.rs:15-36`); gap 4; subtle "View and edit your blocked content." (`blocked.rs:37-43`); gap 16 (`blocked.rs:43`).
- Loading (`NotLoaded|Loading`): gaps 24 + centered 32px spinner + 24 (`blocked.rs:54-59`).
- Failed: subtle error text + gap 12 + "Retry" soft button → `Action::ShowBlocked` (`blocked.rs:46-53`).
- Lists: artists minus pending-unblocked (`blocked.rs:61-65`), tracks minus hidden (`blocked.rs:66-70`); scroll id `"blocked-list"`, height `(content×0.82 − 160) min 120`, `min_scrolled_height` same, `auto_shrink [false,true]` (`blocked.rs:71-79`).
- "Artists" semibold 14.0 + gap 8 (`blocked.rs:80-86`); empty → "No blocked artists" (`blocked.rs:87-89`); "Songs" semibold 14.0 + gap 8 + gap 20 above (`blocked.rs:98-105`); empty → "No blocked songs" (`blocked.rs:106-108`).

## 34. Blocked row (`blocked.rs:120-193`)

- Strip `[avail, 44.0]` (`blocked.rs:124`); "Unblock" soft button right-to-left (`blocked.rs:125-137`) → artist: `SetArtistBlocked{uri: tidal:artist:{id}, blocked:false}` (`blocked.rs:92-95`); track: `UnblockTrack(tidal:track:{id})` (`blocked.rs:111-112`).
- Title medium 14.0 text + detail regular 13.0 secondary, truncated, block vertically centered (`blocked.rs:138-193`).

## 35. Downloads — offline blank / banner / note (`downloads.rs:36-175`)

- `offline_title`: "Offline mode is on" if setting else "You're offline" (`downloads.rs:36-42`); `offline_hint`: "Only your downloads are available. Turn off offline mode to use TIDAL again." vs "Tidalfast will reconnect automatically when your connection returns." (`downloads.rs:46-58`).
- `offline_blank_with`: `empty_state(WifiOff, title, hint)` (`downloads.rs:76-80`); offline-mode adds gap 12 + centered "Go online" → `SetOfflineMode(false)` (`downloads.rs:81-90`); variant text "This needs a connection. Turn off offline mode to use TIDAL again." (`downloads.rs:64-72`).
- `offline_banner` (only when `offline_mode`): surface fill, symmetric margin (16,6) (`downloads.rs:102-105`); WifiOff 14px icon + 24px gap + semibold 13.0 wrapped "Offline mode is on. Only your downloads play, and Tidalfast makes no requests to TIDAL." + right "Go online" → `SetOfflineMode(false)` (`downloads.rs:106-145`).
- `offline_note` (only when unreachable and not offline-mode): gap 8, WifiOff 16px + "You're offline. Only downloaded tracks play until you reconnect." semibold 14.0 secondary (`downloads.rs:147-175`).

## 36. Downloads — queue panel (`downloads.rs:179-279`, `downloads.rs:344-500`)

- Hidden when queue empty (`downloads.rs:180-182`); gap 32 (`downloads.rs:185`); heading "Download queue · {count}" (`downloads.rs:186-192`); right-to-left: "Cancel all" (X) → `CancelAllDownloads` (`downloads.rs:194-204`); "Retry failed" (Refresh, only if failed>0) → `RetryFailedDownloads` (`downloads.rs:205-216`); "Pause all"/"Resume all" (Pause/Play) → `PauseAllDownloads`/`ResumeAllDownloads` (`downloads.rs:217-233`).
- Metered-wait subtle "Waiting for a connection that is not metered. Settings can allow metered connections." when `!may_run && reachable && !paused` (`downloads.rs:235-244`); cooldown subtle "TIDAL asked downloads to slow down. They carry on shortly." (`downloads.rs:245-258`); collection progress lines (`downloads.rs:259`); gap 8 (`downloads.rs:260`); virtual scroll id `"downloads-queue"`, max height `56×6`, row 56, spacing 0 (`downloads.rs:264-278`).
- Queue row 56 high (`downloads.rs:14`): hover fill radius 5 `menu_hover` (`downloads.rs:349-352`); 40px cover radius 2 at left+8 (`downloads.rs:15`, `downloads.rs:353-365`); title semibold 14.0 / subtitle regular 12.0 1-line (`downloads.rs:370-392`); status zone 180 wide (`downloads.rs:367`): "Waiting" secondary / "{pct:.0} %" + 4px bar / "Paused" / "Failed" rgb(255,107,107) (`downloads.rs:399-428`); bytes shown via `format_bytes` when no fraction (`downloads.rs:411`); bar track white-alpha-38, fill accent (`downloads.rs:440-450`); failed tooltip = error string (`downloads.rs:452-454`); controls 96 wide right (`downloads.rs:366`): X "Cancel download" → `CancelDownload` (`downloads.rs:467-478`), Pause/Play/Retry "Pause download"/"Resume download"/"Try again" → `PauseDownload`/`ResumeDownload`/`RetryDownload` (`downloads.rs:480-499`).

## 37. Downloads — collection progress + kept shelves (`downloads.rs:283-335`, `downloads.rs:504-591`)

- Per incomplete collection: gap 6, name semibold 13.0 + "Downloading {done} of {total}" regular 12.0 (`downloads.rs:302-311`, `downloads.rs:338-342`) + X "Cancel download" → `RemoveCollection(uri)` (`downloads.rs:312-324`); 4px bar radius 2 (`downloads.rs:327-334`).
- Shelves for album/playlist/mix/artist (`downloads.rs:507-512`): hidden kind when empty (`downloads.rs:528-530`); gap 32 + `shelf("downloaded-{kind}")` (`downloads.rs:531-532`); subtitle = progress, or "Songs not available: {count}", else head subtitle (`downloads.rs:534-541`); artist cards circular non-playable, others playable (`downloads.rs:542-553`); play arrow → `PlayContext{uri,...}` (`downloads.rs:555-561`); click → `Open(page_of(uri))` (`downloads.rs:561-565`); right-click menu with head (`downloads.rs:566-588`).

## 38. Save for Later page (`save_later.rs:70-177`)

- Top gap `HERO_TOP` (`save_later.rs:73`); title "Save for Later" 27px headline (`save_later.rs:74-83`); gap 24 (`save_later.rs:84`).
- Tabs All/Albums/Tracks/Artists/Playlists/Videos (pgettext filter "All") wrapped 8px gaps (`save_later.rs:18-28`, `save_later.rs:86-93`); click → `Action::SetSaveLaterTab` (`save_later.rs:90`).
- Gap 32 (`save_later.rs:94`); Videos tab → `videos::grid` (`save_later.rs:126-127`); else virtual cards `CARD_TEXT = 102.0` (`save_later.rs:16`, `save_later.rs:129-133`); card reuses save-later card below (`save_later.rs:179-308`).
- Offline + never loaded → `empty_state(WifiOff, "You're offline", "Tidalfast will reconnect automatically…")` (`save_later.rs:149-160`); loading (pending/tab-empty) → `skeleton::collection_grid(1, CARD_TEXT)` (`save_later.rs:139-143`, `save_later.rs:162-164`); error → `error_row(..., Page::SaveForLater)` (`save_later.rs:165-167`); empty → `empty_state(Bookmark, "Nothing saved for later", per-tab copy)` (`save_later.rs:168-176`): All "You haven't saved anything for later yet. Choose Save for Later on an album, song, artist, playlist or video." / Albums "...on an album." / Tracks "...on a song." / Artists "...on an artist." / Playlists "...on a playlist." / Videos "...on a video." (`save_later.rs:31-59`).

## 39. Save for Later cards (`save_later.rs:179-308`)

- Album: artist names subtitle, playing ring if context+playing, mark badge, year line (`save_later.rs:182-211`); click/play → `library::play_or_open` → Album page (`save_later.rs:200-208`); right-click `album_menu` (`save_later.rs:207-210`).
- Track: cover from album art, click/play → `PlayUris{uris:[uri],0}` (`save_later.rs:212-239`); right-click `item_menu` (`save_later.rs:234-238`).
- Artist portrait card; click → Artist page (`save_later.rs:240-262`); right-click `artist_menu`.
- Playlist with playing ring + creator subtitle (`save_later.rs:263-287`); right-click `playlist_menu`.
- Video with artist line (`save_later.rs:288-306`); click → plays video + followers (`save_later.rs:299-301`); right-click `videos::menu`.

## 40. Activity — My Activity overview (`activity.rs:538-638`)

- Top gap `HERO_TOP min 24` (`activity.rs:543`); title "My Activity" bold 32.0, row height title+24 (`activity.rs:544-553`); error row if current/previous report failed (`activity.rs:555-569`).
- Two cards side-by-side when width ≥ `SIDE_BY_SIDE = 880.0` (`activity.rs:24-26`, `activity.rs:571-572`): card width `(w−24)/2`, height `clamp(w×0.98, 500, 620)` (`activity.rs:573-584`); left top-artists, right previous-month; stacked with gap 24 otherwise (`activity.rs:586-611`); previous missing + timeline loading → skeleton paint/block radius 16/420px (`activity.rs:596-607`, `activity.rs:755-764`).
- "⚡ UPDATED ONCE A DAY": gap 36, Zap 13px icon + caps 12.0 secondary centered (`activity.rs:613-633`); gap 36 (`activity.rs:633`); supports-artists note (`activity.rs:635`); gap 48 (`activity.rs:636`); local section (`activity.rs:637`).
- `CARD_RADIUS 16`, `CARD_PAD 28`, `CARD_HEADER 64` (`activity.rs:21-23`); `GOLD = #f2b22e` trophy (`activity.rs:29`).

## 41. Activity — top artists card (`activity.rs:641-743`)

- Loading → skeleton block/paint 480px (`activity.rs:653-662`); card click → `SelectActivityMonth(None)` + `Open(TopArtists)` (`activity.rs:739-742`); hover faint white lift + hand cursor + focus ring (`activity.rs:512-533`).
- Header: Mic 20px icon + caps 13.0 "Your Top Artists" + 14px chevron circle (white-alpha-28 dark / black-alpha-14 light) (`activity.rs:478-476`).
- Two leaders: columns fade down from artist tint (dark 0.45 / light 0.28 blend) (`activity.rs:326-332`); disc `clamp((w−gap)/2×0.9, ≤h/1.12)` (`activity.rs:440-442`); second stands 0.15 disc lower (`activity.rs:447`); microphone-disc placeholder gradient + Mic icon when no art (`activity.rs:381-410`).
- Sentence with trophy: "{first} and {second} are currently your top streamed artists with {first_streams} and {second_streams}." / "{artist} is currently your top streamed artist with {streams}." / "No streams counted yet this month." (`activity.rs:123-158`); trophy `GOLD` 1.05× font before first line (`activity.rs:220-241`); caps = uppercase + 0.16×size letter-spacing (`activity.rs:176-190`).
- Footer: hairline + "{count} day(s) left" caps 12.0 + progress bar (track white-30/black-22, fill accent, 4×h radius 2) (`activity.rs:710-738`); layout: header 64+16, duo `(inner×0.45)×1.15` 170–250, sentence, 24, footer 72 (`activity.rs:663-675`).

## 42. Activity — previous month card (`activity.rs:745-813`)

- Header Calendar icon + "Previous Month" (`activity.rs:793-799`); spotlight: vertical tint→base/black gradient + 3 light beams (white 34 dark / 120 light) (`activity.rs:335-378`).
- Disc `clamp(w×0.42,140,240)` (`activity.rs:779`); sentence "{artist} was your top artist in {month} with {streams}." (`activity.rs:160-174`); click → `SelectActivityMonth(Some)` + `Open(TopArtists)` (`activity.rs:809-812`); missing top artist → renders nothing (`activity.rs:767-769`).

## 43. Activity — Top Artists page (`activity.rs:1010-1173`)

- Gap 24 (`activity.rs:1015`); title "Your Top Artists" bold 32 row 48 (`activity.rs:1018-1029`); Share icon button 20px "Share" top-right 40px hit (`activity.rs:1030-1046`) → `Action::ShareActivity` (`activity.rs:1044-1046`); gap 16 (`activity.rs:1047`).
- Month tabs: horizontal scroll, hidden scrollbar, `always_scroll_the_only_direction` (`activity.rs:1056-1060`); "This Month" + "September ’26" style (`activity.rs:73-82`, `activity.rs:1063-1070`); tab `[galley+32, 44]`, semibold 16.0, selected bright + 2px underline (`activity.rs:1176-1223`); click → `SelectActivityMonth` (`activity.rs:1072-1075`); selected scrolled into view once (`activity.rs:1076-1085`); 1px outline hairline below + gap 24 (`activity.rs:1090-1096`).
- Loading → `skeleton::loading` + 440px block + 6 rows 76px (`activity.rs:1106-1112`); failed → error row (`activity.rs:1101-1105`); empty → `empty_state(Mic, "No streams counted yet this month.", "Updated once a day")` (`activity.rs:1115-1124`); hero (current vs past) + share-capture + gap 24 (`activity.rs:1125-1131`); ranking rows top `TOP_ARTISTS` (`activity.rs:1133-1135`); disclaimer "We do our best to calculate your listening activity." + "Learn more" link → `OpenUrl(url)` (`activity.rs:1137-1172`).
- Ranked row 76px (`activity.rs:26`): rank semibold 15.0 at left+28, 56px round picture at left+64 (`activity.rs:1492-1524`), name bold 17.0 1-line + "{n} stream(s)" caps 12.0 secondary (`activity.rs:1525-1545`); hover fill radius 8 + hand (`activity.rs:1499-1511`); click → `Open(Artist)` (`activity.rs:1550-1553`); right-click artist menu (`activity.rs:1554-1570`).

## 44. Activity — heroes + share + local (`activity.rs:1224-1371`, `activity.rs:867-1005`)

- Share pill 48 high (label+72 wide) (`activity.rs:1230-1242`): fill white-22/black-14, hover ×1.8 gamma, ShareNodes 18px + caps "Share" 13.0 (`activity.rs:1239-1264`); hidden while capturing (`activity.rs:1235-1237`); click → `ShareActivity` (`activity.rs:1269-1271`).
- Current hero: duo `(w×0.24)×1.15` 180–260, names bold 30 centered, sentence semibold 16 centered, progress bar `min(w×0.45,420)`, days-left caps, share pill (`activity.rs:1277-1371`); past hero: disc `clamp(w×0.36,180,280)`, "Your most streamed artist" caps + name bold 30 bottom-left, share pill bottom-right (`activity.rs:1374-1432`).
- Share capture: scrolls hero into view (<1s), screenshots viewport, picture saved via `Action::ActivityShot`, retries 200ms, gives up >3s (`activity.rs:1436-1489`).
- Supports note: 3 cyan accent bars (5px, lengths 26/48/34) + "Your listening supports artists" bold 24 + "Your subscription helps fund TIDAL RISING, a program designed to support emerging talent." semibold 16 secondary, card radius 16 (`activity.rs:816-865`).
- Local section: "LISTENING IN TIDALFAST" caps + "Counted on this computer by Tidalfast only. TIDAL's numbers above include every app you listen with." regular 13 dim (`activity.rs:871-896`); loading → 420×64 block + 3 lines (`activity.rs:905-910`); empty → "Nothing played in Tidalfast this month yet." (`activity.rs:912-918`); stats "{h} h {m} min" bold 24 + "Listening time this month" / "{n}" + "Streams this month" (`activity.rs:920-947`); top tracks rows 48 click → `OpenUri` (`activity.rs:949-1004`): rank, name semibold 14 / subtitle regular 12, streams caps right.

## 45. Explore — page shell (`explore.rs:56-137`)

- `PATH = "pages/explore"` (`explore.rs:21`); title "Explore" or stored `page_titles[path]` (`explore.rs:67-72`); top gap `HERO_TOP` (`explore.rs:73`); heading 27px bold (`explore.rs:120-136`); gap to first module `HEADING_GAP = 24.0` (`explore.rs:51`, `explore.rs:111`).
- Loading explore: 3× (text line 0.12/26/19 + gap 33 + pills 46 high + gap 67) (`explore.rs:90-96`); loading sub-page: shelf skeleton + 5 track rows 48px MIX (`explore.rs:97-100`); load id `("explore", path)` (`explore.rs:84`); failed → error row `Page::Shelf(path)` (`explore.rs:76-80`); shown → `fade_in(("explore", path))` (`explore.rs:112`).
- Module page vs data page split by `is_module_page` (not `pages/data*`, `pages/single-module-page*`, `v2/`) (`explore.rs:35-42`).

## 46. Explore — modules (`explore.rs:138-247`)

- Cloud shelves → section header + optional "View all" + gap 33 + pill row + gap 67 (`explore.rs:147-160`); non-cloud link shelves → optional 14 gap after pills + optional title + gap 16 + icon grid + gap 40 (`explore.rs:161-171`).
- Card shelves → `shelf_sized` MODULE sizing + "View all" (`explore.rs:228-242`); video shelves → 16:9 shelf `SHELF_SIZING` min 300 gap 24 (`explore.rs:147-151`, `explore.rs:195-220`); promo shelves → wide editorial cards (`explore.rs:189-194`); all-track shelves → header + 5-row table + gap 40, header click = view-all (`explore.rs:221-227`); pending empty shelf → shelf skeleton (`explore.rs:175-179`); "View all" click → `open(more, title)` = `Open(Page::Shelf)` (`explore.rs:243-245`, `explore.rs:56-62`).
- View-all data page: shelf title (19px subheadline) unless == page title + gap 16; songs → full track table, else card grid; gap 40 (`explore.rs:249-283`).

## 47. Explore — pills + icon links (`explore.rs:285-438`, `explore.rs:440-530`)

- Pill row 46 high (`explore.rs:44`), gaps 20 (`explore.rs:45`), inner padding 20 (`explore.rs:46`); horizontal scroll, hidden bar, id `"pills"` (`explore.rs:303-305`); overflow: 96px edge fades + 32×46 chevron buttons "Previous"/"Next" paging `0.8×width min 200` (`explore.rs:326-376`); pill: semibold 15.0 #eaeaea on #323232 (hover #404040), radius 12 (`explore.rs:390-438`); click → open page (`explore.rs:316-318`).
- Icon grid 3 cols (col ≤303), rows 58 (`explore.rs:47-49`, `explore.rs:469-474`); hit `[47+galley+8, 36]` (`explore.rs:487-491`); icon 20px + name semibold 14.0 (`explore.rs:482-486`, `explore.rs:503-507`); hover `nav_hover` + hand (`explore.rs:497-502`, `explore.rs:526-527`); icon guess: clean→SquareE, hires/master→AudioLines, video→SquarePlay, top/chart→Trophy, new→Calendar, mood→Sparkles, else Compass (`explore.rs:442-465`); click → open (`explore.rs:526-528`).

## 48. Explore — track table (`explore.rs:532-584`)

- Columns cover/title/artist/album/time + add + heart (`widgets::table_header(..., true,false,false,true,false,...)`) (`explore.rs:549-560`); rows numbered from 1, cover on, album on, compact false (`explore.rs:561-583`); `TABLE_ROWS = 5` preview limit (`explore.rs:53`).

## 49. Feed page (`feed.rs:25-86`, `feed.rs:88-259`)

- Title "Feed" 27px headline + gap 24 (`feed.rs:27-39`); row 64 high (`feed.rs:20`), cover 48 radius 3 at left+8 (`feed.rs:23`, `feed.rs:159-171`); loading → `loading("feed")` + heading bar 96×24 + 8 rows 64/48 (`feed.rs:47-51`); failed → `error_row(Page::Feed)` (`feed.rs:42-46`); empty → subtle "New releases from artists you follow will show up here." (`feed.rs:55-65`); fade-in `"feed"` (`feed.rs:54`).
- Groups by month: 0 "This month" / 1 "Last month" / else "Older" (`feed.rs:68-80`); heading semibold 16 + gap 10, 40 gap between groups (`feed.rs:71-80`, `feed.rs:89-104`).
- Row: click → Album/Mix page (`feed.rs:228-230`); hover `nav_hover` radius 8 + hand (`feed.rs:144-158`); title semibold 14 1-line + explicit "E" badge 16px radius 4 (dark: #e6/black "E" bold 10; light: secondary/window) when explicit (`feed.rs:183-204`, `feed.rs:242-259`); subtitle regular 14 secondary: "Single by {a}" / "EP by {a}" / "Album · {a}" / mix subtitle (`feed.rs:115-124`); unseen → 4px accent dot at cover top-right (`feed.rs:172-179`); right-click album/mix menu (`feed.rs:231-237`).

## 50. Uploads page (`uploads.rs:31-134`)

- Dropped files (non-empty paths) with no dialog → `Upload(Chosen(paths))` (`uploads.rs:39-50`); cover bytes flushed to ctx (`uploads.rs:34-37`).
- Heading "Upload" 27px headline 40px row + gap 32 (`uploads.rs:52-82`); white "+ Upload" pill top-right once cards exist (`uploads.rs:64-81`) → `Upload(Pick)` (`uploads.rs:78-80`); pill 40 high, semibold 14, Plus 16px at left 18+8, busy → 0.6 gamma (`uploads.rs:136-163`).
- Error → log + `error_row("An error occurred while loading your uploads. Please try again later.", Page::Uploads)` (`uploads.rs:89-99`); loading → `collection_grid(1, CARD_TEXT=84)` (`uploads.rs:100-101`); empty → `empty_state(Upload, "Find new fans for your music", "Upload your track and share it with listeners or collaborators right away")` + gap 16 + centered Upload pill + gap 8 + "Or drag and drop file" regular 12 dim (`uploads.rs:103-133`).
- Cards virtual grid `CARD_TEXT 84` (`uploads.rs:18`, `uploads.rs:84-87`): cover square + placeholder `#373737` disc `#303030` + TIDAL diamond mark (or upload arrow ring while uploading) (`uploads.rs:165-236`); uploading → black-60 veil (`uploads.rs:270-273`); title semibold 14, artist 14 secondary (#afafb6 dark), meta caps semibold 10 1.2-spacing: "UPLOADING..." / "PUBLIC · n TRACK(S)" Globe / "· n TRACK(S)" Lock (`uploads.rs:238-253`, `uploads.rs:289-340`); click → `Upload(OpenAlbum)` (`uploads.rs:342-343`); right-click: "Edit album", "Share ▸ Copy link" (only with album id), red "Delete album" → OpenAlbum / CopyAlbumLink / ConfirmDeleteAlbum (`uploads.rs:348-392`).

## 51. Upload dialogs — Organize / album picker (`uploads.rs:396-405`, `uploads.rs:407-473`, `uploads.rs:513-611`, `uploads.rs:613-798`)

- Widths: Edit 530 / Organize+Add/Move 480 / ConfirmDelete 570 / else 420, clamped `(room−80, ≥280)` (`uploads.rs:396-405`).
- Organize title "{n} new track(s)" pluralized (`uploads.rs:513-522`); rows 80 high radius 12: icon tile 48 + title semibold 15 + body regular 13 (2-line) + chevron (`uploads.rs:563-611`): "Add to an existing album" + "Place this track into one of your existing albums."/"Place these tracks into one of your existing albums" (disabled without albums) → `ChooseExisting` (`uploads.rs:526-544`); "Upload as Single" + "Upload as an individual Single. You can turn it into an album later." → `AsSingle` (`uploads.rs:546-559`).
- Picker titles "Add to an existing album" / "Move to another album" + bodies (`uploads.rs:630-646`); round X close (`uploads.rs:481-511`, `uploads.rs:647-650`); list rows 56: 40px thumb, name 14, "{n} track(s)", radio ring 9/5 (`uploads.rs:664-736`), scroll ≤360 (`uploads.rs:663-666`); footer "Add"/"Move" save button + 34px bar (`uploads.rs:737-750`); Add → `AddTo{files, album_id}` (`uploads.rs:753-756`), Move → `MoveTrack{...}` (`uploads.rs:768-781`), X → Close/Back (`uploads.rs:757`, `uploads.rs:784-795`).

## 52. Upload dialog — Edit album (`uploads.rs:1090-1673`)

- Title "New single"/"New EP"/"New album"/"Edit album" (`uploads.rs:1101-1109`); scroll max `content−220 min 160` (`uploads.rs:1119`); two columns: cover 142 + gap 20 + fields (`uploads.rs:22-23`, `uploads.rs:1137-1141`).
- Cover 142² + "Change Image" grey pill 34 high → `PickCover` (`uploads.rs:1152-1185`); "Create/Show spectrogram" pill → `Suggest` or toast "We're generating your spectrogram artwork. It should be ready soon." (`uploads.rs:1186-1212`); suggestion strip 52px thumbs, picked = 2px text outline (`uploads.rs:1377-1423`), caption "Artwork created from the unique characteristics of your track" (`uploads.rs:1365-1374`).
- Fields: "Title" titled field ≤255 chars (`uploads.rs:1224-1237`); "Artist name" read-only 72×8-radius value box + "Edit" pill → EditName (`uploads.rs:1249-1271`); "Album type" dropdown Single/EP/Album (`uploads.rs:1273-1304`); "Visibility" dropdown Public ("Discoverable and streamable when at least one track is public.", Globe) / Unlisted ("Only visible to you and anyone with the link. Hidden from profiles when all tracks are private.", Lock), disabled while scanning or Private (`uploads.rs:1306-1347`) + scanning note "This album contains tracks that are still being uploaded or scanned…" (`uploads.rs:1348-1361`).
- Tracks bar "Tracks" bold 16 + right "Add tracks" grey pill → `AddTracks` (`uploads.rs:1426-1443`); empty → spinner or "This album has no tracks" (`uploads.rs:1449-1460`); rows 52: number, title 14, status line 12 — Ready (Globe/Lock + m:ss via `duration()` `uploads.rs:1086-1088`), "Preparing...", "Uploading ({p}%)...", "m:ss · Scanning…", "Flagged" (danger), "Error uploading file" (danger) (`uploads.rs:1464-1530`); "…" → menu: "Edit track details", "Move to another album", "Share ▸ Copy track link", red "Delete track" (`uploads.rs:1531-1589`); grip handle drag → `Reorder{album_id, track_id, position}` + 2px drop line (`uploads.rs:1590-1634`).
- Footer: "Done" save right + red-words "Delete" pill 34 high → Save / ConfirmDeleteAlbum (`uploads.rs:1642-1672`).

## 53. Upload dialogs — small forms (`uploads.rs:1684-1868`)

- `save_cancel`: right-aligned "Save" (white, disabled unless valid) + "Cancel" grey pill 34 high (`uploads.rs:1686-1704`).
- "Edit name": text + "This name will be used on your profile and all of your tracks." 13.0 secondary (`uploads.rs:1723-1731`); "Name" field ≤255 (`uploads.rs:1733-1748`); save → `RenameArtist` (`uploads.rs:1751-1760`).
- "Edit track details": "Title" field ≤255 (`uploads.rs:1781-1807`); save → `RenameTrack` (`uploads.rs:1809-1818`).
- Confirm (25px title): album "Delete album and tracks?" + "This will permanently delete the album and all tracks it contains. You can't undo this action." (`uploads.rs:442-452`); track "Delete track?" + "“{title}” will be permanently deleted. You can't undo this action." (`uploads.rs:453-471`); body 14.0 0.55-gamma + spacing to 22 + 24 (`uploads.rs:1845-1853`); red "Delete" + "Cancel" pills (`uploads.rs:1856-1862`).

## 54. Purchases page (`purchases.rs:16-127`)

- Title "Purchases" 27px + gap 24 (`purchases.rs:20-30`); tabs "Albums"/"Tracks" as underlined tabs (not pills), temp id `"purchases-tracks-tab"`, default Albums (`purchases.rs:31-49`); gap 32 (`purchases.rs:50`); grid `CARD_TEXT 102` reusing save-later cards (`purchases.rs:51-65`, `purchases.rs:58-65`).
- "Some purchases couldn't be shown." error row when `unreadable > 0` (no page link) (`purchases.rs:66-73`); empty (count 0, unreadable 0): tracks "You haven't purchased any tracks yet. Discover music uploaded directly by artists." / albums "…albums…" (`purchases.rs:75-85`) + `empty_state(Tag, "No purchases", body)` (`purchases.rs:86-92`) + centered "View Uploads" soft button → `Action::OpenUploads` (`purchases.rs:93-106`).
- Failed → `error_row(Page::Purchases)` (`purchases.rs:109`); loading: offline → WifiOff empty state (`purchases.rs:111-122`), else `collection_grid(1, CARD_TEXT)` (`purchases.rs:122-124`).

## 55. Videos page + card (`videos.rs:26-75`, `videos.rs:144-199`, `videos.rs:201-336`)

- Title "Videos" bold 27 + gap 24 (`videos.rs:40-48`); grid min card 260, gap 24 (`videos.rs:16-17`); columns `floor((w+24)/284)` (`videos.rs:179`); thumb `w×9/16`, text 62 (`videos.rs:19`, `videos.rs:181`); card `[w, thumb+62]`, click-and-drag (`videos.rs:210-213`); footer handles loading/error/more: "No favourite videos" / "Videos you favourite on TIDAL appear here." CirclePlay (`videos.rs:56-74`).
- Empty (no items, loaded once, no error, online): no title; 96px Videos mark (`videos.rs:79-87`), ≤2-line 14.0 0.55-gamma "You haven't added any videos yet. Tap the heart icon on any video to add it to your collection." (`videos.rs:88-107`), button "View TIDAL's top videos" medium 16 padding 48/48 radius 12 (white 33, hover 51) (`videos.rs:108-129`) → `Open(Shelf("pages/mymusic_recommended_videos"))` (`videos.rs:137-140`, `videos.rs:145`).
- Card: cover radius 6 fallback CirclePlay (`videos.rs:244-252`); hover black-90 veil + 40px CirclePlay (`videos.rs:253-268`); duration badge (white on black-170, radius 4, semibold 12, 8px insets) (`videos.rs:269-289`); title semibold 14 at thumb+12, artist 14 #afafb6/secondary at thumb+34 (`videos.rs:290-312`, `videos.rs:344-357`); click → plays video + followers (`videos.rs:316-318`, `videos.rs:361-388`); drag-start (primary) caches + payload DragTrack (`videos.rs:320-332`); right-click menu (`videos.rs:333-335`).
- Menu order: "Play next" → InsertInQueue@0; "Add to queue" → AddToQueue; Add to playlist; collection toggle; Save-for-Later toggle; Go to artist; Share; "Play now"; "Open on TIDAL" → `OpenUrl("https://listen.tidal.com/video/{id}")` (`videos.rs:390-439`, `videos.rs:21-24`); web_url test (`videos.rs:445-448`).

## 56. Now-playing video view (`now_playing_video.rs:99-131`, `now_playing_video.rs:133-199`)

- Only when now-playing URI is video (`now_playing_video.rs:20-23`); bg black full rect (`now_playing_video.rs:104`); chrome height from `chrome_height` (`now_playing_video.rs:105`); right edge = queue panel left when queue open (`now_playing_video.rs:106-111`); video texture painted, else 16:9-fit thumbnail/cover (`now_playing_video.rs:81-97`).
- Layout: alone → picture fills below chrome; tab → picture left (margin 6%, left edge 50.8%, gap 4.55%, top +HEADER_HEIGHT, bottom −24) + column right (top +HEADER_HEIGHT+44, right ≤ +900) (`now_playing_video.rs:52-77`).
- Header row y chrome+15 height 30, left+24 right−22, right-to-left 6px gaps (`now_playing_video.rs:135-144`): "Close" ChevronDown → `CloseNowPlaying` (`now_playing_video.rs:146-157`); fullscreen "Full screen"/"Leave full screen (Esc)" Expand/Shrink → `SetLyricsFullscreen(!)` (`now_playing_video.rs:159-167`); "Picture-in-picture" → toggles pip; opening pip also `CloseNowPlaying` (`now_playing_video.rs:168-184`); pills "Credits" + "Similar videos" (selected state) → `SetNowPlayingTab` toggle (`now_playing_video.rs:186-198`); Lyrics tab has no video counterpart (`now_playing_video.rs:41`).
- Similar tab: rows 72: thumb 107×60 radius 2, title 14 white + explicit badge, artist 14 GREY, right "More" + "Add to queue" (ListPlus → CacheVideos + AddToQueue) (`now_playing_video.rs:219-344`); hover white-14 fill + black-140 thumb + PlayFilled 16 (`now_playing_video.rs:246-252`, `now_playing_video.rs:263-269`); double-click or thumb click → play-from "Similar videos" (`now_playing_video.rs:337-343`); failed → "Couldn't load this video's details", loading → "Loading…" (`now_playing_video.rs:201-216`); empty → "No similar videos" (`now_playing_video.rs:223-225`).
- Credits tab: "Performer" semibold 14 white + names (`now_playing_video.rs:362-368`); "Released" + yyyy-mm-dd 10 chars medium 14 GREY (`now_playing_video.rs:369-380`).

## 57. Picture-in-picture (`now_playing_video.rs:25-36`, `now_playing_video.rs:386-592`)

- State temp id `"music-video-pip"` (`now_playing_video.rs:25-27`); open flag (`now_playing_video.rs:30-36`); auto-closes when non-video plays (`now_playing_video.rs:392-397`); engine fit height = window height × pp (`now_playing_video.rs:387-388`).
- Window 400×225 min 240×135, always-on-top, no decorations, inactive, title "Picture-in-picture" (`now_playing_video.rs:401-407`); env `TIDALFAST_WINDOW_POS` repositions (dev) (`now_playing_video.rs:410-418`); drag anywhere → StartDrag (`now_playing_video.rs:429-433`); close-requested → close (`now_playing_video.rs:439-444`); expand reopens main view (`ToggleNowPlaying` if closed) (`now_playing_video.rs:447-452`).
- Controls (only under pointer): black-110 veil (`now_playing_video.rs:460-461`); top-left Expand "Back to the app", top-right X "Close" (`now_playing_video.rs:478-492`); middle: Previous / Back 10s / Play-Pause 24px / Forward 10s / Next at −110/−60/0/+60/+110 (`now_playing_video.rs:493-543`) → Previous / SeekBy(−10000) / TogglePlay / SeekBy(+10000) / Next; seek bar 12/−26 h8 line 3 (white-70, white fill) (`now_playing_video.rs:545-570`), click/drag → `Seek(ms)` (`now_playing_video.rs:571-578`); times "{pos} / {dur}" medium 11 white at left+12 bottom−34 (`now_playing_video.rs:579-590`).

## 58. Release notes renderer (`release_notes.rs:20-25`, `release_notes.rs:27-196`)

- Metrics ROOMY: body 15, line-height 23, heading 18, gap 9 (`release_notes.rs:20-25`).
- Body spans: code → mono 14 on surface; bold → semibold 15 text; plain → regular 15 secondary (`release_notes.rs:28-55`); link runs → underlined text 15, hand cursor, `open_url(new_tab)` (`release_notes.rs:69-96`).
- Blocks: heading bold 18 + gap 8 (0 before first, +12 above later) (`release_notes.rs:102-106`); paragraph + gap 9 (`release_notes.rs:107-110`); bullet: 20px gutter, 3px secondary dot, hanging indent, + gap 9 (`release_notes.rs:111-124`).
- Entries accordion (`show_entries`): 1px outline separators + 14 gaps (`release_notes.rs:140-145`); header: chevron 16 + "v{version}" bold 26 + date regular 14 secondary (`release_notes.rs:151-183`); newest (or all when `all_open`) open (`release_notes.rs:146-150`); header click toggles (hand cursor only on header) (`release_notes.rs:184-190`, tests `release_notes.rs:272-314`); open → gap 14 + blocks (`release_notes.rs:191-194`); `show_blocks` single-release variant (`release_notes.rs:130-132`).

## 59. Update dialog (`update.rs:43-249`)

- Shown when `show_update && update.is_some()` (`update.rs:43-50`); centered 560 window (min 240, margin 64): overlay fill, 1px outline, radius RADIUS+4, margin 24, shadow offset (0,10) blur 40 (`update.rs:55-73`); Esc closes (`update.rs:54`); "Later" link → close (`update.rs:225-235`).
- Title "Update Tidalfast" bold 24 + gap 4 + "{running} → {offered}" regular 14 secondary (`update.rs:78-89`); missed-release notes (newest first) in scroll ≤60% height ≥140 when present (`update.rs:92-101`, `update.rs:26-41`); gap 16 (`update.rs:102`).
- States: Downloading → "Downloading update…" / "Checking download…" medium 14 + 6px accent bar (or 16px spinner if total unknown) + "{r} of {t} MB" 1-decimal regular 12 secondary (`update.rs:105-141`); Ready → "Ready to install" semibold 14 + "Music playing on this computer will stop when Tidalfast restarts." + primary "Restart to update" → `InstallUpdate` (`update.rs:142-163`); Installing → spinner + "Preparing to restart…" (`update.rs:164-174`); Idle/Failed → error in danger 14.0 if failed (`update.rs:176-187`): checking → spinner; unsupported (`Some(Err)`) → reason secondary + link becomes "Download from GitHub"; supported → "Update now"/"Retry download" → `DownloadUpdate` (`update.rs:188-215`); footer right-to-left: action pill / Later / "Release notes" hyperlink → release.url (`update.rs:217-244`).

---

## Index

| Surface | File | Lines | Purpose |
|---|---|---|---|
| Login idle (Log in / Max) | login.rs | 12–20, 155–172, 201–283 | Signed-out entry; starts Lossless or Max sign-in |
| Login device-code waiting | login.rs | 75–101 | Shows code + spinner while approving in browser |
| Login redirect paste | login.rs | 102–144 | Pastes TIDAL redirect URL to finish PKCE |
| Login connecting | login.rs | 145–154 | Spinner + "Connecting to TIDAL…" |
| Login proxy expander | login.rs | 174–197, 285–352 | Mode + manual proxy fields on sign-in screen |
| Profile page | profile.rs | 20–146 | Picture, name, counts, My Activity link, playlists |
| Settings shell (tabs + filter) | settings.rs | 252–390 | Title, 5 tabs, settings search |
| Settings section card | settings.rs | 182–215 | Heading + bordered card pattern |
| Settings Account | settings.rs | 402–444 | Avatar, plan, Sign out |
| Settings Audio quality | settings.rs | 446–546, 2245–2296 | Low/High/Lossless/Max + adaptive + bit-perfect |
| Settings Video quality | settings.rs | 548–576 | Auto + fixed video resolutions |
| Settings Playback on this computer | settings.rs | 578–817, 2069–2112 | Status, normalize, crossfade, device, autoplay, gapless, explicit/AI, buffer |
| Settings Blocked row | settings.rs | 819–836 | Entry point to Blocked dialog |
| Settings Appearance | settings.rs | 838–1145, 2301–2339 | Theme, player bg, language, zoom, titlebar, covers, metadata, uploads tab, sidebar |
| Settings Window and tray | settings.rs | 1147–1244 | Tray, autostart, notch widget |
| Settings Plugins | settings.rs | 1246–1283 | TidaLuna enable + Manage |
| Settings Advanced + Proxy | settings.rs | 1285–1482 | Middle-click, TIDAL client, proxy modes/form |
| Settings Downloads | settings.rs | 1533–1678 | Offline mode, quality, metered, concurrency, remove all |
| Settings Storage | settings.rs | 1680–1828, 2117–2240 | Cache sizes, clear buttons, history, downloaded link |
| Settings About | settings.rs | 1830–1911, 2344–2347 | Version, credits, update/whats-new/shortcuts/links |
| Settings Updates | settings.rs | 1913–2004 | Auto-check, auto-download, channel |
| Settings no-results | settings.rs | 2006–2015 | Empty state for filter |
| EQ card contents | equalizer.rs | 77–148 | Mode pills, section order, per-device switch |
| EQ response graph | equalizer.rs | 39–47, 150–396 | Curve + draggable band handles |
| EQ preamp | equalizer.rs | 398–452 | Preamp slider + auto + clipping note |
| EQ crossfeed | equalizer.rs | 454–488 | Headphone crossfeed Off/Light/Medium/Strong |
| EQ graphic mode | equalizer.rs | 490–514, 838–889 | Winamp presets + 10 vertical sliders |
| EQ parametric mode | equalizer.rs | 516–633 | Band table + add/delete + wheel-Q |
| EQ presets / APO / AutoEQ | equalizer.rs | 635–833 | User presets, import/export, headphone search |
| Blocked dialog | blocked.rs | 12–116 | Blocked artists + songs with Unblock |
| Blocked row | blocked.rs | 120–193 | 44px name/detail + Unblock button |
| Downloads offline surfaces | downloads.rs | 36–175 | Offline blank, banner, inline note |
| Downloads queue | downloads.rs | 14–16, 179–279, 344–500 | Queue heading, controls, per-song rows |
| Downloads kept shelves | downloads.rs | 283–335, 504–591 | Collection progress + kept album/playlist/mix/artist cards |
| Save for Later page | save_later.rs | 16–28, 70–177 | Tabs, grid, loading/error/empty/offline |
| Save for Later cards | save_later.rs | 179–308 | Album/track/artist/playlist/video cards + menus |
| Activity overview | activity.rs | 21–29, 538–638 | Dual cards + updated note + local section |
| Activity top-artists card | activity.rs | 641–743 | Current-month leaders card |
| Activity previous-month card | activity.rs | 745–813 | Spotlight card for last month |
| Activity Top Artists page | activity.rs | 1010–1173, 1492–1571 | Month tabs, hero, ranking, disclaimer |
| Activity heroes/share/local | activity.rs | 816–1005, 1224–1489 | Heroes, share pill/capture, TIDAL RISING, local stats |
| Explore shell | explore.rs | 21–42, 56–137 | Explore/genre/data pages, skeletons, errors |
| Explore modules | explore.rs | 138–283 | Pill rows, link grids, shelves, View-all pages |
| Explore pills + links | explore.rs | 44–49, 285–530 | Grey pills with paging, 3-col icon links |
| Explore track table | explore.rs | 53, 532–584 | Cover/title/artist/album/time table |
| Feed page + rows | feed.rs | 20–39, 47–259 | Month groups, release/mix rows, E badge, unseen dot |
| Uploads page + cards | uploads.rs | 18–25, 31–163, 165–392 | Grid, empty/error, upload pill, placeholder, card menu |
| Upload Organize + picker | uploads.rs | 396–405, 407–473, 513–798 | New-track routing + album radio list |
| Upload Edit album | uploads.rs | 22–23, 1086–1673 | Cover, fields, visibility, tracks, reorder, footer |
| Upload small dialogs | uploads.rs | 1684–1868 | Edit name, track details, delete confirms |
| Purchases page | purchases.rs | 16–127 | Albums/Tracks tabs, cards, empty/error |
| Videos page + card + menu | videos.rs | 16–24, 26–75, 144–439 | Grid, empty top-videos, 16:9 cards, context menu |
| Now-playing video | now_playing_video.rs | 52–199 | Full-bleed view, header pills, Similar/Credits tabs |
| Picture-in-picture | now_playing_video.rs | 25–36, 386–592 | PiP window + hover transport controls |
| Release notes | release_notes.rs | 20–25, 27–196 | Styled blocks + version accordion |
| Update dialog | update.rs | 26–41, 43–249 | Version line, notes, download/install states |
