> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 9 (F3 Navegação) — relatório

## Implementado

**Sidebar viva** (`crates/app/src/shell/sidebar.rs`, entidade `Sidebar`):
- Linhas de navegação **Music → `Route::Home`, Search → `Route::Search { query: "" }`, Collection → `Route::Collection`, Liked Songs → `Route::LikedSongs`**; o clique chama `Router::open`, e a linha selecionada segue `Router::current()` (a sidebar observa o roteador).
- Seção **"Playlists"** com as playlists do usuário, **cache-first**: no `SignedIn`, `AccountCache::load_library` pinta na hora; `user_playlists` (paginado até 50/página, teto 500) responde atrás de **geração** e entra por cima, virando o novo snapshot (`save_library`). Esqueleto (6 linhas) enquanto carrega; falha → linha de aviso "Click to retry" que re-emite com geração nova. Clique na linha → `Router::open(Route::Playlist(id))`.
- **Recolher (Ctrl+B)** persistido: `Settings::sidebar_collapsed` (novo campo com `#[serde(default)]`, retrocompatível — arquivo antigo carrega `false`), setter `toggle_sidebar_collapsed` que grava o arquivo; rail de 72px só com ícones (como o `RAIL_WIDTH` do TidalFast).
- **Overlay "tocando" (speaker) NÃO foi feito** — exigiria uma dependência nova do `Player` nesta entidade (o `Pages`/`Player` não chega à sidebar hoje); fica como opcional pendente.

**Top bar** (`crates/app/src/shell/top_bar.rs`):
- Setas voltar/avançar **habilitadas por `Router::can_back/can_forward`**; o clique despacha `window.dispatch_action(Back/Forward)` — as mesuras ações do Alt+←/→ do T7.
- **Busca numa entidade nova `SearchBar`** (decisão documentada: entidade à parte, dono do `InputState` + debounce + teclado; a `Shell` a instancia e a `TopBar` a renderiza). Input = `gpui_kit::component::input::Input` (pill 280x36 `HEADER_CHIP`, `appearance(false)`). Dropdown manual absolute embaixo do campo.
- **Debounce ~200 ms**: cada `InputEvent::Change` abre uma geração nova e agenda `cx.background_executor().timer(200ms)`; só a geração corrente dispara o `suggest` (digitou de novo = cancela); **consulta em branco nem agenda** (regra F1). Resposta aplica só na geração corrente.
- Teclado: **ArrowDown/Up** navegam a seleção (chegam ao wrapper por propagação — o input single-line não consome `MoveUp/MoveDown`), **Enter** (evento `InputEvent::PressEnter`) → `Router::open(Route::Search { query })`, **Escape** fecha, **clique** numa sugestão abre a rota do item (álbum/artista/playlist; faixa/vídeo ainda não têm tela → vão para a busca com a consulta). `on_mouse_down` com `prevent_default` segura o foco no input durante o clique.
- **Carry-forward do T7 verificado**: com o campo de busca focado, `alt-left` ainda dispara `Back` global e volta no histórico (o input não tem binding de alt-left) — coberto no teste e documentado no código.

**Settings** (`crates/app/src/settings.rs`): `pub sidebar_collapsed: bool` + `toggle_sidebar_collapsed(Option<&AppDirs>)`; `save` perdeu o `allow(dead_code)`.

## Evidência TDD

Testes novos em `crates/app/src/shell/tests.rs` (janela real `#[gpui_kit::test]` / `TestAppContext`, rede só contra o `TestServer` local no runtime real):

