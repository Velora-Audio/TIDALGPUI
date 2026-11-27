> Origem: `/tmp/opencode/f3-final-review.md` — sessão `ses_de6e9a132ffeXOkoje0yXYPY8P` "Recriar TidalFast em GPUI-KIT com Rust" (orquestrador), escrito em 2026-11-27. Cópia integral; o original permanece em /tmp (volátil).
> Revisão final (épico) do fechamento da fase F3 (navegação), contra o plano `../superpowers/plans/2026-11-27-f3-navegacao.md` e o ledger.

# F3 "Navegação" — revisão final cruzada (revisor fresco, read-only)

Escopo: `git diff e5b912a..HEAD`. Veredito por área abaixo; achados numerados com severidade.

## Veredito por área

- **Geração/optimistic UI (store, sidebar, busca, janelas)**: OK. `Pages` guarda por rota (`era_of`), Home cache-first com a mesma geração e resposta viva por cima, sidebar cache-first com era, SearchBar debounce com era (timer morre se a janela fechar — `update` falha → `unwrap_or(false)`), janelas com `windows_in_flight` + era da página; sign-out durante save in flight é descartado nos dois lados (`era_of.clear()` no store antes de qualquer `save_home`; era bump na sidebar antes de `save_library`). `WindowedList` (incl. o fix do `merge_into`) está correto nos edge cases cobertos por teste.
- **Cenários do Review Focus**: 1 (faixa morta) OK — a página só chama `play_ids`, o motor pula com aviso (F2). 2 (scroll fundo) OK — T1+T8+track_table firmes, sem duplicar/pular. 3 (cache por conta) OK em disco (envelope + hex + purge), **mas vaza em memória** (achado 1). 4 (voltar/avançar sem refetch) OK para os dados (`Ready` nunca re-busca; janelas re-pedidas só se faltarem), **mas a rolagem NÃO volta** (achado 2). 5 (Home offline cache→live) OK, testado de ponta a ponta.
- **Segredos/URLs**: OK. `api.rs` loga só caminho sem query; `get_bytes` nunca loga URL; `ManifestSource` tem Debug redigido; DTOs não carregam stream. **Exceção**: a consulta de busca crua vai para o log via `Route::encode()` (achado 5).
- **State-machine leaks**: subscriptions todas em entidades da Shell (vida = app) — OK; eviction mata `era_of`/`windows_in_flight` — OK; debounce OK; duplicatas no histórico cap 60 (achado 6).
- **Consistência**: `Loadable` uniforme (Loading/Ready/Failed+offline) em todas as telas; strings novas em inglês; capas quase todas em tamanho válido — **duas exceções 403** (achados 3 e 4).
- **Leftovers**: `allow(dead_code)` de módulo ainda presente onde já há chamadores (achado 9);leituras de disco síncronas na thread de UI (achado 8).
- **Docs vs código**: router diz que reabrir a rota recarrega, mas o store não re-busca `Ready` (achado 6); o plano/smoke promete "rolagem restaurada" e não existe restauração de rolagem (achado 2).

## Achados

### IMPORTANT (corrigir antes de fechar o épico)

1. **Dados de conta vazam em memória entre contas (logout → login B no mesmo app)** — `HomeView` busca as seções finais uma vez por *app* (`sections_started` nunca é resetado no sign-out; `session_changed` retorna cedo, `crates/app/src/shell/pages/home.rs:204-213`), então Recently played / Top tracks / Top artists da conta A siguen na Home da conta B. `CollectionView` tem o mesmo padrão (`started`, e nem observa a sessão — `crates/app/src/shell/pages/collection.rs:169-172` e `178-213`): os grids de favoritos da conta A aparecem na Coleção da conta B. O cache em disco está correto (envelope+purge), mas a invariante "uma conta não vê dado da outra" quebra na memória. Correção: resetar `sections_started`/`started` (e dar bump na era, limpando os dados) quando o estado sai de `SignedIn` — ou observar a sessão com troca de `account_id` como `Pages`/sidebar fazem.

2. **A rolagem não é restaurada no voltar/avançar** — Review Focus 4 e a fumaça do épico exigem "rolagem volta onde estava". `Route::encode()` (único uso fora de testes: logs) era o "sal da restauração de rolagem", mas não existe nenhuma persistência de posição de scroll em lugar nenhum (`grep` confirma: só `store.rs:480,554` e testes). Ao trocar de rota a árvore de conteúdo é substituída e o estado de scroll do `v_virtual_list` morre. Correção: guardar o offset por `Route::encode()` (map no `Pages` ou na shell) e reaplicá-lo ao montar a tabela virtual; ou o orquestrador desescopa explicitamente a rolagem restaurada do épico.

