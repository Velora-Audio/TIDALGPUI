# F5 Platform Recon — TidalFast · Talune · TidalGPUI state

Scope: SYSTEM/PLATFORM (`desktop-platform`, tray, MPRIS/SMTC/mac-remote, media keys,
single instance, `tidal://` links, autostart, power/sleep-inhibit, occlusion, thumbbar,
mac menu/notch/TouchBar) + exclusive audio (`audio-out` + device picker).
Author tests on Linux/KDE; mac/win are roteiros.
Read-only investigation; no code changed.

Reference roots used below:
- `TF` = `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src`
- `MONO` = `/home/gusmunix/Developer/Velora Audio/labs/monorepo-candidate/talune/audio`
- `TA` = `/home/gusmunix/Developer/Velora Audio/talune-audio`
- `GP` = `/home/gusmunix/Developer/TidalGPUI/source/crates`

---

## 1. TidalFast (egui reference — behavior & shapes, NOT egui code)

### 1.1 `single_instance.rs` (TF/single_instance.rs:1-588) — PORT FIRST
- Mechanism: `fastframe-instance` slot = exclusive lock file in private per-user dir
  (:7-12) + command socket (Linux/macOS) / loopback port + token file (Windows) (:9-12).
- Protocol: one `tidalfast:<verb>` line → one reply; `ok` / `now <snapshot>` (:29-34, :146-155).
- `ControlCommand` enum (:46-85): Show, PlayPause, Play, Pause, Next, Previous,
  SeekBy(i64), VolumeBy(i8), SetVolume(u8), ToggleMute, ToggleShuffle, CycleRepeat,
  SetShuffle(bool), SetRepeat(RepeatMode), SeekTo(u32), ToggleSaved, PlayUri(String),
  PlaySearch{kind,query}, OpenLink(String), PluginLink(String).
- `Guard` holds `_slot` + `commands` queue + `now_playing` snapshot behind
  `Arc<Mutex<…>>`; listener thread NEVER touches app state, only queues + `waker.wake()`
  (:88-115, :219-252). App drains queue each frame; `nowplaying` reads snapshot (:15-22).
- `slot()`: per-profile name so test profiles run beside default (:125-144);
  macOS socket must fit 104 bytes → private tmpdir, not Application Support (:121-124);
  Windows slot beside state dir (:137-143).
- `acquire(waker, link)` (:181-217): claim First → Only(guard); Running/Declined/
  Unanswered → Surfaced + exit. Second launch hands `open-link <uri>` / `plugin-link` /
  `show` (:190-194). Tidal link from desktop reaches running instance this way (:24-25).
- Validation at the boundary: `tidal_uri` = `tidal:` prefix, ≤128 chars, alnum + `:-_.%+`
  (:316-323); search text ≤200 chars, no controls (:327-332); unknown verb → NO reply
  (closed connection, :557-584 test). `PLUGIN_LINK_MAX` = 2048 (TF/link.rs:21).
- Snapshot format (TF/app.rs:4468-4476): tab-separated
  `state,title,artists,album,position_ms,duration_ms,volume,shuffle,repeat,art_url,saved,device`,
  or `stopped` (NOTHING_PLAYING, single_instance.rs:118). Tabs sanitized (:4497-4505).
- Why first: "A second instance would duplicate the MPRIS player and tray icon"
  (:3-4); capture/dev runs set `media_controls:false, tray:false` so no second
  MPRIS fights over media keys (TF/entrypoint.rs:601-625).
- Port: the verb table + validation + queue/waker shape verbatim; replace
  `fastframe-instance` with own lock+socket (or keep crate — it's small and
  profile-aware). Keep per-profile slot idea (GP `AppDirs::under` exists for this).

### 1.2 `link.rs` (TF/link.rs:1-299) — PORT VERBATIM (pure logic)
- Canonical form `tidal:<kind>:<id>` / `tidal:search:<pct-encoded>` (:4-6).
- `KINDS` = track, album, artist, playlist, mix, upload (:9).
- Accepts: `tidal:ID`, `tidal://kind/ID`, `tidal://browse/…`, `https://tidal.com/[browse/]…`,
  `listen.tidal.com`, `…/album/A/track/T` → track T, `upload/UUID` (:56-102).
- `is_id`: non-empty, ≤64, alnum + `-` (:175-182). Search: `q=` param or `/search/…` path,
  `+`→space only from query, whole-query percent-encode so delimiters survive
  D-Bus/AppleEvent/line delivery (:109-155). `tidaluna://` (any case) is NEVER a TIDAL
  link; validated length/whitespace, query (sign-in code) never logged (:33-46, :70-80
  mac_links.rs).
- OS registration (roteiros): `.desktop` `MimeType=x-scheme-handler/tidal;x-scheme-handler/tidaluna;`
  + `Exec=tidalfast %u` (packaging/applications/tidalfast.desktop:1-14; Flatpak test
  asserts both, packaging/test-install.sh:62); macOS `CFBundleURLTypes` tidal+tidaluna
  (packaging/macos/Info.plist:19-26) → Apple Event GURL handler (mac_links.rs:34-123,
  main-thread only, install before event loop, TF/entrypoint.rs:596-599);
  Windows HKCU `Software\Classes\tidal` (+`tidaluna`, +`Tidalfast.tidal` + Capabilities +
  RegisteredApplications, URL Protocol) in tidalfast.iss:84-108, careful uninstall
  only-if-ours (:192-212).

