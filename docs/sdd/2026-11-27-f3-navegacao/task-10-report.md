> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 10 (F3 Navegação) — Relatório

**Commit:** `ebf42d8` em `main` — `feat(app): home com shelves e offline` (5 arquivos, +1294/−17, atômico, compila sozinho).

## Implementado

- **`crates/app/src/shell/pages/home.rs` (novo)** — `HomeView`, entidade GPUI que observa `Pages`/`Router` e renderiza a rota `Route::Home`:
  - **Cache-first (T8):** lê `Pages::page(&Route::Home)`; o snapshot da conta (`AccountCache::load_home`, já religado no store em T8) pinta na hora e a resposta viva entra por cima na mesma geração; `Loading` → 3 fileiras esqueleto (`home-skeleton-0..2`); `Failed` → aviso legível + botão "Try again" (re-emissão via `ensure_loaded`); falha de **rede** (`ApiError::Network` → novo flag `offline` em `Loadable::Failed`) sem cache → **offline blank** (`home-offline`: ícone wifi-off + texto curto, sem spinner).
  - **Coluna do feed cap 1500px centrada** (`max_w(1500).mx_auto()`), F0 tokens para cores/espaços/tipografia.
  - **Abas For you / Staff Picks** — a barra só existe quando as shelves carregadas carregam **sinal editorial** (card `ShelfItem::Promo`, MAGAZINE/FEATURED_PROMOTIONS); sem sinal, feed único sem tab bar. Staff Picks filtra as shelves editoriais. Uploads não renderizado (F8).
  - **Atalhos:** shelf `SHORTCUT_LIST` (grade 3 colunas, tile 60px, capa 44, round para artista, clique → `parse_tidal_uri` → `Router::open`); **fallback** = 6 primeiras playlists do snapshot da biblioteca (`AccountCache::load_library`, lido do cache em disco — o mesmo que a sidebar guarda; sem rede extra).
  - **Shelves como fileiras de cards:** cabeçalho com título + **View all** → `Route::Shelf { title, path: more }` quando `more.is_some()`; linha rolável horizontal; card = capa (`img()` só nos tamanhos válidos: álbum/faixa/vídeo/artista/playlist 320, promo 550x400, mix URL pronta), título, subtítulo, menu `…` (Popover) com **Play** (só faixa → `Player::play_ids([id])`, sem fila/track row) e **Go to** (álbum/artista/playlist/mix via `Router`; track → álbum; vídeo sem rota — F8; promo → uri do app ou `Route::Shelf`); clique no card abre a rota. Shelf vazia com `more` (preguiçosa) vira esqueleto; vazia sem `more` some.
- **`crates/app/src/shell/pages/mod.rs` (novo)** — módulo `pages` sob `shell`.
- **`crates/app/src/shell/mod.rs`** — a shell agora é dona da entidade `Pages` (T8) e da `HomeView`; `route_changed` (observador do roteador + da sessão + chamada inicial) chama `pages.ensure_loaded(current)` — **o seam de dispatch**: `content_area` despacha `Route::Home → HomeView`, demais rotas → placeholder vazio (T12). Sem `AppDirs`, o cache de conta cai num temporário com warning.
- **`crates/app/src/pages/store.rs`** — `Loadable::Failed` ganhou `offline: bool` (derivado de `ApiError::Network` em `fetch_page`); sem isso a tela não distinguiria offline de falha genérica. Store já estava religado para Home (cache pinta + viva substitui + falha mantém cache) — nenhuma mudança de fluxo, só o flag.
- **`crates/app/src/shell/sidebar.rs`** — ajuste de construção do `Failed` (propaga o flag `offline` também para as playlists).

## TDD (evidência)

- Step 1/2: testes escritos primeiro com a view stub — `home_cache_then_live_wins` e `home_offline_blank_without_cache` **FALHARAM** (elementos não encontrados; 62 outros testes ok).
- Step 3/4: implementação → **PASS**.
- `home_cache_then_live_wins` (janela real via `open_window` + `Shell`, rede só no `TestServer` local): (1) snapshot em disco pinta `home-shelf-0-cache-shelf` na hora com a resposta viva atrasada 1200 ms; (2) a resposta viva com outra shelf entra por cima (`home-shelf-0-live-shelf`, cache some da tela), 1 requisição só ao feed; (3) **Review Focus 5 pin**: sem cache, dois pedidos (carga + re-emissão enquanto carregava), a resposta lenta da geração 1 chega depois e é **descartada** (`home-shelf-0-fresh-shelf` segue, `stale` nunca aparece; 2 requisições no total).
- `home_offline_blank_without_cache`: servidor dropado (porta fecha → `ApiError::Network`) sem cache → `home-offline` aparece, sem `home-failed` e sem esqueleto rodando.
- `nix develop -c cargo test -p tidalgpui` → **65 passed, 0 failed**.