### MINOR (próxima fase ou logo)

3. **Avatar 403**: `top_bar.rs:494` usa `picture.url(100, 100)`; o TidalFast documenta que fotos de usuário sirven só 80/160/320/750/1080 — **100 é recusado (403)** (`labs/TidalFast/src/api/tidal/mod.rs:333-340`). Trocar para `url(80, 80)` (exibido a 32px).

4. **Capa de playlist na sidebar 403**: `sidebar.rs:671` usa `image.url(80, 80)` sobre `square_image`/`image` de playlist; `PLAYLIST_SQUARE_SIZES = [160,320,480,640,750,1080]` — 80 não está na tabela (`convert.rs:25`). Usar 160. (As capas 80x80 da `track_table.rs:329` são de álbum — válidas.)

5. **Consulta de busca crua no log**: `store.rs:480` e `store.rs:551-556` logam `route.encode()`, que para `Route::Search` inclui a query do usuário (`search:<query>`). Logar só o tipo da rota para busca (ex.: `search:*`).

6. **Reabrir a rota corrente empilha duplicatas no histórico cap 60 e o doc mente**: `Router::open` sempre empurra (`router.rs:96-104`) — 60 cliques no mesmo item enchem a pilha de duplicatas; e o comentário diz que reabrir "recarrega no lugar" via T8, mas `ensure_loaded` nunca re-busca `Ready` (`store.rs:271`). Correção: pular o push quando `current() == route`, ou então reemitir de verdade no re-open.

7. **Estado preso após re-login parado na Coleção / extras nunca buscados se signed out**: (a) `CollectionView` só garante `LikedSongs` no `route_changed` do roteador; após login B estando em `Collection`, a `Shell` chama `ensure_loaded(Collection)` (no-op) e a seção Tracks fica em esqueleto até navegar (`collection.rs:162-174`). (b) `AlbumView::fetch_extras` e `PlaylistView::fetch_recommendations` marcam `extras_for`/`recs_for` **antes** do check de `api()` (`album.rs:139-147`, `playlist.rs:150-160`) — se a rota abre sem sessão, nunca mais busca. Correção: observar a sessão nesses pontos e só marcar "pedido" depois de ter API.

8. **Leitura de disco síncrona na thread de UI**: `Pages::ensure_loaded` chama `AccountCache::load_home` (fs read) na UI (`store.rs:289`); a sidebar chama `load_library` na UI (`sidebar.rs:162-166`); e `HomeView::library_tiles` lê o snapshot da biblioteca **a cada render** da Home (`home.rs:494-523`). Correção: ler no runtime e aplicar por geração (como as outras Leituras), ou cachear em memória na primeira leitura.

9. **`#![allow(dead_code)]` de módulo obsoleto**: `router.rs:1`, `pages/store.rs:1`, `account_cache.rs:1` ainda têm o allow de "interregno", mas os três módulos têm chamadores reais hoje. Remover e deixar o compilador falar (o que sobrar é candidatos a F4+).

10. **Erros exibidos em português no meio da UI em inglês**: os avisos `Failed` mostram o `Display` do `ApiError` (ex.: "erro de rede: …", texto da F1) enquanto toda string nova da F3 é inglês. Aceito na F1, mas é drift de idioma visível;_fila para o catálogo F7_.

### Observações (sem ação)

- `WindowedList::absorb` limpa **todos** os `pending` (`windowed.rs:104`), não só o da janela absorvida — benigno porque o store deduplica por `windows_in_flight`, mas vale um comentário no código.
- `WindowedList`/`Loadable`/eviction caps conferem com o ruling (12/16/10/8/8; busca "uma página só"; 3 chips de discografia com `AppearsOn → COMPILATIONS` documentado).
- `api.rs` loga só caminho sem query; `playback.rs`/`get_bytes` nunca logam URL de stream; DTOs novos não carregam URLs assinadas.

## Veredito final

F3 precisa de correções: 2 IMPORTANT (vazamento em memória entre contas em Home/Coleção; rolagem não restaurada no voltar/avançar) + MINOR 3-9 acima.