- `sidebar_opens_route` — clica na linha da playlist → `Router::current() == Route::Playlist(uuid)`; depois clica `nav-back` → volta para `Home`; 1 única requisição de playlists.
- `sidebar_playlists_cache_first` — snapshot em disco + resposta viva atrasada 800 ms: o cache pinta **antes** da resposta (`Ready "Do cache"`), depois a viva troca (`Ready "Ao vivo"`), exatamente 1 request.
- `suggestions_dropdown_debounces_and_navigates` — digita "d","a","f" → **exatamente 1** GET `/v2/suggestions/` com `query=daf`; dropdown abre (`suggestion-0`), setas navegam, Escape fecha, Enter → `Route::Search { "daf" }`; com o campo focado, `alt-left` → volta para `Home`.
- `settings::tests::sidebar_collapsed_defaults_and_persists` — padrão `false`, arquivo antigo sem o campo, toggle grava.

Estado **red** conferido: com as 3 comportements quebrados (clique sem abrir rota, cache não pintado, Enter sem abrir busca), os 3 testes falham (`3 failed`); restaurado → `3 passed`. Full suite: **63 passed, 0 failed** (`cargo test -p tidalgpui`).

## Verificação

- `nix develop -c scripts/check.sh` → **exit 0** (fmt --check, clippy `-D warnings` workspace all-targets, test workspace; 14 "test result: ok").
- `nix build .#default -L` → **exit 0**.
- Fumaça: `timeout 8 <bin>` → **exit 124** (app ficou vivo até o timeout; log sem URLs de stream).
- Cada commit compila sozinho e passa `cargo fmt --check` no seu próprio estado (verificado em worktree do commit da sidebar).

## Commits

- `2882e2b` `feat(app): sidebar com playlists do usuário` — settings.rs, shell/sidebar.rs, shell/mod.rs, main.rs, shell/tests.rs, shell/player_bar/tests.rs.
- `ab4df56` `feat(app): busca no topo com sugestões` — shell/top_bar.rs, shell/mod.rs, shell/tests.rs.

## Arquivos

- `crates/app/src/settings.rs` — campo + setter + teste.
- `crates/app/src/shell/sidebar.rs` — entidade `Sidebar` (cache-first, navegação, recolher).
- `crates/app/src/shell/top_bar.rs` — `TopBar` (setas vivas) + `SearchBar` (input + dropdown + debounce).
- `crates/app/src/shell/mod.rs` — `Shell` dona do roteador/settings/dirs + `shell::init` (Ctrl+B) + sidebar/search.
- `crates/app/src/main.rs` — entidade de settings + dirs passadas à `Shell`; `shell::init(cx)`.
- `crates/app/src/shell/tests.rs` — os 3 testes + harness (sessão SignedIn local, janela real).
- `crates/app/src/shell/player_bar/tests.rs` — `open_shell` atualizado à nova assinatura de `Shell::new`.

## Portado do TidalFast vs novo

- **Portado (estrutura/comportamento)**: rail de 72px com botão expandir (`rail` do TidalFast), Ctrl+B persistido em settings, cache-first da coleção, debounce de sugestões, setas/Enter/Escape do dropdown, medidas do spec F0 (40px itens, raio 12, etc.).
- **Novo**: `SearchBar` como entidade GPUI com geração no debounce (o TidalFast faz o mesmo no estado egui, aqui a geração protege contra resposta atrasada); cache-first da library via `AccountCache` (T8) em vez de estado em memória; ações Back/Forward despachadas pela janela (T7) em vez de chamar o handler direto; `Loadable` reusado do `Pages` (T8) para o estado das playlists.

## Self-review / concerns

- O dropdown fecha em erro de `suggest` (sugestões somem, consulta fica) — alternativa seria manter aberto; simples de mudar.
- Clique numa sugestão de **faixa/vídeo** cai na rota de busca (sem tela própria nesta fase) — documentado no código.
- Playlists paginadas até 500 (teto contra resposta cíclica); sidebar rola a seção.
- O input de busca não limpa após o Enter (o TIDAL mantém a consulta) — intencional.
- `IconName::User` (lucide do kit) para artista nas sugestões — não há `user.svg` nos ícones próprios.
- Sem overlay "tocando" na sidebar (ver "Implementado"); sem i18n (F7); UI em inglês como pedido.