### 1.3 `opener.rs` (TF/opener.rs:1-100) — PORT RULE, NOT CODE
- `web_address()`: allowlist `http/https` + non-empty host, normalized, quotes/spaces
  percent-encoded; everything else (ms-settings:, file:, UNC, javascript:, tidal:,
  mailto:, bare paths) refused (:17-22, tests :67-99).
- Non-Windows: `open` crate (:26-28). Windows: raw `ShellExecuteW` + `CoInitializeEx`
  (:32-65) — the `open` crate's PowerShell launcher can be absent (#107) and
  `cmd /c start` expands `%…%` as env vars (:3-6).

### 1.4 `autostart.rs` (TF/autostart.rs:1-348) — PORT VERBATIM (no UI in it)
- Windows: HKCU `Software\Microsoft\Windows\CurrentVersion\Run`, value `Tidalfast`
  (:5-7, :28); command = `"exe"` + optional ` --minimized` (MINIMIZED_FLAG :20,
  windows_command :54-61).
- Linux: `~/.config/autostart/tidalfast.desktop` (:5-7); `desktop_entry()` quotes
  `"``$\\` escapes, `%`→`%%`, appends flag (:63-84); atomic tmp+rename (:147-153);
  compare-before-write (:144-146).
- `supported()`: false on macOS, under Flatpak (`FLATPAK_ID`), under `--profile`
  (:31-50). `OVERRIDE_ENV=TIDALFAST_AUTOSTART_TEST` for tests (:24). `program()`:
  `$APPIMAGE` else `current_exe` (:87-92) — login entry follows moves/updates.
- Windows registry via raw `windows-sys` (no winreg dep): set/remove/get/delete_key
  (:162-261). Caller: entrypoint refreshes on every start when setting on
  (TF/entrypoint.rs:562-567).
- GPUI mapping: `AppDirs.config`, `current_exe`; add `--minimized` handling at
  startup (window starts hidden, tray alive).

### 1.5 `power.rs` + `app.rs::sync_power` — PORT SHAPE
- `power.rs:10` re-exports `fastframe_power::{Ack,Activity,Conditions,Event,Power}`.
  Conditions: saver, battery, display_off, locked, online, metered/cost…
  `Budget::{Normal,Saver,Background}` (power.rs:15-26); `budget()`:
  hidden||display_off||locked → Background; saver||!focused → Saver (:29-37).
