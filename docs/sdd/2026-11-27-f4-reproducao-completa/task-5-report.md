# Task 5 report — play report com fila em disco (F4 "Reprodução completa")

Date: 2026-11-27. Commits on `main`:

- `2e0b479` — `feat(tidal): lote de eventos para o ec`
- `0276aac` — `feat(app): play report com fila em disco`

## Implemented

- **Transport (`crates/tidal`)**: `Endpoints::ec` (new field, `Default` = `https://ec.tidal.com`); `crates/tidal/src/events.rs` with `TidalApi::post_event_batch(build)` — form POST to `{ec}/api/event-batch`, bearer + form, 10 s timeout, 401-of-token → single refresh via the existing `Tokens` pipeline and the form rebuilt with the new token (the form is built by the closure inside the token loop, so the token never reaches the log; log carries only method/fixed path/status/ms). Also `TidalApi::user_id()` / `client_id()` for the per-account events. `Tokens` gained `endpoints()` / `http()` / `client_id()` accessors. The only `api.rs` change is the one `ec:` line in the `testing::api` literal.
- **`crates/app/src/play_report.rs`** (new, ~1250 lines with tests in `play_report/tests.rs`):
  - `ListenTracker` cuts engine reports into `Listen`s: PLAYBACK_START on sound begin/resume, PLAYBACK_STOP on pause/stop/end/skip, stop+start around each seek (`seek_sequence` bump **or** a > 3 s position jump in the sampling), final stop interpolated; `listened_ms` sums only played stretches; `is_stream` = ≥ 30 s or ≥ half of a shorter track; `completed` = end within `clamp(dur/10, 1.5 s, 13 s)` (crossfade slack).
  - Event `play_log`/`playback_session` v2: payload field-by-field per recon §6, `MessageBody` adds `user{id,clientId,sessionId}` + `client{token: cid, deviceType: "desktop", version, platform}` from the access-token JWT claims, `Headers` attribute with `app-name: TidalGPUI`, `app-version` (own `CARGO_PKG_VERSION`), `os-name`, `client-id`, `consent-category: NECESSARY`, `requested-sent-timestamp`, `authorization: <raw token>` (built only inside the send closure, never logged). Honest identity: own name/version, `deviceType: "desktop"`, own platform string.
  - SQS form encoding (`SendMessageBatchRequestEntry.N.*`, both message attributes, ≤ 10 entries) + XML reply judge (accepted / `SenderFault=true` → dropped / else retry; malformed-batch codes → `Reject`; empty 200 = all accepted).
  - Disk queue `play-reports.json` (atomic write, removed when empty, damaged → empty): per-event backoff 30 s doubling to 6 h, ≤ 16 attempts, max age 14 days, max 2000 events (oldest dropped first), **per-account via `user_id` field** (events only leave with that account's token); whole-batch network failure holds everything 30 s → 30 min; `listens.jsonl` local, always, every finished listen (compact record incl. `s` = stream flag).
  - Flush every 30 s and on quit (`SHUTDOWN_FLUSH` 4 s, ≤ 5 batches of 10 per flush), wired to `cx.on_app_quit`.
  - `Settings.report_plays: bool` with `#[serde(default = "default_true")]` (default ON — ruling); OFF drops the unsent queue (`set_enabled(false)` clears + saves).
  - Videos never reported: the engine has no video type (the guard is the type system — noted), plus an `is_video_uri` guard on the listen URI for the future; videos stay in `listens.jsonl` only.
- **Player wiring** (`crates/app/src/player.rs`): `PlayReporter` is a plain struct driven by the `Player` entity (documented decision — not a GPUI entity): `Event::Started` (new `report_seq`, PLAYBACK_START), `Paused`/`Resumed`/`Held`, `Stopped`/`Finished`/`Skipped`/`QueueEnded` (listen ends), `QueueChanged` → `report_context` (sourceType/sourceId), the existing 250 ms position tick feeds the tracker (and catches > 3 s jumps), `Player::seek` bumps `report_seek`, `session_changed` → `set_account(api)` (+ `finish_listen` on sign-out), quit → `shutdown()` flush. Reporter only exists with a `state_dir` (tests without it run RAM-only).

## context_uri → sourceType/sourceId mapping (documented in `source()`)

| `QueueView.context_uri` | sourceType | sourceId |
|---|---|---|
| `tidal:album:<id>` | `ALBUM` | id |
| `tidal:playlist:<id>` | `PLAYLIST` | id |
| `tidal:mix:<id>` | `MIX` | id |
| `tidal:artist:<id>` | `ARTIST` | id |
| `tidal:track:<id>` | `TRACK` | id |
| `list:<ids>` (app direct-play context) | `TRACK` | first id of the list |
| `tidal:station:<seed>` (radio/autoplay) | seed's kind | seed's id (`tidal:station:track:42` → `TRACK`/`42`; bare `tidal:station:42` → `TRACK`/`42`) |
| anything else / empty | `""` | `""` (never null — null makes TIDAL drop the event) |

## TDD evidence

Tests written first in `play_report/tests.rs` + `events.rs` tests + `player/tests.rs` + `settings.rs` test; they failed (compile/red) before the implementation, then passed. Final runs (all through `nix develop`):

- `cargo test -p tidalgpui` → **101 passed, 0 failed** (includes `events_batched_max_ten`, `thirty_second_rule_counts`, `seek_creates_stop_start`, `setting_off_drops_queue`, `per_account_queue`, `event_retry_backoff_caps` (fake clock), `quit_flushes_pending`, `video_never_reported`, plus sqs/judge/source/claims/payload/queue-persistence unit tests, `player::tests::play_report_queues_the_finished_listen` (end-to-end wiring through the engine → disk queue), `settings::tests::report_plays_defaults_on_and_persists_off`).
- `cargo test -p tidalgpui-tidal` → **189 passed, 0 failed** (includes the 5 `events::tests`: form+bearer+token-inside-Headers, 401→one refresh→rebuilt form, non-token 401 = reply, second 401 after refresh = reply, rejected refresh = `SignInExpired`).
- `scripts/check.sh` → **exit 0** (fmt --check, clippy --workspace --all-targets -D warnings, cargo test --workspace all ok) — run after a `cargo clean -p` of the local crates (see concerns).

All network tests go against the local `TestServer` faking `/ec/api/event-batch` (127.0.0.1 only).

## Files

- Commit `2e0b479`: `crates/tidal/src/config.rs`, `crates/tidal/src/events.rs` (new), `crates/tidal/src/lib.rs`, `crates/tidal/src/tokens.rs`, `crates/tidal/src/api.rs` (1 line).
- Commit `0276aac`: `crates/app/src/play_report.rs` (new), `crates/app/src/play_report/tests.rs` (new), `crates/app/src/player.rs`, `crates/app/src/player/tests.rs`, `crates/app/src/settings.rs`, `crates/app/src/session/tests.rs` (ec in test endpoints), `crates/app/src/main.rs`, `crates/app/Cargo.toml` (adds `base64`, `quick-xml`, `rand` — all already workspace deps/lockfile, no new external crate), `Cargo.lock`.

## Self-review

- Token hygiene: token only inside the `build` closure of `post_event_batch` (per-entry `Headers` attribute + `Authorization` header); logs carry method/fixed path/status/ms; `ApiError::Network` uses `without_url()`. Test asserts the token appears in the form's Headers attribute and as bearer, and the test-server `Debug` hides bodies.
- 401 handling mirrors the GET pipeline (single refresh, `SignInExpired` on rejected refresh); any other status is returned as a reply for the SQS judge (401/403 → Retry), matching the TidalFast model.
- Per-account: queue entries carry `user_id`; `due()` filters by the signed-in account; switching accounts never mixes (test `per_account_queue`).
- OFF setting drops the unsent queue and stops queueing, while `listens.jsonl` keeps recording (test `setting_off_drops_queue`).
- Seek handling covers both announced seeks (`Player::seek` bumps the sequence) and unannounced > 3 s jumps caught by position sampling.
- One deviation from TidalFast, deliberate: the disk queue is a single `play-reports.json` with a `user_id` field per event (the recon's own model) rather than per-account files.

## Concerns

- **Concurrency with the parallel agent (Task 8, `crates/tidal`)**: we shared the working tree and `target/`. Mid-run, stale `rmeta`/test binaries from their checkout produced phantom compile errors ("Endpoints has no field ec") and one flaky session test; resolved by `cargo clean -p <local crates>` and a retry. My `api.rs` footprint was kept to a single line and committed via index plumbing so their WIP was never swept into my commits; their commits (`6100824`, `0437dd4`) landed before mine and my commit is a clean +1 on top.
- `PlayReporter::set_enabled`/`flush` and the `EventQueue` read accessors are currently only used by tests (marked `allow(dead_code)` with a comment): the settings UI that toggles `report_plays` at runtime is a later task; today the setting is read once at startup from `settings.json` (default ON).
- `actualQuality` is empty string when unknown (quality always comes from `playbackinfo` in practice); `source()` maps unknown contexts to empty strings, never null.
- The 30 s flush interval uses real time in production; the backoff/queue-cap tests use an explicit fake clock (`now_ms` parameters), so they are deterministic.
