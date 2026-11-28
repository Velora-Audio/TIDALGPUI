# Task 8 — `app`: modo compacto

**Status:** DONE_WITH_CONCERNS (code, tests and build green; live Linux behaviour not verified — see Concerns).
**Commit:** `2c04216 feat(app): modo compacto` on `main`.

## What was built

- `crates/app/src/shell/compact.rs` (new)
  - Constants from the recon §1.10: `COMPACT_SIZE` 320, `COMPACT_MIN_SIZE` 200, `SAVED_SIZE_LIMIT` 900, `NARROW_WIDTH` 280, title 16 / 14, buttons 32 at inset 12 with 8 gap, progress 4 px.
  - `compact_size(saved)`: default when absent or above 900; clamped to ≥ 200. `title_size(width)`: 14 when ≤ 280.
  - `Shell::set_compact` / `toggle_compact`: entering stores `window.bounds()` in `compact_restore` and resizes to the compact size; leaving records the compact size, resizes back to the stored size, and persists. The main window is never closed or reopened, so there is one window and one taskbar entry.
  - `Shell::compact_view`: a `compact-view` root with the theme `image_placeholder` as backdrop, a two-stop scrim, an Expand button at (12,12), and title, artist, previous/play-pause/next, and a 4 px progress bar at the bottom. Geometry is in logical pixels.
- `shell/mod.rs`: `ToggleCompact` action bound to `ctrl-shift-m`; `on_action` on `shell-root` and `compact-view`; `render` returns the compact view when `settings.compact`; startup in compact mode resizes at construction; `shell-root` gets `.test_support()` so tests can find it.
- `shell/player_bar.rs`: a "Compact mode" button (`player-compact` icon) in the utilities row, dispatching `ToggleCompact`.
- `settings.rs`: `compact: bool` and `compact_size: Option<[f32; 2]>`, both `#[serde(default)]`, included in `Debug`; `set_compact_mode(...)` persists them.

## Tests

- `compact_replaces_window_single_taskbar_entry` (`shell/tests.rs`): enter → one window, `compact-view` present, `shell-root` gone, size 320×320, previous size stored; leave → size 1200×800 restored, main view back, window count unchanged.
- `compact_geometry_matches_constants` (`shell/compact.rs`): constants, the > 900 distrust, the 200 clamp, the ≤ 280 title rule.
- Extra: `compact_mode_defaults_off_and_persists` (`settings.rs`).

**Red first (confirmed):**
- Geometry, window and settings tests were written before the implementation and failed to compile (E0425/E0599: missing items).
- After the implementation, the window test failed on `try_find("shell-root")` because the element lacked `.test_support()`. It was fixed and the test then passed.

**Green:**
- `nix develop -c cargo test -p tidalgpui compact`: 3 passed.
- `scripts/check.sh` (fmt --check, clippy `--all-targets -D warnings`, `cargo test --workspace`): exit 0.
- `nix build .#default -L`: exit 0.
- Smoke `timeout 8 ./result/bin/tidalgpui`: exit 124.

## Concerns

1. **Live Linux resize is unverified and may be refused.** `main.rs` opens the window with `window_min_size` 960×600 (`layout::MIN_WINDOW_*`). On Wayland that becomes `xdg_toplevel.set_min_size` and on X11 the size hints. The compositor will probably refuse the 320×320 resize. gpui-fast 0.1.19 has no runtime min-size setter. Fix needs a decision from the author: drop `window_min_size` (and enforce the main layout minimum another way) or accept the limit. I did not change `main.rs`.
2. **Restore covers size only.** gpui's `Window` exposes `resize` but no set-position call, so the main window's origin is not restored. The size is.
3. **No cover art in the compact view.** The now-playing backdrop pipeline is private to `shell/now_playing` (`backdrop.rs` inside `now_playing.rs`), and the player bar also shows a placeholder for the cover. I did not reuse it. Wiring it is a follow-up.
4. **Gradient approximated.** gpui-fast's `linear_gradient` takes two stops, so the 7-stop TIDAL gradient is a 35% → 70% black scrim.
5. **Not implemented (kept out of scope):**
   - the 0.2 s chrome fade;
   - the heart button (the `≤ 280` heart rule is not in code, only the title rule);
   - the lyrics button;
   - seeking from the compact progress bar (display only);
   - offscreen recovery on open.
6. **Nix needs new files tracked.** The flake builds from git, so untracked `compact.rs` made `nix build` fail with "file not found". Staging it fixed the build. Worth remembering for any new file in later tasks.
7. **Live smoke not done.** The 8 s smoke run checks only that the binary stays up. The compact transition has not been seen on a real display.

## Fix: modo compacto em janela própria

**Bug (visto ao vivo no KDE Wayland):** a vista compacta aparecia, mas a janela ficava em 960×600. O `window_min_size` da principal é enviado só na criação (`xdg_toplevel.set_min_size`; no build é o `gpui-pre-linux` 0.3.14, `wayland/window.rs:286`) e não há como mudá-lo depois.

**Correção:** compacta e principal são janelas diferentes que se revezam.
- `shell/window.rs` (novo): `open_main_window` / `open_compact_window` (usadas pela inicialização e pela troca), `swap_window` (abre a nova antes de fechar a velha, então o app nunca fica sem janela; se a abertura falha, a antiga fica e a configuração volta) e `WindowSlot` (bandeja, MPRIS e instância única seguem a janela aberta).
- A entidade `Shell` é a mesma nas duas janelas: roteador, páginas, player e integrações sobrevivem. Só `LoginView` e `SearchBar` renascem (campos de texto presos à janela; o texto da busca se perde na troca).
- Principal: os `WindowBounds` ficam em memória e voltam com mínimo 960×600. Se o app abriu no compacto, a principal sai no tamanho padrão.
- Compacta: mínimo 200×200, decoração do cliente, fundo arrastável e botão de fechar (esconde com a bandeja à vista, senão sai). O fechar do gerenciador de janelas segue a regra da bandeja, ligada em cada janela. Foco próprio para o Ctrl+Shift+M.
- `compact_size` (px lógicos) é gravado ao redimensionar (disco com 300 ms de atraso e na saída) e ao sair do compacto.
- Removidos o `window.resize` e o `compact_restore`.

**Testes:** `compact_replaces_window_single_taskbar_entry` reescrito; vermelho contra o código anterior ("a compacta é outra janela"), verde depois. Cobre a troca nos dois sentidos, `WindowSlot`, o redimensionamento gravado e o atalho. O mínimo é conferido nas opções, porque o GPUI de teste não o guarda.

**Verificação:** `scripts/check.sh` 0 (dentro do `nix develop`); `nix build .#default -L` 0; smoke 124. `cargo test -p tidalgpui`: 183 passam; em 1 de 8 execuções falhou `play_report::tests::quit_flushes_pending` ("a fila em disco não apareceu"), sem ligação aparente com esta mudança.

**Pendências:** não conferido ao vivo no KDE. O X da barra de título da principal (gpui-component) chama `remove_window` direto, sem passar pela regra da bandeja (comportamento anterior, não alterado). No macOS os semáforos podem sobrepor o botão Expand da compacta.
