> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# F0 — leva de correção da revisão final: relatório

Branch `main`, base `53dbd66`, 4 commits atômicos (um por item do brief), cada um
passando `nix develop -c scripts/check.sh` (fmt --check + clippy -D warnings + tests)
antes do commit. Nada em `labs/` foi tocado. O app continua com a mesma aparência
(refatoração pura; só a geometria macOS-only mudou).

## Item 1 — Paleta TIDAL global por tema (`2a94b4f` `refactor(app): paleta TIDAL global por tema`)

- `theme/tokens.rs`: `pub mod color` agora tem `pub mod dark { ... }` com os mesmos
  nomes/valores, e `pub const fn alpha(...)` ficou no nível de `color`. Testes do
  próprio arquivo atualizados para `color::dark::*`.
- Novo `theme/palette.rs`:
  - `#[derive(Clone, Debug)] pub struct Palette` com um campo `Hsla` por token de cor
    usado pelo shell (`window_bg`, `surface_10`, `text_10`, `text_20`, `text_30`,
    `fill_30`, `divider_20`, `header_chip`, `floating_surface`, `accent`,
    `image_placeholder`) — nenhum campo sem uso (`surface_10` é o hover do NavItem).
  - `Palette::dark()` construído de `tokens::color::dark` via `hsla`.
  - `impl Global for Palette`.
  - `pub trait ActiveTidalTheme { fn tidal(&self) -> &Palette; }` + `impl ActiveTidalTheme
    for App` (lê `self.global()`); funciona em `Render` (`Context<T>` derefereça para
    `App`) e em `RenderOnce` (`&mut App`) — exercitado nos dois formatos.
- `theme::init` agora faz `cx.set_global(Palette::dark())` junto com o `ThemeConfig`;
  `tidal_dark()` passou a ler `tokens::color::dark`.
- Todos os `hsla(color::...)` de `crates/app/src/shell/**` viraram `cx.tidal().<campo>`
  (helpers de `RenderOnce` recebem `&Palette` por parâmetro; `Shell`/`Sidebar`/`NavItem`/`PlayerBar`
  clonam a paleta do global). Depois da troca, nenhum arquivo em `shell/` importa
  `tokens::color` (verificado com grep).
- Teste novo `theme::tests::palette_follows_init`: após `gpui_kit::init` + `init`,
  `cx.tidal().window_bg == hsla(color::dark::WINDOW_BG)` e
  `cx.tidal().accent == hsla(color::dark::ACCENT)`.

Evidência (antes do commit 1):
- `nix develop -c scripts/check.sh` → ok; saída do crate app:
  `running 7 tests ... test theme::tests::palette_follows_init ... ok`
  (`test result: ok. 6 passed; 0 failed; 1 ignored` antes do item 3 remover o ignored).

## Item 2 — Ícones do app sob `tidal/` (`332b5bb` `fix(app): ícones do app sob o prefixo tidal/`)

- `theme/mod.rs`: `AppFiles` ganhou `#[prefix = "tidal/"]` (rust-embed), então as chaves
  são `tidal/icons/<nome>.svg`; doc comments atualizados.
- `shell::icon(name, size)` monta `format!("tidal/icons/{name}.svg")`; todos os usos
  passaram de `icon("icons/x.svg", n)` para `icon("x", n)` (18 chamadas; conferido que
  cada nome existe em `crates/app/assets/icons/`).
- Teste `app_assets_serve_own_and_component_icons` ajustado: `load("tidal/icons/player-play.svg")`
  é `Some`; `load("icons/calendar.svg")` devolve bytes iguais a
  `gpui_kit::assets::Assets.load("icons/calendar.svg")` (o ícone do kit, não o do app);
  `load("icons/inbox.svg")` continua `Some` via fallback; `list("tidal/icons/")` contém
  `tidal/icons/player-play.svg`.

Evidência: `nix develop -c scripts/check.sh` → ok, com
`test theme::tests::app_assets_serve_own_and_component_icons ... ok`.

