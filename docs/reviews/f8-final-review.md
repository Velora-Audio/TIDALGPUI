# F8 "Extras": final cross-cutting review

Scope: `git diff 9aa61b2..HEAD` (17 commits, a91c733..28a27ff). Static reading only: no build, no tests, no edits.
Contract: `docs/superpowers/plans/2026-11-29-f8-extras.md`, ledger F8 rows, SDD task reports 1–6 plus `final-fix-report.md`, recon F6 §4, `d-conta.md` §14/§23–24/§45–59.

## Verdict by area

| Area | Verdict |
|---|---|
| RF1: protected video never downloads or decodes | **OK.** Refused on every fetch path that exists (details below). |
| RF2: PiP never plays alone | **Partial.** The session and generation guards are there, but the PiP and the video screen never drop the video once a track starts playing (F2). |
| RF3: upload retry never duplicates | **OK.** The "9 POSTs instead of 3" was **fixed**, not just observed. |
| RF4: feed/whats-new offline shows the last read | **OK.** A feed that was never read shows the offline blank or empty state with no spinner. Explore has no cache (accepted caveat). |
| RF5: no asset without a THIRD-PARTY entry | **OK.** The app icon, the AppImage runtime and the bundled libraries are listed. Every new `icon("…")` points to an svg that already existed. |
| HLS-TS gap | **Not a clean refusal.** Generic "Couldn't play" while the previous song keeps playing (F1). |
| playbackinfo port vs TidalFast | **Faithful on DRM.** Deviates on DASH. Video quality, `video(id)` and `similar_videos` were dropped (F4). |
| Upload vs download | **No interplay.** Separate id spaces, and downloaded copies (`.bin`) are rejected by the picker. |
| Leftovers/secrets | **Mostly clean.** The invented releases URL is not called automatically, but it is squattable (F5). |
| Parity | Video column largely **partial**. `ui/videos`, `ui/purchases` and video quality are **missing** (table below). |

### RF1 in detail: where the refusal sits
- Card play (`player.rs:822` → `tidal/src/playback.rs` `video_playbackinfo` → `dto/playback.rs` `into_stream`): EMU/BTS with `encryptionType != NONE`, a `keyId` or `drmData` returns `StreamProtected` before any URL comes back. DASH: `mpd_text` (`dto/playback.rs:315`) refuses `ContentProtection`.
- Engine retry and hold (`player.rs` `LibraryResolver::resolve`, the video branch): goes through the same `video_playbackinfo`, then `ManifestSpec::Video`. `open_source` re-parses with `video::parse_video_mpd` (`engine/src/video.rs:294`), a third refusal before any fetch.
- Download: `engine/src/download.rs:124` turns `ManifestSpec::Video` into `Unavailable`.
- PiP: performs no fetch at all (it shows only the cover), so there is no path to guard.
- HLS media: `parse_media` refuses `EXT-X-KEY`, but no runtime path fetches HLS today.
- Debug: `model::VideoStream` redacts URLs and the MPD. `UploadLink` redacts `href` and the headers. The PUT error uses `without_url()`. No new log line carries a URL or token (all `log::` lines in the diff checked).

### RF3 in detail
`api.rs` `send_create` sends a POST with `resends = 1`, so there is no resend on network errors or 5xx. `upload.rs:672` `upload_creation_is_never_resent` asserts exactly `["/v2/albums","/v2/tracks","/v2/trackSourceFiles"]`. The checkpoint-before-next-step logic, adopting a same-title release, and skipping a file that was already `received()` cover the retry path. Residual risk (documented in T3): a create whose response was lost, plus a lagging list, can leave one extra empty single.

### HLS-TS: exact user-visible behaviour
1. Clicking the **card body** opens `Route::Video` **without playing** (`cards.rs:770-776`; card `play: None`, `cards.rs:573`). The screen shows whatever `current_video` is: either nothing (title "Videos", grey 960×540 box) or a stale video. The screen has **no play button** (`video.rs:263-320`: close, PiP and fullscreen only). Same for the search top hit (`search.rs:410`) and `tidal://video/ID` deep links.
2. Only `…` → **Play** (`cards.rs:840-851`) calls `play_video`. The bar shows `Loading`. When `playbackinfo` answers with EMU (which, per TidalFast, is what real TIDAL sends), the bar shows the notice **"Couldn't play {title}"** (`player.rs:876-882`). There is no spinner dead end, but:
   - The message is generic, not "video playback isn't supported yet".
   - **No `Command::Stop` is sent**, so the song that was playing keeps playing audibly while the bar shows the notice. Unlike `apply_resolved` (`player.rs:1548-1551`), which stops the old queue when everything fails, pause and like now act on a `Notice` state.

