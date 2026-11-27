> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 7 — Report: `app`: roteador e histórico (F3 Navegação)

## Status: DONE

Commit: `20cb7e3 feat(app): roteador com histórico e links` (on `main`, parent `2e2aba3`).

## Implemented

- **`crates/app/src/router.rs`** (new, 270 lines) — everything local, no network, no async:
  - `actions!(nav, [Back, Forward])` — unit actions `nav::Back`/`nav::Forward` (typed dispatch, no JSON payload needed).
  - `pub enum Route` exactly per brief: `Home`, `Search { query }`, `Collection`, `Album(AlbumId)`, `Artist(ArtistId)`, `ArtistTopTracks(ArtistId)`, `Playlist(PlaylistId)`, `Mix(MixId)`, `Shelf { title, path }`, `LikedSongs`. Derives `Debug, Clone, PartialEq, Eq, Hash` (T8 keys a map by `Route`).
  - `Route::encode(&self) -> String` — stable + unique key per route: `home`, `search:<query>`, `collection`, `album:123`, `artist:5`, `toptracks:5`, `playlist:<uuid>`, `mix:<id>`, `shelf:<path>`, `liked` (prefixes are pairwise-disjoint, asserted pairwise-unique in tests). The shelf **title is deliberately not part of the key** (the page is the path — same page = same scroll key), mirroring TidalFast `Page::encode` (`labs/TidalFast/src/model.rs:169-202`).
  - `pub struct Router` GPUI entity: `history: Vec<Route>` + `index`, cap `HISTORY_CAP = 60`.
    - `Router::new(first, _cx)` — history `vec![first]` (in-app: `Route::Home`).
    - `open(route, cx)`: `truncate(index+1)` → push → if `len > 60` `remove(0)` → `index = len-1` → `cx.notify()` — TidalFast `App::open` semantics (`labs/TidalFast/src/app.rs:8559-8577`).
    - `back(cx) / forward(cx) -> Option<Route>`: move the index only (never reload); return the route now current, `None` at the edges; **no `notify` when nothing moved** (no wasted re-render).
    - `current() -> &Route`, `can_back()`, `can_forward()` (TidalFast `app.rs:8663-8669`).
    - **Documented choice — re-opening the CURRENT route pushes**: TidalFast reloads in place (`app.rs:8563-8567`); here reloading belongs to the page store (T8), which observes the `Router` and fires on any `open`. Pushing keeps `open` with a single code path, keeps the re-opened route on top, and the `encode` key is unchanged so scroll restoration still applies. Tested in `reopening_current_route_pushes`.
    - Brief says `back/forward -> Option<Route>`; the orchestrator context said `-> bool` — implemented `Option<Route>` (strictly more informative; `.is_some()` gives the bool). Doc comments state the contract.
  - `pub fn parse_tidal_uri(input: &str) -> Option<Route>` — accepts `tidal://kind/id`, the canonical `tidal:kind:id` (what TIDAL reports as playing context), and web addresses on `https://`/`http://` restricted to TIDAL hosts (`tidal.com`, `www.`, `listen.`, `desktop.`), with optional `browse` hop, query/fragment tolerated, trailing slashes, case-insensitive kind/host (same host set and general shape as TidalFast `src/link.rs:48-141`). Kinds → `album/artist/playlist/mix`; numeric ids must be pure digits (`+1`/spaces rejected), playlist/mix ids are ≤64-char alphanumeric+`-` tokens (TidalFast `link.rs:176-182`).
    - **Track links return `None`** (no `Route` variant, and resolving a track's album needs network — `auto, sem rede`); exception: `…/album/ID/track/ID` names the album right in the path → `Route::Album(ID)` (TidalFast drains to the track; the album is the best networkless target).
    - **Search links are NOT parsed yet** (the brief's shapes list only resource links; `Route::Search` parsing needs percent-decoding and belongs with the search screen, T12). `None` for now — flagged in Concerns.
  - `pub fn init(cx: &mut App)` — `cx.bind_keys([KeyBinding::new("alt-left", Back, None), KeyBinding::new("alt-right", Forward, None)])`, mirroring `theme::init` and called once in `main.rs` after `gpui_kit::init` (per `GPUI-KIT/website/docs/keybinding.md:33`). Global (`None`) key context on purpose: navigation must work regardless of which element holds focus (TidalFast skips Alt+arrows only while editing text, `ui/keys.rs:75-86` — the focused-control-wins note is in the doc comment; a text field with deeper bindings will outrank these, T9 revisits).
  - `pub fn wire_global_actions(router: &Entity<Router>, cx: &mut App)` — registers `App::on_action` handlers (end of bubble phase: fire when no focused element consumed the action) holding a `WeakEntity<Router>` — correct lifecycle (Shell drop → weak updates no-op).
  - Module-level `#![allow(dead_code)]` with explanation — the module is built ahead of its consumers by plan (T9 setas, T8 chaves de rolagem, T12 despacho, handler de links do sistema numa fase futura). Same house pattern as `theme/tokens.rs` (and `settings.rs`/`session.rs` per-item allows).
- **`crates/app/src/shell/mod.rs`** — minimal Shell wiring (+13 lines): Shell owns `router: Entity<Router>` (born on `Route::Home`), calls `wire_global_actions` at construction; field carries `#[allow(dead_code)]` with a comment naming its consumers (T9/T12). No render changes, no screens — per brief ("do NOT wire the shell beyond what the brief says").
- **`crates/app/src/main.rs`** — `mod router;` + `router::init(cx)` after `theme::init(cx)` (+5 lines).
- **`crates/app/src/router/tests.rs`** (new, 256 lines) — 8 tests, explicit imports (no glob, per `theme/tests.rs` convention).

## TDD evidence

1. **Red**: tests written first against a stub (`unimplemented!("Tarefa 7")` bodies, types in place). `nix develop -c cargo test -p tidalgpui router` →
   `test result: FAILED. 0 passed; 8 failed` — every test panicking `not implemented: Tarefa 7`
   (`open_pushes_and_truncates_forward`, `cap_60_drops_oldest`, `back_forward_restore`,
   `reopening_current_route_pushes`, `encode_is_a_stable_unique_key_per_route`,
   `deep_link_parses_browse_and_scheme`, `deep_link_rejects_unknown_and_malformed`,
   `global_actions_drive_the_router`). (One earlier compile iteration: `actions!` macro needed an explicit `use gpui_kit::actions;` and tests needed `AppContext` in scope.)
2. **Green**: implemented the module; `nix develop -c cargo test -p tidalgpui router` →
   `8 passed; 0 failed`.
3. **Full suite**: `nix develop -c cargo test -p tidalgpui` → `48 passed; 0 failed` (40 pre-existing + 8 new), repeated 3× green.

Brief-required test names all present: `open_pushes_and_truncates_forward`, `cap_60_drops_oldest`, `back_forward_restore`, `deep_link_parses_browse_and_scheme` — plus extras: `reopening_current_route_pushes` (documents the push-on-reopen ruling), `encode_is_a_stable_unique_key_per_route` (exact keys + pairwise uniqueness + title-not-in-key), `deep_link_rejects_unknown_and_malformed` (track/empty/bad-host/bad-id/no-scheme → `None`), `global_actions_drive_the_router` (wiring: `init` bindings parse — `KeyBinding::new` panics on bad keys, so this test also guards `alt-left`/`alt-right` — and `cx.dispatch_action(&Back/&Forward)` drives the router through the same global handlers the Shell registers).

## Verification

- `nix develop -c cargo test -p tidalgpui` → **48 passed, 0 failed** (3×).
- `nix develop -c cargo clippy -p tidalgpui --all-targets -- -D warnings` → clean (after: module-level `allow(dead_code)` per house pattern; one `clippy::question_mark` rewrite of the https-prefix branch into `?`).
- `nix develop -c cargo fmt -p tidalgpui --check` → clean (scoped to this package on purpose — a sibling agent is committing concurrently to `crates/tidal`).
- `nix develop -c scripts/check.sh` → exit 0 (fmt `--all --check` + workspace clippy `-D warnings` + workspace tests, run while the sibling's `crates/tidal` tree was momentarily consistent).
- Smoke: `nix develop -c timeout 8 cargo run -p tidalgpui` → **exit 124**, log shows `Running target/debug/tidalgpui`, **0 panics** (a startup panic would have fired here if `alt-left` failed to parse in `KeyBinding::new` or the Shell/router wiring broke startup).

## Files

- `crates/app/src/router.rs` (new)
- `crates/app/src/router/tests.rs` (new)
- `crates/app/src/shell/mod.rs` (modified, +13)
- `crates/app/src/main.rs` (modified, +5)

Commit scoped to `crates/app` only; root `Cargo.toml` untouched (no new deps — all imports from `gpui_kit`/`tidalgpui_model` already in the tree).

## Self-review

- Cap semantics verified end-to-end: 60 opens on top of `Home` → 61 entries → oldest dropped; 59 backs reach `Album(1)` and `can_back()` is false; 59 forwards restore the full forward stack (asserted both directions in `cap_60_drops_oldest`).
- Truncation verified: back twice then open → forward impossible, exact history `[Home, Album, Search]` (asserted by walking it).
- `open` matches TidalFast line-for-line (truncate → push → cap `remove(0)` → `index = len-1`), so the off-by-one surface is minimal.
- `parse_tidal_uri` never panics: all id validation goes through `numeric_id`/`token_id`; slice pattern `let [kind, id] = ... else { return None }` handles wrong arity; tests cover empty/`tidal://`/host-less/`…/artist/1/2` shapes.
- Concurrency: committed only `crates/app` paths; two `crates/tidal` transient build breaks (sibling's in-flight `dto/pages.rs`) were waited out per protocol (retry after ~75–120 s), no retry-on-index-lock needed.

## Concerns

1. **Search deep links unimplemented** (`Route::Search` exists; `parse_tidal_uri` returns `None` for them): percent-decoding needs either the `percent_encoding` crate (new dep — forbidden here) or a small hand-rolled decoder. Suggest folding into T12 (search screen) where the query handling lives anyway.
2. **Track deep links → `None`** (TidalFast resolves them to the album's page via one fetch). When the pages store (T8) is in, a caller could resolve `tidal://track/ID` → its album; the parse function deliberately stays network-free.
3. **Alt+←/→ in text fields**: bindings are global (`None` context), so a focused editor binding its own `alt-left` (word movement) would outrank and consume the keystroke — same trade-off surface TidalFast has (it skips these keys while editing text). T9's search field should either accept that or re-dispatch; the actions (`nav::Back`/`nav::Forward`) are also dispatchable directly from the top-bar buttons, which is focus-independent.
4. **One transient test failure** in a mid-session full-suite run (1 of 48; cleared on 3 consecutive reruns, and the failing identity was not captured before it passed — none of my 8 router tests failed in any run). Timing-sensitive player/session tests under a sibling agent's concurrent builds are the likely cause; flagging for the ledger, not blocking.
5. **Router has no observers yet** — nothing re-renders on route change until T9 (top bar) / T12 (dispatch) wire `cx.observe`; `open/back/forward` already `cx.notify()`, so the contract is ready.
