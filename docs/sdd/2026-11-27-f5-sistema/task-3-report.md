# Task 3 report: MPRIS no Linux

Status: DONE (with concerns below). Commit: `e505bde feat(app): MPRIS no Linux` (one commit, on main).

## What was built
- `crates/app/src/mpris.rs` (+ `mpris/tests.rs`): zbus 5 blocking server on its own thread (`mpris`). Bus name `org.mpris.MediaPlayer2.tidalgpui`, interfaces `org.mpris.MediaPlayer2` and `...Player`, `DesktopEntry=tidalgpui`.
- Push: a `Publisher` (GPUI side) builds a `Snapshot` on every Player change, stores it in a shared slot and wakes the thread over a bounded(1) channel. The thread diffs against the last published snapshot and emits only the changed properties in `PropertiesChanged`, plus `Seeked`. `Position` is never in `PropertiesChanged`: it is read live, extrapolated from the last tick while playing and clamped to the length.
- Pull: each D-Bus method becomes a `Stamped{command, epoch}` on an async_channel. A foreground task drains it and the pure `resolve()` maps it to an `Action`. The epoch changes on every track change. Track-aimed commands (Stop/Next/Previous/Seek/SetPosition) with a stale epoch are dropped. SetPosition also checks the trackid object path and the position range. Seek past the end becomes Next. Play/Pause/PlayPause with no track are ignored.
- Metadata: `mpris:trackid` is `/com/tidalgpui/track/<id>`, `xesam:url` is `tidal:track:<id>`, plus title, artist (array), album, length (µs) and `mpris:artUrl`. artUrl is the album cover at 640x640, and absent when there is no cover.
- Loading and paused both report `Paused`, Idle/Notice report `Stopped`. CanPlay/CanPause/CanGoNext/CanGoPrevious need a track. CanSeek needs a track that is Playing or Paused. CanControl is true.
- Raise/Quit: `handoff::raise(window, cx)` was extracted from `Remote::show` and is shared. Quit is `cx.quit()`, which runs the on_app_quit session save.
- `player.rs`: `TrackMeta` now carries `artists: Vec<String>`, `album` and `cover` (from `TrackMeta::catalog` / `::plain`), and gained `CurrentTrack`, `mpris_track()`, `seek_mark()` and a cfg(test) `seed_for_test`. `Player::queue_track` patches album/cover into the meta of manually queued tracks.
- Wiring: `Shell::attach_mpris` (cfg linux), called from `main.rs`. `zbus` added to the app crate. It was already a workspace dep, so the flake needed no new libs.

## Tests (all pass)
`mpris_state_follows_player`, `seeked_signal_on_seek`, `set_position_filters_foreign_trackid`, `commands_apply_with_generation`, `art_url_points_to_cover`. They exercise the pure layer over a real `Player` on fake output, with no bus.
Bus-level test `bus_serves_properties_and_commands` is `#[ignore]`. Ran it with `dbus-run-session -- nix develop -c cargo test -p tidalgpui mpris::tests::bus -- --ignored` → ok. It reads PlaybackStatus and sends PlayPause, which arrives stamped with the epoch.

## Verification
- `nix develop -c cargo test -p tidalgpui -p desktop-platform` → 169 + 27 pass.
- clippy `-D warnings` → clean.
- `nix develop -c scripts/check.sh` → 0.
- `nix build .#default -L` → 0. It only passes after the files are committed (the flake ignores untracked files).
- Smoke `timeout 8 ./result/bin/tidalgpui; echo $?` → 124. A display exists here.
- Under a private `dbus-run-session`, with the built app running: `busctl --user list | grep mpris` → `org.mpris.MediaPlayer2.tidalgpui 1536520 .tidalgpui-wrap gusmunix :1.7 ...`. PlaybackStatus `"Stopped"`, CanControl `true`, Metadata `{mpris:trackid: /org/mpris/MediaPlayer2/TrackList/NoTrack}`, DesktopEntry `"tidalgpui"`.

## Process deviation / concerns
1. I wrote implementation and tests together, so there was no separate red run. The tests were written against the brief's names and the pure layer.
2. First `check.sh` run had `play_report::tests::quit_flushes_pending` fail ("a fila em disco não apareceu"). It passed 3 of 3 in isolation and on the second full run. It is a timing flake under load, unrelated to this change.
3. Album and cover are only known for tracks that came through the catalog. Queues restored from a saved session and tracks queued by the engine carry artist/title only, so there is no album or artUrl until the track is re-resolved.
4. Replaying the same track is not announced as `Seeked`. Seeks are detected via the player's seek counter only. A replay of the same id keeps the same epoch.
5. `Stop` is pause + seek(0), because Player has no non-destructive stop.
6. No `OpenUri`, no `SupportedUriSchemes`, no TrackList. `Fullscreen` is a read-only false.
7. zbus emits its own `PropertiesChanged` after a property setter. It carries the pre-apply value, and the real change follows from the diff once the Player applies it.
