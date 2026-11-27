> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# F0 Fundação: final review (6c619a1..53dbd66)

Reviewer: Opus 5.5 (read-only). Inputs: final-review.diff, spec, plan, progress.md, `git show` per commit, GPUI-KIT 0.11 source (`crates/component/src/title_bar.rs`, `window_border.rs`, `root.rs`), the embedded font's `name` and `fvar` tables, and a byte comparison of the app icons with GPUI-KIT's icons. Tests were not re-run (the controller verified them).

## Strengths

- **Crate graph matches the plan.** `audio-out` and `desktop-platform` have no `tidalgpui-*` dependencies. `engine` depends on tidal, model and audio-out, with no GPUI. Only `app` depends on `gpui-kit`. Every crate inherits `[lints] workspace = true`. `gpui-kit = "=0.11.0"` is pinned at the workspace level, and no crate pulls in `gpui` directly.
- **Tokens have no GPUI dependency** (`u32` in `0xRRGGBBAA` format, `TextStyle`, `Bezier`), so moving them to their own crate later is trivial. `hex`/`hsla` are covered by tests that would catch a wrong byte order (Review Focus #2). The alpha tests cover Review Focus #3.
- **`AppAssets`** uses rust-embed with `include = "icons/*.svg"` and falls back to `gpui_kit::assets::Assets`. A test covers both paths and the listing.
- **Theme init order is correct:** `gpui_kit::init`, then `theme::init` (font registered before the theme and before `open_window`), then the window. This matches `website/docs/fonts.md`. The embedded TTF's internal family name is `Hanken Grotesk` (name ID 1), the same as `typography::FAMILY`, so Review Focus #1 holds in practice.
- **The window setup uses the kit correctly.** `gpui_kit::open_window` wraps the view in `Root`, which already draws `window_border()` (shadow plus resize handles on Linux). `WindowDecorations::Client` therefore gets resizable edges without extra code. `TitleBar` skips its own controls when the compositor forces server-side decorations, and `app_owns_titlebar_drag` follows `TitleBar::window_options()`.
- **cfg handling compiles on every target.** Platform branches use `cfg!(...)` inside `.when(...)` rather than `#[cfg]` on items, so macOS and Windows type-check the same code path. No platform-only imports were added.
- **The Shell composition is clean and ready to grow.** `Shell` (Render) contains `Sidebar` and a column (`TitleBar` holding `TopBar`, plus `content_area`), with `PlayerBar` absolute on top. The children are stateless `RenderOnce` components, so later phases can give them entity handles without changing the structure.
- **Commits are atomic overall**, with Portuguese `tipo(escopo)` messages. The fix rounds are split per region (window, sidebar, top bar, player bar). Assets, theme and the rust-embed refactor are separate commits.

## Issues

### Critical (Must Fix)

None.

### Important (Should Fix)

1. **UI colours bypass the theme; the token API is dark-only and flat.**
   - **Where:** `crates/app/src/theme/tokens.rs:7-50` (`pub mod color` holds dark values only, under neutral names like `WINDOW_BG`). The shell uses them directly in 33 places: `shell/mod.rs:58-59`, `shell/sidebar.rs:46,48,68,106,120,128,132,198-199`, `shell/top_bar.rs:45,56,73-74,89`, `shell/player_bar.rs:61,63,83,91,100,107,128-226`.
   - **What's wrong:** Every view calls `hsla(color::X)` on a compile-time constant. Only GPUI-KIT's own components read `cx.theme()`.
   - **Why it matters:** The spec requires dark and light themes (Objetivos; F7 adds the light theme). With this shape, switching to light changes the kit's components but not the TIDAL views. Every call site in F1 (login screen), F2 (player bar) and F3 (pages) then has to be rewritten. This is the token/theme API that F1+ builds on, so the cost grows with every screen.
   - **How to fix (before F1 adds screens):**
     - Keep the raw values, but group them by mode: `tokens::color::dark::*` now, and `light::*` later.
     - Add a `Palette` struct with semantic fields (`window_bg`, `text_primary`, `text_secondary`, `header_chip`, `floating_surface`, `accent`, …). Build `Palette::dark()` from the tokens.
     - Store it as a GPUI `Global`, set in `theme::init`, behind an accessor such as `cx.tidal().text_secondary`. The same function that builds `ThemeConfig` should produce the palette, so the kit theme and the TIDAL palette switch together.
     - Move the 33 call sites to the accessor. It is a mechanical N1 task.

### Minor (Nice to Have)

1. **macOS title-bar geometry and drag area.**
   - **Where:** `crates/app/src/shell/mod.rs:72`, `crates/app/src/main.rs:38-40`, `crates/app/src/shell/sidebar.rs:57`.
   - **What's wrong:**
     - The traffic lights sit at window x≈9, over the sidebar. The column's `TitleBar` starts at x=240, yet it still gets `pl(80)` on macOS. That leaves 64px of dead space before the back/forward pill, compared with Linux and Windows.
     - `TitleBar::title_bar_options()` places the traffic lights at (9, 9), so in the 56px header they sit near the top instead of centred on the row (~y 20).
     - The sidebar's top 56px row is not inside a `TitleBar`. Pressing and dragging there, around the traffic lights on macOS, does not move the window. Users expect the whole top strip to drag.
   - **Why it matters:** macOS is a first-class target and cannot be checked visually here.
   - **How to fix:**
     - Use `pl(16)` on every platform for the column bar.
     - Set `traffic_light_position: Some(point(px(16.), px(20.)))` (adjust on the author's Mac).
     - Make the sidebar's top row draggable, either by wrapping it in its own `TitleBar` without children (it will not draw controls on macOS) or by calling `start_window_move` on mouse-down.
     - Add these items to the macOS test script.

2. **App icons shadow GPUI-KIT icons of the same name.**
   - **Where:** `crates/app/src/theme/mod.rs:96-102`.
   - **What's wrong:** `AppAssets::load` checks `AppFiles` first, under the same `icons/` prefix the kit uses. 69 of the 98 app icons have the same filename as kit icons. 11 of those have different paths even after normalising `stroke="#ffffff"` (for example `calendar.svg`, `share.svg`, `picture-in-picture.svg`, `arrow-up-from-line.svg`, `ban.svg`, `badge-check.svg`). Any kit component that uses those `IconName`s (DatePicker → `calendar`, among others) silently draws the TidalFast version.
   - **How to fix:** Serve the app's icons under their own prefix, for example rust-embed `prefix = "tidal/"`, so paths become `tidal/icons/x.svg`. Update `shell::icon` and the test.

3. **The ignored test leaves Review Focus #1 without an automated guard.**
   - **Where:** `crates/app/src/theme/tests.rs:46-62`.
   - **What's wrong:** Under `NoopTextSystem` the test can never pass, so it is dead weight. Nothing that runs today would catch the embedded font's family name drifting from `typography::FAMILY`.
   - **Triage:** Not blocking F1. Replace it, don't keep it ignored. Add a `ttf-parser` dev-dependency (or parse the `name` table) and assert that name ID 1 of `include_bytes!(".../HankenGrotesk.ttf")` equals `typography::FAMILY`. This needs no platform text system, so it runs in `check.sh` and in `nix build`'s checkPhase. Then delete the ignored test.

4. **Crate-wide `#![allow(dead_code)]`.**
   - **Where:** `crates/app/src/theme/tokens.rs:1`.
   - **What's wrong:** The plan called this temporary. It is still needed, because most tokens are unused until F2/F3/F7. But because `app` is a binary crate, it will also hide genuinely dead helpers that get added to `tokens.rs` later.
   - **How to fix:** Revisit in F7. Removing it is not worth churn now. If the Palette refactor (Important #1) lands, `#[expect(dead_code)]` per submodule gives a signal once the allowance is no longer needed.

5. **Two history-only blemishes. Do not rewrite published history.**
   - `fa50c09`'s `flake.nix` sets `cargoLock.lockFile = ./Cargo.lock`, but `Cargo.lock` only appears in `ee7e765`. As a result, `nix build` at `fa50c09` cannot evaluate, so that commit does not "build on its own".
   - `e90cd1b` bundles `check.sh` with the `THIRD-PARTY.md` skeleton (two concerns, though plan step 7 grouped them).
   - Future phases should add the flake package output in the same commit as the first `Cargo.lock`, or after it.

6. **The parked minors from the ledger: I agree with parking both until F2.** The player bar is rebuilt there with real state.
   - **Sidebar border crossing the player bar:** `sidebar.rs:47-48` puts `border_r_1` on the full-height sidebar, and the 75%-alpha `FLOATING_SURFACE` shows it through. Fix by ending the border `PLAYER_BAR_HEIGHT` above the bottom, or by giving the bar an opaque base.
   - **Player bar tone lighter than the reference:** this is #282828 at 75% alpha over pure black, with no backdrop blur. Revisit against the reference when the bar becomes real.
   - **Related, for F3:** the sidebar has no bottom inset for the overlaid bar. The playlist list that F3/F6 add under "All playlists" needs `pb(PLAYER_BAR_HEIGHT)` (or `CONTENT_BOTTOM_PADDING`), or its last rows will sit behind the player bar.

## Recommendations

- Do Important #1 as its own small task before F1's login screen, so F1 starts on the palette accessor.
- Hanken Grotesk is a **variable** font (`fvar` with a `wght` axis from 100 to 900, default 400). The shell relies on weights 500, 600 and 700. I could not verify whether gpui-pre 0.3.14 applies the `wght` axis on Linux, Windows and macOS. Some GPUI text backends pick the default instance or synthesise bold. During the F1 visual check, compare the 600/700 labels ("Music", the track title) against a 400 label. If they render the same, ship static instances (Regular, Medium, SemiBold, Bold) instead of the variable TTF.
- Add a short macOS/Windows test script now, even for F0. The client-side decorations, traffic-light placement and the Windows caption buttons inside a column-width `TitleBar` are platform code that has only been seen on Linux/KDE.
- The flake tracks `rust-overlay` on its default branch, and `flake.lock` pins it. This is acceptable because rust-overlay publishes no release tags. Keep `flake-utils/v1.0.0` tag-pinned as it is.

## Declined to judge

- **Spec tree lists `platform/` and a root `assets/`; the code has `desktop-platform` and `crates/app/assets/`.** The plan's Global Constraints renamed and placed these deliberately; this is a plan decision, not an implementation slip.
- **`app → tidal` dependency is absent from the spec's graph.** The plan says "app → todos", and F1's login screen needs `tidal` auth. This is a spec/plan matter for the author.
- **`engine → model` directly, where the spec has it only transitively via tidal.** The plan sets it explicitly. It is harmless and keeps the direction one-way.
- **The transport is not centred on the window** (the left and right groups differ in width). Player bar placement and the parked tone/border are F2 work, and the spec does not ask for pixel-exactness in a placeholder.
- **Progress width uses `viewport_size` (which includes the 20px Linux shadow inset).** This is a static placeholder replaced in F2.
- **NavItem hover on non-interactive placeholders, the "TIDAL" text instead of a logo, and placeholder strings in English with no i18n.** Navigation, branding and the 16 languages are F3/F7 scope.
- **Window corner rounding:** `window_radius` defaults to 0, so the square black backgrounds are correct today. Revisit only if the theme sets a radius.
- **Pixel-level fidelity of the sidebar, top bar and player bar against the reference.** The controller already did the visual comparison (t4b-active.png). I can't run the app on macOS or Windows, and pixel comparison is not required by spec "Testes".
- **`#[derive(IntoElement)]` components with `'static` ids, and the unit-struct `Shell`.** These are acceptable for static placeholders, and the plan's interface fixes this shape.
- **`flake.nix` building with `src = ./.`** A git flake only copies tracked files, so `target/` and `.superpowers/` are excluded.
- **Whether every intermediate commit passes `check.sh`.** I did not build each commit (read-only, no re-runs). Reading the diffs showed only the `fa50c09` flake issue (Minor #5).

## Assessment

**Ready to merge?** With fixes

**Reasoning:** F0 meets the plan, and the crate boundaries, cfg handling and Shell composition are sound for F1+. The one Important issue is that views read dark-only token constants instead of a theme palette. It should be fixed before F1 adds screens, because each new screen raises the cost of the light-theme work. The Minors can wait for F2/F3.