## Item 3 — Família da fonte embutida (`39c3f44` `test(app): família da fonte embutida confere com o token`)

- Teste `#[ignore]` `registers_hanken_grotesk` apagado.
- `ttf-parser = "0.25"` adicionado em `[workspace.dependencies]` e como dev-dependency
  do workspace em `crates/app/Cargo.toml` (0.25.1 já estava no `Cargo.lock` como
  transitivo; o lock só ganhou a aresta nova, sem download novo).
- Teste novo `embedded_font_family_matches_token` (Rust puro, roda no check.sh e no
  checkPhase do nix): faz parse de `include_bytes!("../../assets/fonts/HankenGrotesk.ttf")`
  com `ttf_parser::Face` e assert que o name ID 1 (Family) é igual a
  `tokens::typography::FAMILY`.

Evidência: `nix develop -c scripts/check.sh` → ok, com
`test theme::tests::embedded_font_family_matches_token ... ok` e
`test result: ok. 7 passed; 0 failed; 0 ignored` (o ignored sumiu).

## Item 4 — Barra de título e área de arrasto no macOS (`2d263b1` `fix(app): barra de título e área de arrasto no macOS`)

Sem como testar visualmente aqui; feito por leitura do código do kit
(`crates/component/src/title_bar.rs`):

- `shell/mod.rs`: a `TitleBar` da coluna usa `.pl(px(16.0))` em todas as plataformas
  (removido o `pl(80)` do macOS).
- `main.rs`: `TitlebarOptions { traffic_light_position: Some(point(px(16.), px(20.))), .. }`
  (antes o default do kit, (9,9)). Import de `point` adicionado.
- `shell/sidebar.rs`: a linha superior de 56 da sidebar agora é stateful
  (`.id("sidebar-header")`) e tem `on_mouse_down(MouseButton::Left, ...)` chamando
  `window.start_window_move()` quando `!window.default_prevented()` — assim a faixa
  inteira arrasta a janela em todas as plataformas e o botão recolher continua tratando
  o próprio clique (espelha a lógica do `TitleBar` do kit). A marca "TIDAL" continua
  começando em x=80 só no macOS (`.when(cfg!(target_os = "macos"), pl(80))` mantido).
- Efeito colateral de lint: `FluentBuilder` deixou de ser usado em `shell/mod.rs`
  (os `.when` de plataforma saíram dali) e o import foi removido.

Evidência: `nix develop -c scripts/check.sh` → ok (7 passed, 0 failed, 0 ignored).

## Verificação final da wave

- `nix build .#default -L` → exit **0**
  (log em `/tmp/opencode/nixbuild.log`; strip/fixup normais do pacote).
- `timeout 20 ./result/bin/tidalgpui; echo $?` → **124** (o app abriu e ficou rodando
  até o timeout, sem panic; log de run vazio em `/tmp/opencode/run.log`).
- `git status` limpo; `git diff 53dbd66..HEAD --stat` cobre só `crates/app`, `Cargo.toml`,
  `Cargo.lock` e `crates/app/Cargo.toml`.
- check.sh por commit: rodado immediately antes de cada um dos 4 commits, todos ok.

## Preocupações

- Item 4 é somente leitura (macOS não testável neste ambiente Linux): a posição dos
  semáforos (16, 20) e o `pl(16)` da coluna podem precisar de ajuste fino num Mac real,
  como o próprio relatório de revisão alerta. Em Linux/Windows nada muda visualmente.
- `window.start_window_move()` na linha da sidebar não é exercitável no teste headless
  (o `start_window_move` da plataforma de teste é `unimplemented!()`), então esse
  handler só foi validado por compilação/clippy e leitura do kit.
- `ttf-parser` ficou como dev-dependency do workspace inteiro (pede o brief); o app em
  si não linka com ele.
- Minor #4 do review (`#![allow(dead_code)]` em `tokens.rs`) continua valendo e fica
  para F7, como decidido.