## Findings

**F1 (IMPORTANT): HLS and protected video refusals leave the previous audio playing under a "Couldn't play" notice.**
- Where: `crates/app/src/player.rs:865-882` (`apply_video_resolved` error and HLS branches) and `player.rs:822-833` (`play_video` switches to `Loading` without stopping anything).
- Why: since real TIDAL video is HLS (EMU), this is the path *every* real video takes. The user hears the old song while the UI says the video failed, and the controls are out of sync with what is audible.
- Fix: in the HLS, protected and error branches, `if was_playing { self.handle.send(Command::Stop) }` (mirroring `apply_resolved`). For HLS, use a dedicated i18n message (for example "Video playback isn't supported yet") instead of `COULDNT_PLAY`.

**F2 (IMPORTANT): the video id leaks into the track namespace, and the current video is never cleared.**
- Where: `player.rs:823` is the only place `video_now` is set; nothing resets it. `player.rs:912` (`self.meta.insert(video id)`) and `PlayerState::{Loading,Playing}{id: TrackId(video id)}`.
- Why:
  - (a) While a video plays, `current_track()` returns `TrackId(video id)`. The player bar heart (`player_bar.rs:196-197`), the like shortcut (`keys.rs:159-160`), now playing's track and lyrics fetch (`now_playing.rs:421`) and the track menu all act on a **different catalog track** with the same number. Liking a video likes a random track on the account.
  - (b) The queue session is saved with the video as a track. After a restart `video_ids` is empty, so the restore resolves it through the **track** route.
  - (c) After an audio track starts, `video_now` stays set, so the video screen and an open PiP keep showing the old video next to the music. The inventory says the PiP "auto-closes when non-video plays" (§57); RF2 is only half met.
- Fix: clear `video_now` (and remove the id from `video_ids`) in every non-video `Load`/`play_*`. Have `current_track()` return `None` (or a `Video` variant) while `video_ids` contains the playing id. Skip the queue save for `tidal:video:` contexts.

**F3 (IMPORTANT): F8's "video plays + PiP" exit criterion isn't met in reality, but the ledger, progress and release notes say it is.**
- Where: `video.rs:322-349` (the screen is a static `img(cover)`), `PipView` at `video.rs:474-541` (cover, title and a close button), `release-notes.md:5` ("Picture-in-picture video"), ledger T1 row.
- Why:
  - No video frame is ever decoded or shown.
  - The only thing that "plays" is DASH, which the engine feeds into the *audio* `DashReader`. `video_card_play_resolves_and_starts` passes because it serves the **audio** fixture `frag.mp4` under an `avc1` MPD (`video.rs:781-820`). Nothing shows that a real video MP4 (video-only or muxed `avc1` + `mp4a`) decodes.
  - TidalFast treats DASH video as encrypted (`labs/TidalFast/src/api/tidal/manifest.rs:199`), so in practice every real video lands on HLS, which F1 refuses.
  - Net: video, `now_playing_video`, PiP and the `tidal_engine/{video,hls,ts}` items are scaffolding, not features.
- Fix: before closing, either mark video/PiP/HLS/TS **deferred** in the ledger and the exit criteria, and drop the PiP claim from `release-notes.md`, or carry an explicit follow-up task (TS→AAC demux plus frame presentation).

**F4 (MINOR): pieces of the playbackinfo port were dropped.**
- Where: `tidal/src/playback.rs` `video_playbackinfo`, compared with TidalFast `mod.rs:3242-3300`.
- What changed:
  - Same query and same Preview / Unknown / Encrypted mapping. `StreamProtected` is better than TidalFast's 403.
  - Dropped: the `video(id)` metadata endpoint. This is why `Route::Video(id)` can't load its own video, and why deep links and the search top hit show an empty screen.
  - Dropped: `similar_videos` (the "Similar videos" tab, §56).
  - Dropped: video quality selection. `engine::video::VideoQuality`/`choose` exist but nothing uses them, and Settings has no "Video quality" section (§14).
  - Deviation: a non-base64 manifest falls back to the raw text (`dto/playback.rs:192`); TidalFast fails with "not base64".
  - Deviation: DASH is accepted where TidalFast refuses it (documented).