- `playback_needs_activity()`: local connected + no error + (loading||Playing|Loading)
  → hold macOS App Nap; pause/stop/error/disconnect/remote release (:44-48, test #789).
- App wiring (TF/app.rs): `Power::spawn(waker)` vs `Power::fixed(default)` in demo
  (:1036-1040); `sync_power` (:13018-13063): budget from conditions+shown+focused →
  `power.set_background()`, occlusion forces `Budget::Background` for DRAWING while
  logic keeps running (:13030-13037), reachability → `backend.network_status`,
  playback → `Activity::begin("TIDAL playback")`, `Suspending|EndingSession` → save
  history+state then `ack.done()` (:13051-13062).
- Headless invariant: eframe runs LOGIC but skips drawing for hidden/minimized/occluded
  windows, so polling + media controls stay current without a window (:13065-13069);
  tray sleep budget (app.rs:68). GPUI port must reproduce this: background tick source
  independent of window visibility.
- Linux-first power = two things: (a) Budget rules for redraw/poll cadence;
  (b) sleep inhibit while playing (logind `Inhibit("sleep",…)`; save session on
  `PrepareForSleep`). `fastframe-power` also covers IOKit assertions/mac App Nap —
  roteiro.

### 1.6 `occlusion/` (TF/occlusion.rs, occlusion/win.rs) — PORT RULE ONLY on Linux
- Windows-only problem: winit has no occlusion event there; a covered window kept
  drawing the now-playing background 30×/s (:1-13). `Watch` z-walks
  `GetWindow(GW_HWNDPREV)` vs client area (:223-267 win.rs); cheap-outs first
  (:269-281); `Above::cover()` excludes invisible/minimized/cloaked/click-through/
  tool/layered-transparent/composited-topmost/shaped/frameless (:203-220);
  rounded-corner compensation 8px@96dpi + corner squares (:307, :151-167);
  `MAX_PIECES=64` then give up = showing (:81, :143-149); check ≤ every 500ms
  while showing, every pass while covered; OUTOFCONTEXT WinEvent hooks wake at once
  (:45-54, :122-217); cloaked (other vdesktop) = covered→Background? No: hidden/
  minimized left to eframe, cloaked counts as covered-true (:230-233).
- Other platforms: "Wayland, X11 and macOS tell eframe through winit" (:20) — the
  pinned winit fork adds `Occluded` for xdg-shell suspended state (Cargo.toml:352-367).
- GPUI: do NOT port the HWND walk. Port `covered → Budget::Background for drawing
  only` and check what GPUI-KIT/winit already delivers for Occluded/minimized.

### 1.7 `thumbbar/` (TF/thumbbar.rs, thumbbar/win.rs:1-977) — WINDOWS ROTEIRO
- Pure part (portable): fixed IDs `PREVIOUS=2, PLAY=3, NEXT=4` (:30-32), `COUNT=3`
  (:35) — Windows takes the set ONCE per taskbar button, never a different set
  (:92, :341-355 win.rs); `buttons()` always 3, disabled unless has_track&&can_control
  (:92-118); middle button shows what a press WOULD do (Play vs Pause :199-220 test);
  icons drawn at system-requested size from unit-square shapes, colored by SYSTEM
  theme, not app theme (:130-191, :526-529 win.rs reads `SystemUsesLightTheme` +
  high-contrast fallback :492-524).
- Win part: hand-written `ITaskbarList3` vtable — order IS the interface
  (win.rs:55-93, IID :55); `HrInit`+`ThumbBarAddButtons`+`ThumbBarUpdateButtons`
  only (:9-10); WNDPROC subclass via `SetWindowLongPtrW` + `TidalfastThumbbar` prop
  (:176-248); waits for `TaskbarButtonCreated` (:189-191, :623-649); Explorer restart
  → counter → re-ADD not update (:410-422, test :930-976); COM apartment per toolbar
  thread (:467-488); `make_icon` DIB→HICON with alpha, GDI-leak test (10k object cap,
  :846-884); vtable-offset self-test against real Explorer object (:806-844).
- Distinction that matters: SMTC (media keys + volume overlay, own hidden window,
  outlives visible window) ≠ thumbbar (real window's preview, dies with it)
  (thumbbar.rs:3-15). Both must be driven from same `ThumbState`.

### 1.8 `tray` + `tray_exit.rs` — PORT EARLY (Linux)
- `fastframe-tray::Config{id:"tidalfast", title, icon: app_icon_rgba,
  template_icon: tray_template_rgba, themed_icon:true, menu_on_click:false,
  menu:[Show/Hide, Play/Pause, Next, Previous, sep, Quit]}` (app.rs:904-925);
  `Tray::spawn(config, waker)` gated by `AppOptions.tray` (:1032-1035);
  `set_label(TRAY_PLAY_PAUSE, …)` on playing flip inside `sync_media_controls`
  (:4453-4459); `Tray::idle` for macOS menu-bar headless (entrypoint.rs:700-701).
- Flatpak-shaped-bus test (tests/tray.rs): registers with UNIQUE connection name
  (never owns a name), `Activate` → `Event::Toggle`; `is_shown()==false` with no
  watcher → close QUITS instead of hiding (:56-73) — port this rule.
- `tray_exit.rs:17-25`: on Linux `mem::forget(tray)` — ksni 0.3's service thread
  `select!`s bus-NameOwnerChanged vs handle channel with no else arm; bus already
  gone (WSLg restart/logout) → panic at exit, and release build has `panic="abort"`
  (Cargo.toml:300). Elsewhere: `catch_unwind(drop)` + warn. `App::drop` releases tray
  first (app.rs:338-342).

### 1.9 `notch.rs` + `mac_notch.rs` + `mac_menu.rs` — MAC ROTEIROS (+ portable logic)
- `notch.rs` is 90% portable pure logic: `NotchCommand` 8 variants → `model::Action`
  (:3-28); `NotchTrackInfo` (:31-45); show/schedule/perform predicates (:48-97);
  metadata-diff + expand-only crossfade (:99-124); 1-second-granularity incremental
  changes (:139-154); geometry: notch_w=min(200,screen), gap 8, card 400×148
  (:171-208). Static COMMANDS+WAKER queue (:211-242) mirrors control-channel pattern.
- `mac_notch.rs` (~1500 lines, AppKit): borderless `NSWindow` level 25, behaviors
  CanJoinAllSpaces|Stationary|FullScreenAuxiliary|IgnoresCycle; HUDWindow vibrancy +
  custom canvas (seek bar white 4pt/white 20% track, 12pt thumb); 60ms hover-expand
  dwell, 400ms collapse linger, 260/200ms animations; artwork bg-thread ≤10MB +
  generation guard + main-thread apply; VoiceOver AXSlider role. Rebuild natively in
  GPUI later; keep predicates + geometry + timings.
- `mac_menu.rs`: full menu bar + Dock menu via `class_addMethod(applicationDockMenu:)`
  (:329-375); separate `DOCK_COMMANDS` queue — Dock works while windowless, only the
  background frame reads it (:73-80); Edit items routed to handler because winit's
  view implements no selectors and menu chords would steal focus (:251-275);
  `set_playing()` flips Dock label (:133-137, :4453-4465 app.rs call).
- `mac_touchbar_crash_guard.rs`: swizzle `WinitView removeObserver:forKeyPath:`,
  swallow ONLY `_NSTouchBarFinderObservation` NSRangeException, rethrow rest
  (:34-125). GPUI-KIT may use its own view class — re-verify class name if crashes
  on close appear; the KNOWN_BENIGN_MARKER filter pattern ports directly.

### 1.10 `ui/audio_output.rs` + `ui/compact.rs` — SHAPES TO PORT
- Status line builder (audio_output.rs:40-104): bit-perfect
  `"Bit-perfect · 24-bit / 96 kHz → DAC (exclusive)"` + `"hardware volume"`; exclusive
  but lossy (not bit-perfect — lossy has no bits to preserve); `bit_perfect_requested`
  + `fallback_reason` vs `starts with next track`; shared reasons list: shared mode,
  `resampled to X`, `equalizer on`, `volume below 100%`, `normalized`. Tests :276-322.
- Probes: background thread `exclusive::capabilities(name)→describe()` cached per
  device, repaint on arrival (:106-141); shown on Windows only (:156-166) — on Linux
  formats are "known once the device plays" (exclusive.rs:161-173).
- Controls: resampler-quality segmented (Same-as-TIDAL/System/Standard/High/Best,
  :169-228) when NOT bit-perfect; `release_device_when_paused` switch when bit-perfect
  (:239-249); every change → `Action::RestartEngine`.
- Settings behind it (settings.rs): `device_name` :324, `audio_device: Option` :328,
  `audio_buffer_ms` :333 (default `DEFAULT_BUFFER_MS=100`, sink.rs:147-151;
  `BUFFER_MS_RANGE=20..=500`, sink.rs:154), `bit_perfect` :348,
  `bit_perfect_devices: BTreeMap<String,bool>` :516, `release_device_when_paused` :519
  (default true :663), `launch_at_login`/`start_minimized` :638-639,
  `compact_size/pos` :637+; `COMPACT_SIZE=[320,320]` :278, `COMPACT_MIN_SIZE=[200,200]`
  :280, distrust saved sizes >900 (compact.rs:71-83).
- Compact window (compact.rs:1-60 measured from TIDAL CSS — port NUMBERS, not egui):
  chrome fade `.2s ease-out`, gradient black 35%→70% 7 stops (:35-43), exit/lyrics
  32pt frosted circles at 12,12 (:292-326 + round_button :328-393), title bold16
  (14 ≤280w), heart hidden ≤280 (NARROW=280 :45), progress 4px white/white-20%
  (:542-588), prev/play/next 8px apart (:397-413), lyrics 25pt semibold from y=56,
  sung 100%/others 55%+90% scale, `.46s cubic-bezier(.4,0,.2,1)` +90ms (:30-33);
  frameless+always-on-top+own taskbar entry, replaces main window (single window/taskbar
  entry → single-instance handoff unchanged, :56-66); geometry in LOGICAL pixels
  (zoom-1.1 drift bug documented in tests :785-807 — don't repeat); offscreen recovery
  on open (:86-101).

### 1.11 Exclusive engine core (`tidal_engine/exclusive{,.rs,/alsa,/reserve,/ring,/wasapi}`)
- `exclusive.rs`: `Want{rate,bits,channels}` (:43-48); `Device` trait
  name/format/write/play/drain/flush/pause/has_volume/set_volume (:98-119);
  `Refusal::{Unsupported,InUse,NotAllowed,NoDevice,Platform,Failed}` + `reason()`
  (:68-95); `Capabilities{rates,bits,float}` + `describe()` (:123-152);
  `PROBED_RATES` 8 rates to 384k (:155-157); `platform_opener()` per-OS (:181-200);
  `candidates()` ordering — lossless: own depth → wider int (zero-padded, still
  bit-perfect) → f32; lossy: f32 first; NEVER fewer bits than music (:207-226);
  `is_bit_perfect`: ≤24-bit into valid_bits≥bits or float (:229-234);
  `encode()`: f64 ±1.0 → LE ints, zero-pad-up, clamp overshoot, no dither (:240-258);
  `relative_db()`: slider turns device DOWN from where system had it, never above;
  top-of-slider = untouched; ≤0 = None/mute (:266-273);
  `ExclusiveSink`: holds device across same-format tracks (gapless, :443-480),
  drains+reopens on format change, shared-chain fallback + `OutputStatus` report
  (:383-410), `IN_USE_TRIES=4` × 150ms (:279-280, :429-438), `DRAIN_TIMEOUT=2s` (:282),
  queue = `buffer_ms×2 ≥ MIN_QUEUE=200ms` (:285, :360), `stop()` drains + releases by
  default, `pause()`-hold keeps device silent for instant resume (:539-551),
  `write()` honors `AudioControl::waiting_for_track` skip-pacing (:554-569),
  reopen-on-loss (:592-624). Offline proof: byte-for-byte WAV/FLAC harness
  (:849-1231), known-signals × every container (:1151-1200).
- `alsa.rs` (Linux exclusive — THE F5 blueprint): `hw:CARD,DEV` target (:34-47);
  format map S16LE/S243LE/S32LE(+S24LE-low-aligned)/FloatLE (:52-62), 24-in-32 written
  HIGH then shifted for S24_LE (:294-298, test :720-739); `resolve()`: card-specific
  name → ALSA hint-desc first line → default card (:67-90); `card_and_device` parses
  `hw:/plughw:/front:/sysdefault:` CARD=/DEV= (:96-114); default via `Ctl("hw")`
  (:132-149); label "Card, Device" (:152-167); `OPEN_TIMEOUT=6s`, device buffer
  100ms/4 periods (:30-32); own render thread + `Shared` ring, `start_at=capacity/2`
  (:189-237, :322-343); open order: **reserve → open pcm → probe candidates via
  HwParams test → rate_resample OFF → start_threshold=buffer−period** (:380-453);
  EBUSY after granted reservation → one 150ms retry (:653-659); refusal map:
  EBUSY→InUse(holder name or generic), EACCES/EPERM→NotAllowed("audio group or
  sandbox"), ENOENT/ENODEV/ENXIO→NoDevice (:346-365); `HwVolume`:
  Master>PCM>Digital>Headphone>Speaker>Line Out (:523-530), dB or raw steps,
  restore-on-drop (:633-645), `relative_db` from original (:609-630);
  EPIPE/ESTRPIPE → try_recover (:500-506). NO mac exclusive ("macOS has no exclusive
  output", app/plugins.rs:2574) — CoreAudio hog is Talune's, §2.
- `reserve.rs` (the reservation dance — port ~verbatim): protocol
  `org.freedesktop.ReserveDevice1` (JACK's), bus `…ReserveDevice1.AudioN`, path
  `/org/freedesktop/ReserveDevice1/AudioN` (:52-58); `PRIORITY=10` — above
  PulseAudio 0 / WirePlumber −20, below JACK (:20); `RequestRelease` always false:
  we hold till drop, others wait for name (:69-71); own thread + own
  current-thread tokio runtime, `TIMEOUT=3s` (:95-148); two-phase: request name
  (DoNotQueue) → ask holder → re-request with ReplaceExisting (:159-211);
  `owned()` maps NameTaken (:215-223); Refused(holder ApplicationName) vs
  Unavailable(no bus) → open anyway (:24-34). Flatpak needs
  `--own/talk-name=org.freedesktop.ReserveDevice1.*` + `--own=org.mpris…` (yml:30-40).
  Test pattern: private bus via dbus-run-session (:264-317). No RTKit here —
  `sink.rs:1098` rtkit note is about SHARED-path thread priority (`take_precedence`,
  engine mod.rs:272).
- `ring.rs` (port ~verbatim): Mutex+Condvar `Shared/Ring` (:17-31);
  `start_at = capacity/2` whole frames (:35-37) so device never starts on one packet;
  `write` blocks while over capacity & playing (:67-85); `drain(timeout)` sets
  `draining` (starts on remainders) with timeout reset (:92-110); `take_into`
  whole-frames + silence fill (:114-126); `fail()` drops queue (:130-135).
- `wasapi.rs` (Windows roteiro): event-driven exclusive
  `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`; probe `IsFormatSupported` extensible-first,
  plain-PCM-only for 16/packed-24 (:425-452); `NOT_ALLOWED` message points at
  Sound settings → Advanced (:338-340); `BUFFER_SIZE_NOT_ALIGNED` → re-query aligned
  (:469-480); MMCSS "Pro Audio" (:528/:599); `EndpointVolume` hardware-check +
  restore (:224-284); `capabilities()` probe on own COM thread over PROBED_RATES
  (:606-705); drain = 2 periods (:135-140).

### What NOT to port (egui/Luna specifics)
egui painting (compact contents/gradient mesh/galleys, player_background spin),
`ViewportBuilder`/eframe shell/hide-to-tray window juggling, `egui::Id`/temp-data
plumbing, `ctx.request_repaint_after` cadence (GPUI has own scheduling), tiny-skia
glyph raster (GPUI assets), `beacon`/demo/shots code, Luna plugin host, i18n catalogs
(copy STRINGS like status lines, not the catalog system).

---

## 2. Talune exclusive audio

### 2.1 Shape (MONO, author-unreviewed MAP — may contain errors)
- `interface/src/lib.rs:1-118`: `PcmFormat{sample_rate,channels,bits,valid_bits}` (:4-9);
  `OutputMode::{Exclusive,Shared}` + `from_exclusive` (:19-32);
  `Fallback{reason: FallbackReason::{DeviceNotFound,DeviceBusy,FormatUnsupported}, message}`
  (:34-46); `OutputError::{Disconnected,Busy,NotFound,FormatUnsupported,Other}` (:48-54);
  `Output` trait: format/mode/bit_perfect/device_id/device_name/fallback/
  `write(&mut,&[u8])->usize`/flush/played_frames/pause/resume/drain (:76-89);
  `OutputFactory::open(format,device,mode)` + `devices()` (:91-100).
- Linux `linux/src/output.rs:1-426` — shared AND exclusive in ONE struct, NO separate
  sink: `DEFAULT_DEVICE="default"`, `DEFAULT_DEVICE_NAME="Padrão do sistema
  (PipeWire/WirePlumber)"` (:11-12); format map adds `(32,24)→s24()` and
  `(24,24)→s24_3()` (:28-36); `direct_device()`: `hw:N` id → `Card::new(N)` name, else
  FIRST `CardIter` card (:60-72); exclusive open of direct id; on
  `Busy|FormatUnsupported` falls back to default shared TAGGED with
  `Fallback{DeviceBusy,…"exclusivo recusado; usando o padrão PipeWire"}` (:273-310);
  `bit_perfect = mode==Exclusive` (:143) + strict post-hoc rate check (:94-98);
  `write` = single `writei`, EPIPE → `prepare` + return 0 (:190-210);
  `pause/resume` = `snd_pcm_pause` (:226-236) — NOT drain+close;
  `played_frames = submitted − delay()` (:221-224); `devices()` = default + `hw:N` per
  card (:314-332); error classification incl. EINVAL/ENOTSUP→FormatUnsupported,
  EPIPE→Disconnected (:17-26).
- Windows `windows/sidecar/src/win.rs`: full WASAPI (shared+exclusive in one struct):
  HRESULT map INVALIDATED→Disconnected, IN_USE/NOT_ALLOWED→Busy,
  UNSUPPORTED→FormatUnsupported, NOT_FOUND→NotFound (:8-32);
  `ContainerMap::{Direct,Expand24in32,Pack32to24}` + `container_map()` (:66-93) —
  same zero-pad-up idea as TidalFast; `EXCLUSIVE_BUFFER_PERIODS=16`,
  `EVENT_WAIT_MS=50`, `DRAIN_TIMEOUT=2s` (:13-16); `probe_exclusive_formats`,
  `WasapiOutput`, `list_devices`, default-watcher (`default.rs`: reopen_fallback…).
- macOS `apple/apple-audio/src/coreaudio.rs`: hog-based exclusive: `take_hog()` =
  `get_hogging_pid` → `toggle_hog_mode`, success iff OUR pid holds it (:367-383);
  `HogGuard::disarmed/arm/release` (:83-100), `hog.release()` on negotiate failure
  (:93-95), `disarm` after unit built (:182), release-on-stop (:222-229);
  `negotiate_physical(wanted)` → `bit_perfect` bool, else
  `Fallback{FormatUnsupported}` (:91-101); `AliveListener` + register (:110-113);
  rtrb ring (I16/I32 by `bits≤16`), 2s buffer (:141-180); `format.rs`
  select_physical/is_bit_perfect.
- `session/` = sidecar session protocol (domain/frame/protocol/server/state) — NOT a
  media session; no SMTC/MPRIS equivalent.
- Docs flag the fragile spots themselves: hog on macOS 13+ never exercised after
  import migration; hog-busy phase "second fragile point"
  (docs/specs/2026-11-05-macos-s5-validation.md:135-183).

### 2.2 Cross-check vs reviewed repos (TA, talune-core)
- `TA/apple/apple-audio/src/coreaudio.rs` ≡ MONO apple file (same HogGuard flow,
  same `take_hog`/`release_hog`, same validation-spec caveats mirrored in
  TA/docs/specs/… — reviewed status included the caveats, good sign).
- `TA/windows/sidecar/` (lib.rs:1-23: default/pipe/session/win) ≡ MONO windows/sidecar
  layout; same HRESULT table and ContainerMap approach.
- `TA/interface/src/lib.rs` = same Output/OutputFactory contract as MONO session
  expects.
- DIVERGENCE: MONO `linux/` (exclusive ALSA in `talune-audio`-style interface) has
  NO counterpart in TA — TA has `apple/`, `windows/`, `interface/`, `session/`,
  `docs/`, `scripts/` but no `linux/` dir (verified by directory diff). So the Linux
  exclusive path is monorepo-only = UNREVIEWED. Treat its shortcuts as suspect:
  (a) NO ReserveDevice1 dance (opens `hw:N` raw → will EBUSY against PipeWire-held
  cards; TidalFast §1.11-reserve is the missing piece); (b) `pause`=snd_pcm_pause
  vs GPUI contract drain+release; (c) default card = first CardIter, not ALSA
  default (TidalFast resolves "default" card properly); (d) id-only `hw:N` naming, no
  friendly-name/hint matching; (e) single-writei + `Ok(0)` on xrun vs looped write.
  Port the INTERFACE shape (PcmFormat bits+valid_bits, OutputMode, Fallback…) and the
  ContainerMap/hog/table ideas; do NOT port the Linux open path as-is.
- `talune-core/crates` (api/cli/engine-dispatch/engine-pipe/library/playback/player):
  grep for MPRIS/mpris/SMTC/media-key/tray/dbus/zbus → NO matches. Confirmed: Talune
  does nothing for desktop media integration — no reference to reuse, no conflict.

### 2.3 Media keys / MPRIS in Talune: none. (Same grep: nothing.)

---

## 3. Media integration: TidalFast (all via `fastframe-now-playing` v0.5.1)

The crate is a black box (source NOT in cargo checkouts — only smithay was
downloaded; API reconstructed from call sites):
- Identity: `App::new("tidalfast", "Tidalfast")` + `uri_schemes=[tidal,https,http]`
  (app.rs:847-851). `MediaControls::start(app, waker)` iff `AppOptions.media_controls`
  (app.rs:1008-1010); `desktop_entry("tidalfast")` aligns app-id with .desktop incl.
  Flatpak (`FLATPAK_ID`, entrypoint.rs:289-295).
- Push (every frame, `sync_media_controls`, app.rs:4405-4466): `controls.update(MediaState{
  playback: Playing|Paused (loading reads as paused), track{id:uri,title,artists,album,
  duration,art_file (Win/mac FILE),art_url,url:uri}, position, volume 0..1,
  shuffle, repeat: Off|Track|Playlist})`. macOS pre-claims last session track at
  startup (:1018-1030). Tray label + mac Dock label + control snapshot ride the same
  fn (:4453-4465).
- Pull: `controls.commands()` → `MediaCommand::{Play,Pause,Stop,PlayPause,Next,
  Previous,SeekBy,SetPosition{track_id,position},SetVolume,SetShuffle,SetRepeat,
  OpenUri,Raise,Quit}` → app `Action`s (:4289-4347); `SetPosition` filtered by uri
  match (:4316-4319); `OpenUri` → search-parse or PlayContext (:4329-4339).
  `controls.seeked(position)` on engine seek_sequence change = MPRIS Seeked signal
  (:3118-3122). Replay-of-same-track counts as seek (#587, types.rs:253-257).
- Media-key dedupe: plugin RegisterHotKey (Windows-only, hotkeys.rs:5-9,
  VK_MEDIA 0xB0/0xB1/0xB2/0xB3 :83-91) vs native controls share per-kind last-press
  timestamps; second report within `SAME_PRESS=400ms` dropped (hotkeys.rs:28-69;
  app.rs:4294-4307).
- Artwork: MPRIS gets `art_url`, desktop fetches (no extra download, Linux);
  Win/mac get local FILE (mac aborts on failing remote image) — `media_art_file()`
  with cache lookup + prefetch unless metered (:4349-4382).
- Position tracking source: `LocalState{track: LocalTrack{uri,title,artists,album,
  art_url,art_small_url,duration_ms}, position_ms, position_at, output_delay_ms,
  playback, loading, shuffle, repeat, volume:u16, can_control…}` (types.rs:195-278);
  `NowPlaying` view-model adds device/kind/resuming/can_set_volume (app.rs:228-256).
  `can_control` false for restricted remote devices (:1992) → thumbbar/SMTC disable.
- Metadata shape for MPRIS: track-id = `tidal:…` uri (OpenUri-able), title/artists/
  album, duration_ms, art_url; CanControl ≈ can_control; position = position_ms.

## 4. Our current state (GP main)

- `desktop-platform` (no GPUI in it — keep): `paths.rs` AppDirs{config,state,cache},
  `for_app()` XDG-aware + `under()` for tests/profiles (:1-44);
  `fs.rs` write_atomic/write_private(0o600) tmp+fsync+rename (:8-21 — same pattern
  autostart needs); `secrets.rs` SecretStore + MemoryStore, 30s OP_TIMEOUT (:14-44).
  MISSING: single_instance, link, opener, autostart, power, tray, mpris modules.
- `audio-out`: `Output{start,write,pause,resume,stop,played_frames}` + `OutputFactory`
  (output.rs:76-98); CONTRACT: pause drains+releases & freezes clock, resume reopens
  same params WITHOUT zeroing played_frames (:67-89). `AlsaOutput` = shared `default`
  only: PERIOD 1024 / BUFFER 4096, EPIPE→prepare, single-format-map S16/S32
  (linux.rs:24-90, :133-186); software `played` counter, ≤period error (:13, :92-93);
  `AlsaFactory{device:"default"}` name "alsa" (:219-240); `fake` behind
  `test-support` (lib.rs:17-20). Exclusive must: honor pause-drains (release_on_pause
  → close; hold → drain+pause-stream, cf. ExclusiveSink.stop), keep played_frames
  across reopen (engine-side counter wrapper), extend StreamParams with bits+valid_bits
  (Talune PcmFormat shape), add device enumeration (hw:N + friendly names).
- `app/main.rs`: NO single instance (dup engine + future MPRIS fight); args only
  `--play` ids (:40-59). Runtime: `app::runtime` static 2-worker tokio
  (`spawn`+`runtime()`, runtime.rs:12-36) — the thread zbus/MPRIS/reserve code can
  live on. `Player::new(session, settings, state_dir, cx)` → AlsaFactory default,
  NoAudio fallback (player.rs:420-422); generation guards on every resolve
  (player.rs:496-497, :571, :627, :720, :924…); `PlayerState::{Idle,Loading{id},
  Playing{id,paused,position_secs,duration_secs,actual_quality},Notice}` (:172-188);
  controls toggle/pause/seek/next/prev (:1574-1627); POSITION_TICK 250ms (:46);
  `snapshot()->EngineSnapshot{context_uri,order,pos,queued,current,shuffle,repeat,
  position_secs}` (engine/player.rs:211-229; player.rs:1835); `Resolver`/`Fetch`
  TIDAL-free seams (engine/source.rs:74-97); queue_session persists snapshot (Task 9).
  `shell/now_playing.rs` = in-app fullscreen view, NOT desktop integration.
- MPRIS read-model mapping (all present): current = queue_view.current + TrackMeta
  (title/artist/duration, player.rs:190-199, :1004-1036); state = PlayerState;
  position = `handle.position_secs()` (:1197-1200); volume/shuffle/repeat have engine
  Commands (SetVolume/Shuffle(bool)/Repeat, engine/player.rs:135-166); seek/next/prev/
  pause/resume/stop all exist (:152-164). Missing: artwork FILE for a picker/notif
  (have cover bytes? check image cache), device friendly names, volume percent u8.

## 5. Linux-first F5 order (dependency-ranked)

1. **Single instance** — lock+socket in `XDG_RUNTIME_DIR`, verb table + validation
   ported from single_instance.rs:263-332; per-profile names via `AppDirs::under`.
   Blocks everything (else duplicate MPRIS/tray).
2. **MPRIS** — needs only read access to Player (state/position/metadata/controls);
   zbus on app runtime; bus `org.mpris.MediaPlayer2.*`, identity + `tidal:` track-ids
   (OpenUri-able) + Seeked on engine seek; `Raise` → window show; `Quit` → save+exit.
   Reuse control-channel verbs for second-launch handoff.
3. **Tray (SNI)** — StatusNotifierItem, menu Show/Play-Pause/Next/Prev/Quit →
   Player methods; close→hide iff `is_shown()` else quit (tests/tray.rs:56-73 rule);
   `tray_exit` port (forget on Linux bus-gone, catch_unwind elsewhere).
4. **`tidal://` links** — `.desktop` MimeType + `%u` + arg→canonical-uri (link.rs port)
   → play or single-instance handoff. mac/Win registration = roteiro patterns above.
5. **Exclusive ALSA** — new `audio-out` output: reserve.rs port (~verbatim, zbus+tokio
   already in app) → `hw:` open → HwParams-probe candidates → ring thread; Device
   picker needs enumeration (friendly names via hint desc, TidalFast resolve());
   reporting needs OutputStatus-like struct for the status line; honor pause-drains
   contract; keep played counter engine-side.
6. **Device picker + status UI** — port status() strings (:40-104) + probe-on-thread
   pattern; Linux = "known once it plays" until opened (exclusive.rs:161-173).
7. **Autostart** — XDG entry via fs::write_atomic; needs `--minimized` start path.
8. **Power** — Budget cadence rules + logind sleep-inhibit while Playing + save-on-sleep
   (ack pattern). No IOKit/SMTC work on Linux.
9. **Opener** — `open` crate + web_address allowlist for external links.
10. **Occlusion** — check GPUI-KIT/winit Occluded delivery; add Background-budget rule
    only.
11. **Windows/mac roteiros** — WASAPI exclusive (wasapi.rs), SMTC (MediaControls push/
    pull shape), thumbbar (COM+IDs), CoreAudio hog (Talune take_hog), mac menu/Dock/
    notch predicates+timings, TouchBar guard, Apple-Event links. Defer; patterns above.

Constants worth lifting verbatim: PLUGIN_LINK_MAX 2048; tidal_uri ≤128 / search ≤200 /
id ≤64; SAME_PRESS 400ms; DRAIN_TIMEOUT 2s; IN_USE 4×150ms; MIN_QUEUE 200ms;
buffer×2; PROBED_RATES 8; OPEN_TIMEOUT 6s (ALSA) / 5s (WASAPI); DEVICE_BUFFER 100ms×4;
CHECK_EVERY 500ms / MAX_WINDOWS 4096 / corner 8px / MAX_PIECES 64; reserve
PRIORITY=10 / TIMEOUT 3s; COMPACT 320/200/900; thumbbar IDs 2,3,4; OP_TIMEOUT 30s.

---

## 5-line summary
- TidalFast's platform layer is pure-logic + thin OS bindings: single-instance verb
  protocol, link parser, autostart files, reserve dance, ring queue, refusal taxonomy
  and status strings port almost verbatim; only the egui/eframe/COM/AppKit shells change.
- Media integration = `fastframe-now-playing` black box (MPRIS/SMTC/NowPlaying):
  push MediaState every frame, pull MediaCommand verbs, Seeked on engine seeks,
  400ms plugin-hotkey dedupe, art_url on Linux vs cached file on Win/mac.
- Talune gives the CoreAudio-hog + WASAPI-exclusive + interface-contract reference,
  but its Linux exclusive path is monorepo-only (no reservation, pause≠drain,
  first-card default) — do not port as-is; TidalFast's ALSA+reserve is the blueprint.
- GPUI already owns every seam F5 needs: static tokio runtime, generation-guarded
  Player with full controls + EngineSnapshot, atomic fs writes, keyring, AppDirs —
  missing only the six desktop-platform modules and exclusive output + picker.
- Linux-first order: single-instance → MPRIS → tray/exit → tidal:// links →
  exclusive ALSA (reserve→hw→probe→ring) → picker/status UI → autostart → power
  inhibit → opener → occlusion rule; mac/Win (thumbbar, SMTC, notch, hog) are roteiros.
