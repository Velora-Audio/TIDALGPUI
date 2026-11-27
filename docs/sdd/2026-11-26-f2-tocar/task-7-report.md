> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 7 — relatório (player bar funcional + quality pill)

## Implementado

- `crates/app/src/shell/player_bar.rs` — reescrito: `PlayerBar` virou entidade `Render`
  que guarda `player: Entity<Player>`, o preview do arraste (`seek_drag`) e os bounds dos
  sliders (capturados no `on_prepaint`, como o `SliderIndicator` do kit). Renderiza **só do
  `PlayerState`** (mais `now_playing()`/`volume_level()` do Player):
  - `Idle` → controles desabilitados, tempos vazios, sem pílula;
  - `Loading` → `Spinner` no slot do play (32px, `text_10`);
  - `Playing` → play/pause (`player-toggle` → `Player::toggle`), título/artista, seek com
    **drag-preview** (a barra segue o ponteiro via `on_mouse_down`/`on_drag`/`on_drag_move`;
    o commit `Player::seek(frac * duration)` acontece só no `on_mouse_up`/`on_mouse_up_out`),
    tempos `m:ss / m:ss` com `tnum`, volume 0–100 com **commit ao vivo** (`Player::volume` →
    `SetVolume`), prev/next, pílula de qualidade;
  - `Notice` → linha de aviso na área da faixa (estática — o próximo evento do player
    substitui o estado; **sem auto-fade**, escolha documentada no código).
  - Seek e volume são `div`s interativas (área de hit 16px, barra 4px raio 2, trilho
    `fill_30`, preenchido `accent`/`text_10` — spec §11/§15). O `Slider` do gpui-kit foi
    descartado porque não serve à barra fina de 4px (trilho 24px + thumb 16px com anel).
  - Shuffle/repeat/output/pip ficam desabilitados (sem suporte no motor/nesta fase).
- `crates/app/src/shell/quality_pill.rs` (novo) — `pub fn quality_pill_label(q)`:
  `HiResLossless → "MAX"`, `Lossless → "LOSSLESS"`, `High → "HIGH"`, `Low → "LOW"`;
  cores pelos tokens da paleta (`YELLOW` ouro p/ MAX, `ACCENT` teal p/ LOSSLESS, `TEXT_20`
  sobre `FILL_30` cinza p/ HIGH/LOW, fundo no tom do tier a 10%); geometria do badge do
  spec §6 (h22, px 8, raio 8, texto 8/12 w700 maiúsculas). A pílula só aparece no `Playing`
  e carrega o rótulo como `aria_label`.
- `crates/app/src/shell/mod.rs` — `Shell::new` continua recebendo `Entity<Player>`, agora
  cria `Entity<PlayerBar>` e a **observa** (`cx.observe(&player, … cx.notify())`); a barra
  é `.child(self.player_bar.clone())`.
- `crates/app/src/player.rs` — extensão mínima e documentada da superfície pública (T6):
  `TrackMeta` ganhou `title`/`artist` (vindos do `PlayRequest`/catálogo) e há dois getters
  novos: `pub fn now_playing() -> Option<(&str, &str)>` (título/artista da faixa em curso ou
  a caminho no `Loading`) e `pub fn volume_level() -> f32` (o campo `volume` passa a ser
  guardado por `Player::volume`). O `#[allow(dead_code)]` do bloco de controles foi
  removido (a barra usa tudo).

## Testes (evidência)

`nix develop -c cargo test -p tidalgpui` → **38 passed, 0 failed**, incluindo:
- `shell::quality_pill::tests::label_covers_every_tier` — os 4 rótulos.
- `shell::quality_pill::tests::colors_follow_the_palette_tokens` — cores = tokens.
- `shell::player_bar::tests::pill_shows_actual_quality` — janela real com `Shell` + `Player`
  em `Playing { actual_quality: Lossless }` (servidor local + `FakeFetch` + saída falsa);
  `window.find_by_label("LOSSLESS")` existe e visível; no `Idle` não há `quality-pill`.
