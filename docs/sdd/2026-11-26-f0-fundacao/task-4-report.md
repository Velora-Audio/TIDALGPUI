> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 4 — Janela e esqueleto do TIDAL: relatório

Data: 2026-11-26. Branch `main`, HEAD após os commits desta task: `5e8a1e3`.

## O que foi implementado

Substituição da janela "hello" pelo esqueleto da janela TIDAL (tema escuro, Hanken
Grotesk), só com placeholders estáticos — sem estado de navegação, playback ou
busca:

- **`crates/app/src/main.rs`** — `gpui_kit::application().with_assets(AppAssets)`;
  no `run`: `gpui_kit::init(cx)` → `theme::init(cx)` → janela com
  `TitleBar::title_bar_options()` (título "TidalGPUI", `app_owns_titlebar_drag`),
  tamanho padrão `DEFAULT_WINDOW_*` (1440x900) centralizado via
  `Bounds::centered`, mínimo `MIN_WINDOW_*` (960x600), abrindo `Shell::new(window, cx)`.
- **`crates/app/src/shell/mod.rs`** — `pub struct Shell` (`impl Render`,
  `Shell::new(window, cx)`); composição: `TitleBar` própria (só controles de janela,
  fundo `WINDOW_BG`) + linha `h_flex` com `Sidebar` (240px) e coluna principal
  (`TopBar` + área de conteúdo rolável) + `PlayerBar` absoluto na base, largura total.
  Helpers internos `with_text_style` (aplica `tokens::typography::TextStyle`) e
  `icon` (ícone próprio de `assets/icons` por path). Área de conteúdo:
  `overflow_y_scrollbar`, `px(PAGE_SIDE_INSET)`, `pb(CONTENT_BOTTOM_PADDING)`,
  título "Home" em `PAGE_TITLE`.
- **`crates/app/src/shell/sidebar.rs`** — `Sidebar` (`RenderOnce`, sem estado):
  logo-texto "TIDAL", itens Home/Explore/Feed (ícones `house`/`compass`/`bell`,
  Home selecionado em `FILL_30`), seção "My Collection" (`HEADING_5` em
  `TEXT_30`) com Playlists/Albums/Tracks/Videos/Artists/Mixes & Radio
  (`list-music`/`disc-3`/`music`/`videos`/`User`/`radio`). Itens de 40px, raio
  `NAV_ITEM`, hover `SURFACE_10`, rótulo 14/22 w600 em `TEXT_20`.
- **`crates/app/src/shell/top_bar.rs`** — `TopBar` (`RenderOnce`) de
  `HEADER_HEIGHT`: pill voltar/avançar (36px, `HEADER_CHIP`, botões 32x32
  circulares desabilitados com ícone em `FILL_30` = branco 15%) e campo de busca
  placeholder 280x36 (`HEADER_CHIP`, ícone `Search` + "Search"), centralizado.
  Hairline inferior `DIVIDER_20`.
- **`crates/app/src/shell/player_bar.rs`** — `PlayerBar` (`RenderOnce`) de
  `PLAYER_BAR_HEIGHT` sobreposto na base, largura total, fundo
  `FLOATING_SURFACE` + hairline superior `DIVIDER_20`: capa placeholder 52x52
  (`IMAGE_PLACEHOLDER`, raio `COVER`), "Track title"/"Artist", transporte
  shuffle/anterior/play/próxima/repeat (play = círculo branco 40px, ícone
  `player-play` escuro), barra de progresso estática (trilho 4px `FILL_30`, 40%
  `FILL_WHITE`) e utilitários fila/volume à direita (`player-queue`/`player-volume`).
- **`crates/app/src/theme/mod.rs`** — removidos os `allow(dead_code)` de `hex`,
  `hsla`, `tidal_dark`, `init`, `AppFiles` e `AppAssets` (todos usados agora; o de
  `tokens.rs` permanece).

Strings em inglês, como na UI do TIDAL. Sem testes automatizados (mudança
puramente visual, segundo o guia do GPUI-KIT).

## Commits (cada um passou `nix develop -c scripts/check.sh` → 0)

1. `8474ae7` — `feat(app): janela TIDAL com tema e assets próprios`
2. `961a3f5` — `feat(app): sidebar do TIDAL`
3. `200c80e` — `feat(app): top bar e área de conteúdo`
4. `5e8a1e3` — `feat(app): player bar estático`

## Verificação (comandos e saída)

- `nix develop -c scripts/check.sh` → **exit 0** (fmt + clippy `-D warnings` + testes do workspace).
- `nix develop -c timeout 8 cargo run -p tidalgpui; echo $?` → **124** (janela ficou aberta; log: `Running target/debug/tidalgpui`).
- `nix build .#default -L` → **exit 0**; `timeout 20 ./result/bin/tidalgpui; echo $?` → **124** (janela ficou aberta com o binário empacotado).
- Verificação do épico: `nix develop -c cargo build --release -p tidalgpui` → **exit 0**.

