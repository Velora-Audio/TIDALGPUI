# Fix final F7 (Muse)

Data: 2026-11-28. Escopo: IMPORTANT-1 + MINOR 3–7 e 9 da revisão final F7
(`Muse` como subagente; sem subagentes próprios). Fora de escopo (orquestrador):
I2, M8, M11, copy sign-off, fumaça visual.

## O que entrou

**IMPORTANT-1 — fileiras que faltavam nos Ajustes** (`shell/pages/settings.rs`):
qualidade do streaming (4 rádios), play report (toggle com a implicação de
privacidade no help), crossfade (−/+ de 1 s, 0 desliga, teto de 12 s),
autostart (toggle; a entrada XDG aplica no início e no clique), buffer
(−/+ de 10 ms, 20–500) e liberação da placa (toggle) no Áudio, fundo do now
playing (Blur/Color) na Aparência. Cada fileira grava no `settings.json`
via setters novos em `settings.rs` (`set_tidal_quality`, `set_report_plays`,
`set_crossfade_secs`, `set_player_background`, `set_autostart`,
`set_audio_buffer_ms`, `set_release_on_pause`) e empurra ao vivo no player
(`set_quality` move o teto adaptativo, `set_report_plays` liga/desliga o
reporter, `set_crossfade_secs` manda `SetCrossfade`, `set_output_options`
reinicia o motor com a fila preservada — `set_output_device` agora reusa o
mesmo `restart_output`). Chaves i18n novas em `messages.rs` + `en.po`/`pt-BR.po`
(os outros locales caem no inglês); nos testes, a sincronização XDG do
autostart é pulada (escreveria a entrada real da máquina).

**M3** — blanket `#![allow(dead_code)]` de `theme/tokens.rs` removido; os
módulos/const que a spec reserva levam `allow` com a justificativa no topo
(38 avisos virariam erro com `-D warnings`).

**M4** — `play_report.rs`: `Msg::Enabled` e `set_enabled` perderam o `allow`
(agora o toggle de report os usa de verdade); `Flush`/`Msg::Flush` mantêm o
`allow` com comentário atualizado.

**M5** — comentário "a interface do interruptor chega na F7" corrigido
(o toggle de autostart existe); idem o "Sem UI de ajuste" do `crossfade_secs`
no `player.rs` e do teto em `settings.rs`.

**M6** — botões ± do equalizador com `.disabled(gain >= MAX)` /
`.disabled(gain <= -MAX)` (não mais no-op silencioso no teto).

**M7** — a11y labels do EQ via catálogo: `eq.decrease-named`/`eq.increase-named`
com `{name}`; as duas entradas saíram do `ALLOWED` da varredura i18n.

**M9** — com volume de hardware o motor pula a mistura (amostras intactas,
bit-perfect); o status agora conta `output.blocker.crossfade-hw`
("crossfade unavailable with hardware volume") em vez de sugerir um "crossfade
on" que não acontece. Documentado em `status_line` e no `maybe_crossfade` do
motor.

## Testes (todos verdes no estado final)

- `settings::tests::new_rows_persist_and_clamp` — setters gravam e seguram
  (crossfade no teto, buffer na faixa).
- `shell::pages::settings::tests::persisted_rows_render_and_persist` — cada
  fileira nova renderiza; qualidade, report (nasce ON → usuário desliga),
  crossfade, autostart, buffer, liberação e fundo gravam no clique.
- `player::tests::settings_rows_apply_live_to_player` — qualidade move o teto
  adaptativo, crossfade segura no teto, saída reinicia uma vez (repetir não).
- `shell::pages::equalizer::tests::gain_buttons_disable_at_cap_with_catalog_labels`
  — `disabled` no ±12 dB + rótulos do catálogo.
- `shell::audio_output::tests::hardware_volume_keeps_bit_perfect` (ajustado) +
  `engine::player::tests::hardware_volume_skips_crossfade_mix` (novo) — M9.
- Preexistente `settings_route_renders_sections` precisou de janela mais alta
  (3600 px): a página cresceu e o Sobre caía fora da dobra.

Gates: `cargo fmt --check` 0, `clippy --workspace --all-targets -D warnings` 0,
`scripts/check.sh` (via `nix develop`) 0, `nix build .#default` 0, fumaça
isolada (XDG temporários) 124.

## Red-first

Vermelhos vistos e corrigidos no ciclo: `Button::disabled` sem o trait
`Disableable` em escopo (erro de compilação nas duas páginas, antes do
import); `settings_route_renders_sections` quebrou com a página mais alta
(`settings-shortcuts` fora da dobra — janela de 3600 px); `MAX_CROSSFADE_SECS`
com `expect(dead_code)` não cumprido após o uso real (atributo removido);
`tokens.rs` sem o blanket expôs 38 `dead_code` (viraram `allow` por módulo com
justificativa). Os testes novos cobrem comportamento que não existia antes
do fio (setters, `adaptive`, `restart_output`, fileiras, `disabled`, blocker
de hardware) e passam no estado final com o resto da suíte.