- `shell::player_bar::tests::seek_commit_calls_player` — **drag simulado de verdade**
  (`TestEventExt::pointer_move/down/move/up` na janela): arrasta o `seek-bar` de 25% a 50%,
  confere que **não** houve commit no meio (posição < 2,5 s), solta em 50% e confere que a
  posição ouvida pulou para ~3 s (0,5 × 6 s do fixture; o motor põe a posição no alvo do
  seek). Ou seja, o teste de comportamento de drag **foi possível** no `#[gpui_kit::test]` —
  a ruling da F1 (verificação manual) não foi necessária.

## Verificações de fase

- `nix develop -c scripts/check.sh` → **0** (fmt --check + clippy `-D warnings` workspace +
  `cargo test --workspace` — todos os crates ok).
- `nix build .#default -L` → **0** (`result/bin/tidalgpui` gerado).
- Fumaça: `nix develop -c timeout 8 cargo run -p tidalgpui` → **124**; `timeout 8
  ./result/bin/tidalgpui` → **124** (o app segue vivo até o timeout, como esperado sem display).
- Observação: o `nix build` só enxerga arquivos rastreados pelo git — antes do commit da pill
  usei `git add -N` para validar o build; pós-commit o build passa direto.

## Commits (2, atômicos, cada um compila e passa alone)

1. `ebc9034 feat(app): player bar funcional` — player.rs (getters), shell/mod.rs (observa o
   player), player_bar.rs + tests.rs sem a pílula; verificado alone (clippy `-D warnings`,
   fmt, 35 testes ok).
2. `1f92f3d feat(app): quality pill` — quality_pill.rs novo, mod.rs, a pílula na barra e seus
   testes; verificação completa acima (38 testes, check.sh 0, build 0, fumaça 124).

## Portado do TidalFast vs. novo

- **Portado (estrutura/comportamento)** de `labs/TidalFast/src/ui/player_bar.rs`:
  as três regiões da barra, o preview-then-commit do seek (`SliderEvent::Dragging` →
  `seek_preview`, `Committed` → `Action::Seek`), o volume que commita ao vivo no local,
  ícone de volume por nível (mute/mid/full), tempos `m:ss` dos dois lados, "Nothing playing"
  no Idle, 704px/37% da janela na barra de seek, área de hit de 16px do `railed_slider`.
- **Novo / diferente**: sliders como `div` com `on_drag` (o TidalFast usa `railed_slider` em
  egui; aqui o mapping ponteiro→fração usa bounds do `on_prepaint`); `PlayerBar` como
  entidade com `seek_drag`; a pílula usa a geometria do **spec §6** (h22, raio 8) em vez da
  `._badge` de 40px medida no web (o spec tem precedência por cobrir o badge) e as cores do
  brief (MAX ouro/LOSSLESS teal/HIGH-LOW cinza via tokens) em vez do glow gradiente
  pintado pixel a pixel do `quality_pill.rs` do TidalFast; `Notice` como linha estática na
  barra (lá é toast com ícone/fechar).

## Preocupações / notas

- O seek commita `frac * duration_secs` usando a **duração do catálogo** (metadados), não a
  do stream — coerente com o resto do app (o engine também clampa pelo `duration_secs` do
  `PlayRequest`).
- Ícones: todos os usados já existiam em `crates/app/assets/icons/` (`player-play`,
  `player-pause`, `player-previous`, `player-next`, `player-shuffle`, `player-repeat`,
  `player-queue`, `player-output`, `player-volume{,-mid,-mute}`, `picture-in-picture`,
  `heart`); **nenhum ícone novo foi necessário**.
- Drag fora da janela / toque (touch) não foram exercitados; o commit no `on_mouse_up_out`
  cobre soltar fora da barra.
- A pílula não é clicável (no TidalFast abre as configurações de playback) — fora do escopo
  desta task.