- Fix: add `video(id)` and resolve `Route::Video(id)` from it. Track quality and similar videos as follow-ups.

**F5 (IMPORTANT): the default `RELEASES_URL` points at a GitHub owner nobody controls.**
- Where: `crates/app/src/updates.rs:26` (`api.github.com/repos/tidalgpui/tidalgpui/releases/latest`).
- Why: it is not called automatically (`check()` only runs from the buttons in `settings.rs:95/710` and `whats_new.rs:261`; `install` runs nothing at startup). But anyone who registers `tidalgpui` on GitHub controls the "TidalGPUI X is available" message and its "Release notes" link (any `https://`). That is a phishing or update-squatting vector shipped in the AppImage.
- Fix: default `update_url` to `None`, and hide or disable "Check for updates" until the author sets the real repository.

**F6 (MINOR): the PiP window has no initial size, controls or drag.**
- Where: `video.rs:122-130` sets only `window_min_size`; `PIP_WIDTH`/`PIP_HEIGHT` size the image, not the window.
- Why: the window opens at GPUI's default bounds with decorations, not 400×225 undecorated (§57). It has no play/pause, seek or "back to app" controls; `PipView` reads `is_playing()` and throws it away (`video.rs:477`). The `pip_window_is_small_and_on_top` test doesn't check the size.
- Fix: `window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(400.),px(225.)), cx)))` plus `titlebar: None`.

**F7 (MINOR): dead or leaky fields in the HLS parser.**
- Where: `engine/src/video.rs:100,194` (`MediaPlaylist.encrypted` is never set, so the check at line 194 is dead). `video.rs:78-93`: `Variant`/`HlsSegment` derive `Debug` with signed URLs. The master's `EXT-X-SESSION-KEY` isn't checked.
- Why: harmless today because nothing fetches HLS, but the TS follow-up will inherit them.
- Fix: delete `encrypted`, give the two types a redacted `Debug`, and refuse `EXT-X-SESSION-KEY` in `parse_master`.

**F8 (MINOR): `AppRun` exports `LD_LIBRARY_PATH`, which the binary doesn't need.**
- Where: `packaging/linux/AppRun:3`.
- Why: the binary already has `RUNPATH $ORIGIN/../lib`. The export leaks the bundled wayland, X11 and dbus libraries into every child process (`xdg-open`, browser, file portal), which is a classic AppImage breakage on non-Nix distros.
- Fix: remove the `export` line.

**F9 (MINOR): a video play replaces the whole queue.**
- Where: `player.rs:918-922` (`Command::Load` with a single track).
- Why: the user's queue is gone after playing one video. TidalFast plays "video + followers" (§55).
- Fix: insert the video as play-next, or restore the previous context after `Finished`.

**F10 (MINOR): no guard against uploading files from the app's own data folders.**
- Where: `crates/app/src/uploads.rs` `add_files`.
- Why: downloaded copies are safe today (stored as `<sha1>.bin`, which `upload_content_type` rejects), but nothing refuses a renamed copy or any path under the offline/cache folders.
- Fix: refuse paths under `AppDirs` data and cache in `add_files`.

**F11 (MINOR): `ui/purchases` is on the roadmap's F8 line but isn't in the plan or the ledger.**
- Where: not implemented. Uploads' "View Uploads" entry point from Purchases (§54) doesn't exist.
- Fix: record it as deferred in the ledger, or add a task.

### Questions from the brief, answered
- **Resend test, 9 → 3 POSTs:** fixed by `send_create` and asserted exactly (see RF3).
- **Feed never read, then offline:** `pages/feed.rs:270-289` shows the offline blank (manual offline) or the "feed-offline-lost" empty state. The badge keeps its count (known T2 caveat).
- **Upload vs download with the same id:** they can't collide. Uploads create new OpenAPI string ids (`upload_jobs.release_id/track_id`); downloads are keyed by catalog numeric id in `<sha1>.bin`. Nothing uploads a downloaded copy; only a file the user picks goes up, and `.bin` is rejected.
- **Generation guards:** present on `play_video` (`generation`), Feed (`era` + `marks`), Uploads (`era` + `read`), Activity (account/day plus local generation), Updates (`era`) and VideoView/PiP (`generation`).