Não foi possível capturar screenshot (o compositor Wayland disponível não suporta
o protocolo de screencopy — `grim` falhou com "compositor doesn't support the
screen capture protocol"), portanto a comparação visual com
`labs/TidalFast/docs/assets/images/readme-home-dark.jpg` fica com o orquestrador,
conforme o brief.

## Auto-revisão

- Composição corresponde ao spec §2: sidebar 240 pełna altura, coluna principal com
  top bar de 56, conteúdo rolável com inset lateral 48 e padding inferior 112,
  player bar de 88 sobreposto na base em largura total; barra de título própria só
  com controles de janela.
- Tokens usados verbatim (`SIDEBAR_WIDTH`, `HEADER_HEIGHT`, `PLAYER_BAR_HEIGHT`,
  `CONTENT_BOTTOM_PADDING`, `PAGE_SIDE_INSET`, `MIN/DEFAULT_WINDOW_*`, cores,
  `radius::NAV_ITEM`/`COVER`, `space::SCALE`, `typography::PAGE_TITLE`/`HEADING_5`/
  `HEADING_20`/`PARAGRAPH_10`/`PARAGRAPH_20`). `px(...)` aparece só em valores que
  vêm dos tokens/constantes do spec (larguras, alturas, ícones 24px) — o rem base é
  14px (BODY), então os helpers `gap_2()` etc. não producen os px exatos do spec.
- `RenderOnce` + `#[derive(IntoElement)]` para `Sidebar`/`TopBar`/`PlayerBar`/`NavItem`;
  `Shell` é a única entidade (`Render`), sem estado.
- Herança de cor: ícones `Icon` sem cor própria herdam `text_color` do contêiner;
  os desabilitados (voltar/avançar) usam `FILL_30` explícito no ícone.

## Preocupações / desvios

- **Ícone de "Artists"**: não existe ícone de pessoa em `assets/icons`; usei
  `IconName::User` do próprio GPUI-KIT (família Lucide, a mesma dos nossos SVGs),
  servido via delegação do `AppAssets`. Se quiser 100% `assets/icons`, basta
  adicionar um `user.svg` próprio e trocar a chamada.
- **`letter_spacing` dos tokens não é aplicável**: o gpui-pre 0.3.10 não tem
  `letter_spacing` no `Styled`; `with_text_style` aplica tamanho/linha/peso e o
  uppercase fica no nível da string. O `ls -0.32` do `PAGE_TITLE` e o `ls 0.6` do
  `HEADING_5` não são reproduzidos (desvio visual mínimo).
- O player bar inclui os botões utilitários fila/volume à direita (além do que o
  step 2 lista) para fiel ao screenshot de referência; são placeholders estáticos.
- A top bar tem hairline inferior (`DIVIDER_20`), como no screenshot de
  referência; o spec web §2 diz que a header só ganha linha ao rolar.
- `DISABLED_OPACITY` não foi usado (o spec §13 manda branco 15% nos arrows
  desabilitados, coberto por `FILL_30` no ícone; o `disabled(true)` do Button já
  reduz o contraste). O `allow(dead_code)` de `tokens.rs` cobre o token.

---

# Fix round 1 (correção de plano: seguir o app desktop, não o site tidal.com)

Brief: `task-4-fix1-brief.md`. Alvo visual: `labs/TidalFast/docs/assets/images/readme-home-dark.jpg`
(1600x1000); captura anterior: `/tmp/opencode/t4-active.png` (mostrava a barra do KDE
+ faixa preta do `TitleBar` vazio, sidebar web e player web).

## O que mudou

- **Janela sem JTdo sistema** (`main.rs`): `window_decorations: Some(WindowDecorations::Client)`
  nas `WindowOptions` — CSD no Linux/Windows; no macOS os semáforos ficam à esquerda
  sobre a sidebar (espaço reservado com `cfg(target_os = "macos")`, `pl(80)`).
- **Composição** (`shell/mod.rs`): raiz `h_flex` [ `Sidebar` em altura total | coluna
  principal ]; a coluna principal começa com o `TitleBar` (altura `HEADER_HEIGHT`,
  `pl(16)` fora do macOS) cujo conteúdo é o `TopBar` — os controles de janela do
  GPUI-KIT ficam no fim à direita, depois do avatar, e a linha inteira arrasta a
  janela. `PlayerBar` continua absoluto na base, largura total. Título "Home"
  removido; área de conteúdo vazia com `px(PAGE_SIDE_INSET)` e
  `pb(CONTENT_BOTTOM_PADDING)`.
- **Sidebar desktop** (`shell/sidebar.rs`): largura 240, fundo `WINDOW_BG`, borda
  direita 1px `DIVIDER_20`; linha de 56 com marca "TIDAL" (`SMALL_HEADER_TITLE`
  16/24 w700) à esquerda e botão recolher (`arrow-left-to-line` 16px `TEXT_30`) à
  direita; nav Music/Explore/Feed/Upload/Collection (`music`, `compass`, `bell`,
  `arrow-up-from-line`, `library` + chevron `arrow-right` 16px `TEXT_30`), itens de
  40px, gap 8, padding 8, raio `REGULAR`, ícone 24, rótulo 14/22 w600 `TEXT_20`,
  selecionado (Music) `FILL_30`/`TEXT_10`, hover `SURFACE_10`/`TEXT_10`; lista
  "MY COLLECTION" removida; 24 abaixo, linha "All playlists" (14/22 w500 `TEXT_30`)
  com `circle-plus` e `arrow-up-down` 16px `TEXT_30` à direita, gap 8.
- **Top bar desktop** (`shell/top_bar.rs`): pílula voltar/avançar 70x36 raio
  `FULL` fundo `HEADER_CHIP` padding 2 gap 2, botões 32x32 circulares
  desabilitados com ícone `TEXT_30`; à direita, busca 280x36 (`HEADER_CHIP`,
  lupa, placeholder "Search" 14/22 w400 `TEXT_20`), gap 12, avatar circular 32
  (`IMAGE_PLACEHOLDER`), margem direita 12; sem hairline inferior.
- **Player bar desktop** (`shell/player_bar.rs`): altura 88, padding horizontal
  18, fundo `FLOATING_SURFACE` + hairline superior `DIVIDER_20`; esquerda: capa
  52x52 raio `COVER` (`IMAGE_PLACEHOLDER`), título 14/20 w600 `TEXT_10`, artista
  12/18 `TEXT_20`, `heart` + "..." (`IconName::Ellipsis`) 20px `TEXT_20`; centro:
  shuffle/previous/play/next/repeat gap 12 — play ícone branco simples 32px (sem
  círculo), demais 24px `TEXT_20` — e linha de progresso com "0:00" 12/18
  `TEXT_20` (com `tnum` via `font_features`) dos dois lados, barra 4px raio 2 de
  largura `min(704, 37% da janela)`, parte tocada `ACCENT` (40% estático) sobre
  trilho `FILL_30`; direita: `player-queue`, `player-output`, `player-volume`,
  `picture-in-picture` 24px `TEXT_20`, gap 16.

## Commits (em cima de `5e8a1e3`, cada um passou no check.sh)

1. `3b57d37` — `fix(app): janela sem JTdo sistema e top bar na barra de título`
2. `d2f2fe0` — `fix(app): sidebar do app desktop do TIDAL`
3. `bb8b202` — `fix(app): top bar com busca à direita e avatar`
4. `0c9afc8` — `fix(app): player bar do app desktop`

## Verificação (comandos e saída)

- `nix develop -c scripts/check.sh` → **exit 0** (fmt + clippy `-D warnings` + testes).
- `nix develop -c timeout 8 cargo run -p tidalgpui; echo $?` → **124**.
- `nix build .#default -L` → **exit 0**; `timeout 20 ./result/bin/tidalgpui; echo $?` → **124**.

## Auto-revisão / observações

- A `TitleBar` do GPUI-KIT desenha os controles só quando a janela é de fato
  client-side (`window.window_decorations() == Client`), então com CSD pedido não
  há controles duplicados; o fundo padrão da barra é gradiente entre
  `background` e `title_bar` (ambos `WINDOW_BG`) — effectively transparente sobre
  `WINDOW_BG`, sem linha inferior (`title_bar_border = WINDOW_BG`).
- `pl(16)` na `TitleBar` fora do macOS substitui o padding padrão de 12px, fazendo
  a pílula voltar/avançar começar 16px depois da borda da coluna; no macOS fica
  `pl(80)` para os semáforos.
- Números tabulares: `FontFeatures(Arc::new(vec![("tnum", 1)]))` aplicado aos
  rótulos de tempo (o GPUI permite via `font_features`).
- A parte tocada da barra usa 40% estático em `ACCENT` (placeholder visual,
  como na referência); os tempos são "0:00"/"0:00" conforme o brief.
- "..." usa `IconName::Ellipsis` do GPUI-KIT (não há ellipsis em `assets/icons`).
- Sem screenshot próprio (compositor Wayland sem protocolo de screencopy); a
  comparação visual fica com o orquestrador, como no brief.