## Verificação

- `nix develop -c bash scripts/check.sh` → **exit 0** (fmt --check + clippy workspace `-D warnings` + test workspace; 14 suíntes "test result: ok").
- `nix develop -c cargo clippy -p tidalgpui --all-targets -- -D warnings` → 0 warnings.
- `nix build .#default -L` → **0** (após `git add` dos arquivos novos — a árvore nix só vê arquivos rastreados).
- Fumaça: `timeout 8 nix develop -c ./result/bin/tidalgpui` → **124** (app no ar até o timeout).

## Arquivos

- `crates/app/src/shell/pages/home.rs` (novo, view + testes), `crates/app/src/shell/pages/mod.rs` (novo)
- `crates/app/src/shell/mod.rs` (Pages + HomeView + dispatch + seam de navegação)
- `crates/app/src/pages/store.rs` (flag `offline` no `Loadable::Failed`)
- `crates/app/src/shell/sidebar.rs` (construção do `Failed` atualizada)

## Self-review

- Geração por página respeitada: nada na view dispara fetch; só o `ensure_loaded` da shell (1 chamada por navegação) — o teste confirma 1 requisição viva e 2 no cenário de re-emissão.
- Capas só nos tamanhos válidos (320 quadrado; promo 550x400; mix URL pronta) — conferido contra `convert.rs` do TidalFast (vídeo também aceita 320).
- Sem URL de stream em log/Debug (nada de novo loga; `Player::play_ids` é o caminho de F2).
- Strings de UI em inglês; ids com `test_support()` só nos elementos de teste.
- `Loadable::Failed` com `..` nos matches existentes — T8/T9 não quebraram (65 testes ok, incluindo `home_cache_renders_offline` e os da sidebar).

## Portado vs novo

- **Portado (decisão/estrutura do TidalFast, reescrito em GPUI-KIT):** cap 1500px da coluna, 3 skeletons no loading, tiles do SHORTCUT_LIST com fallback para 6 playlists da biblioteca (e vazio enquanto carrega — aqui automático, pois no Loading não há feed), card row com View all, `…` com Play/Go to, offline blank com texto curto, promo 550x400. **Não portado:** Luna/plugin DOM, temas "cotton candy", arrows de paging do Featured, grid compacto de songs (COMPACT_GRID_CARD → cai como fileira de cards), track rows.
- **Novo (nosso):** o sinal editorial derivado das próprias shelves (card Promo) — o TidalFast lia `header.vibes` do feed, que o `TidalApi::home()` (T2) não expõe; `offline` flag no `Loadable::Failed`; o seam `route_changed → ensure_loaded` na shell.

## Concerns / desvios

- **Seções finais (Recently played / Top tracks / Top artists) do brief linha 7 NÃO entraram:** a lei operante desta tarefa proíbe track row/queue UI ("Play on a track card calls `Player::play_ids([id])`") e a lista "Produces" não as inclui; os endpoints T6 (`recently_played`, `user_top_tracks`) não estão religados ao `HomeData`/`HomeSnapshot` — religá-los é trabalho do store + cache (mudaria o envelope do snapshot). A shelf "Recently played" que o próprio feed traz já renderiza como cards.
- **Sinal editorial = card `Promo` nas shelves.** Se o feed v2 real trouxer `header.vibes` com tabs e quisermos a aba Staff Picks alimentada por `v2/home/feed/editorial` (via `page_shelves("v2/home/feed/editorial")`), é extensão futura no crate `tidal`; hoje Staff Picks mostra o subconjunto editorial do feed carregado.
- Fallback de atalhos lê só o **snapshot em disco** da biblioteca (como manda o brief: "the sidebar's cache holds it"); se o cache de biblioteca não existir, não há tiles de fallback (sem fetch extra nesta tarefa).
- `Staff Picks` sem sinal editorial → sem tab bar, como exigido; uploads nunca renderizado.