## Parity: roadmap F8 line

| Item | Status | Where / note |
|---|---|---|
| `video_player` | **partial** | `player.rs:822-930` resolves and loads DASH into the audio pipeline. HLS: notice. No frames (F3). |
| `video_cover` (video covers on albums and artists) | **missing** | `videoCover` is ignored (`tidal/src/feed.rs:73` fixture only); nothing renders animated covers. |
| `tidal_engine/video` | **partial** | `engine/src/video.rs:1-344` has MPD refusal, `AvClock` and quality choice, but `AvClock`/`choose` aren't used at runtime. |
| `tidal_engine/hls` | **partial** | `video.rs:122-231` has master/media parsing, unused at runtime. |
| `tidal_engine/ts` | **partial** | `video.rs:265-290` does sync and packet splitting only. No PES/AAC demux (follow-up). |
| `ui/videos` (Videos page, favourite videos) | **missing** | No route or page (§55). Video cards exist only in shelves and search (`cards.rs:566`). |
| `ui/now_playing_video` | **partial** | `shell/pages/video.rs:132-455` has cover, titles and partial credits. No "Similar videos", no player chrome, not tied to the queue panel (§56). |
| PiP (part of `now_playing_video`) | **partial** | `video.rs:52-130, 457-542`: no controls, size or drag; doesn't auto-close (F2, F6). |
| `ui/explore` | **done** | `shell/pages/explore.rs`, `pages/store.rs:968`. No offline cache (accepted). |
| `ui/feed` | **done** | `shell/pages/feed.rs`, `app/src/feed.rs`. |
| `app/feed_badge` | **done** | `shell/sidebar.rs:1317` (`nav-feed-count`), `feed.rs:120`. |
| `activity` | **done** | `tidal/src/activity.rs`, `app/src/activity.rs`. |
| `ui/activity` | **done** | `shell/pages/activity.rs` (Share copies text instead of an image; documented). |
| `uploads` | **done** | `tidal/src/upload.rs`, `library/src/uploads.rs`. |
| `upload_jobs` | **done** | `library/src/db.rs` migration 10, `app/src/uploads/job.rs`. |
| `app/uploads` | **done** | `app/src/uploads.rs`. |
| `ui/uploads` | **partial** | `shell/pages/uploads.rs` has page, pick and drop (`:415`). Dialogs §51–53 and the card menu are missing (documented). |
| `ui/purchases` | **missing** | Not planned (F11). |
| `whats_new` | **done** | `shell/mod.rs:586-600`, `updates.rs:37`. |
| `ui/release_notes` | **partial** | `shell/whats_new.rs`: no accordion of past versions, no links or bold spans (§58). |
| `updates` | **done (manual)** | `updates.rs`. The URL is a placeholder (F5). Auto check and auto download are excluded by ruling. |
| `ui/update` | **partial (by ruling)** | Notice and link only. No download, install or "Later" flow (§59 deliberately cut). |
| `appimage` | **done** | `flake.nix` `packages.appimage` (x86_64 only). |
| Packaging (tarball, `.desktop`, icon) | **done** | `flake.nix` `linux-bundle`/`tarball`, `packaging/linux/*`, `scripts/check-linux-bundle.sh`. DMG/MSI go to the author (ruling). |
| Settings: video quality (§14) | **missing** | The engine enum is unused (F4). |

## Totals
IMPORTANT: 4 (F1, F2, F3, F5). MINOR: 7 (F4, F6, F7, F8, F9, F10, F11).

F8 precisa de correções: F1 (stop the old audio and give HLS its own refusal message), F2 (video id leaks into the track namespace and `video_now` is never cleared; PiP doesn't close), F3 (re-mark video/PiP/HLS/TS as deferred in the ledger and exit criteria, and fix the release notes claim), F5 (remove the squattable default `RELEASES_URL`).
