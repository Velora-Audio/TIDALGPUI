> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 8 — `app`: páginas por id e cache de conta (N4, GLM 5.3)

**Status: CONCLUÍDO.** Commits: `7a3187b feat(app): armazenamento de páginas com geração` + `f5ea535 feat(app): cache de conta por id` (direto na `main`).

## O que foi implementado

### `crates/app/src/pages/store.rs` (commit 1) + integração de conta (commit 2)

- **`Pages`** (entidade GPUI): mapa `Route → Loadable<PageData>` com `Loadable::{Loading, Ready { data, generation }}`. Observa a `Session`: no `SignedIn` entra o cache da conta corrente; fora dele, o cache é purgado e TODAS as páginas caem — dado de uma conta não sobra para a outra.
- **`ensure_loaded(&route, cx)`**: só dispara requisição quando a rota está `Loading` ou ausente — página `Ready` NUNCA é re-buscada (RF4). Cada emissão abre uma geração nova (`era_of`); `Loading` re-emite (resposta velha descartada pela geração — é também o "tentar de novo" após falha). Documentado: chamar na navegação, não a cada quadro. Sem `SignedIn` não dispara (as telas reagem à troca de sessão).
- **`request_window(&route, offset, limit, cx)`**: alimenta `WindowedList::window_at` e dispara SÓ a janela que falta; um registro próprio de janelas em voo (`windows_in_flight`, com checagem de cobertura por intervalo, espelhando a do `window_at`) garante que o pedido em voo cobre visões repetidas do scroll — inclusive depois de um `absorb` limpar o `pending` do `WindowedList` (o dedup do modelo sozinho não sobrevive a isso). A resposta só entra se a página ainda for a geração que a pediu: página renovada substitui a lista inteira, janela velha nunca é reabsorvida (carry-forward da revisão da T1).
- **Dispatch por rota** (só o que existe na `main`): `Album` (álbum + `album_tracks` com `tokio::join!`), `Playlist` (playlist + `playlist_items`), `Artist` (artista + `artist_top_tracks`), `ArtistTopTracks`, `Mix` (cabeçalho `pages/mix` + `mix_items` — o endpoint `mix()` da T4 caiu na `main` entre os meus commits e foi ligado; se só o herói falha, as faixas seguem), `Home` (`home()` da T2, offline-first abaixo), `Shelf` (`page_shelves`). Busca/Coleção/Curtidas ficam sem despacho (endpoints são T5/T6; a tela fica com estado vazio) — `has_page` é o gate.
- **Despejo LRU nas capas do TidalFast** — 12 playlists, 16 álbuns, 10 artistas (`Artist` + `ArtistTopTracks` no mesmo balde), 8 mixes, 8 shelves — em TODA inserção (`apply_page`), pelas menos usadas primeiro (relógio `touch` em toda visita; a página recém-aberta é sempre a mais usada, então voltar para ela nunca a deixa cair). Balde próprio (`Bucket`) para mixes×shelves não colidirem nas capas iguais (8/8). Rotas despejadas têm a geração morta (`era_of` removido) — resposta em voo não ressuscita página.
- **Home offline-first** (commit 2): `ensure_loaded(Home)` ausente lê o snapshot da conta (`AccountCache::load_home`, leitura síncrona pequena como `Settings::load`) e pinta `Ready` com a MESMA geração do pedido vivo; a resposta viva chega por cima (mesma era) e vira o novo snapshot (`save_home`). Resposta viva que falha (offline) deixa o cache na tela; sem cache fica `Loading` e a re-navegação tenta de novo. "Resposta viva vence" é por construção: cache e vivo compartilham era; atrasados de eras antigas são descartados pelo guarda.

### `crates/app/src/account_cache.rs` (commit 2)

- `pub struct AccountCache { root: PathBuf, account_id: String }`; `AccountCache::home_dir(dirs, account_id)` / `library_dir(dirs, account_id)` → `cache/home|library/<hex(id da conta)>.json` (hex numérico via `format!("{:x}")`, sem dependência nova; id fora do padrão cai no hex de bytes, seguro para FS).
- Envelope `Cache<T> { version: 1, account_id, data }` (serde, `Cache::new`); `load_home/save_home` e `load_library/save_library` (`Vec<model::Playlist>` — a chamada da coleção vem com a T6). Leitura confere envelope: versão diversa, ilegível ou conta divergente → `None` (RF3, dupla defesa: nome por conta + envelope). Gravação atômica (`desktop_platform::fs::write_atomic`) no runtime tokio (`spawn` + `spawn_blocking`), serialização fora da thread da UI, fire-and-forget (cache é esforço melhor).
- `purge()`: apaga os arquivos desta conta (chamado pelo `Pages` no logout da sessão observada); o que é de outra conta fica no lugar.

`main.rs` ganhou `mod pages;` (commit 1) e `mod account_cache;` (commit 2); `pages.rs` declara `pub mod store;`. Nenhum chamador ainda (telas T9–T12) — `#![allow(dead_code)]` nos dois módulos, como no roteador.

## TDD (evidência)

Ciclo vermelho→verde em cada fase (esqueleto `todo!()` + testes primeiro):

- **Fase A (commit 1)**: RED — os 5 testes novos falharam com pânico de `todo!()` (`eviction_caps_hold`, `back_forward_reuses_page_without_refetch`, `window_request_deduplicated`, `stale_generation_discarded`, `each_route_kind_loads_its_page`); resto da suíte (48) verde. Implementação → GREEN 53/53. Um ajuste de teste no caminho: a assert de dedup corria antes do pedido assíncrono chegar ao servidor — movida para depois da absorção (duplicado teria sido registrado antes da resposta).
- **Fase B (commit 2)**: RED — `cache_is_scoped_to_account`, `foreign_or_broken_snapshots_are_ignored`, `hex_file_names_per_account` e `home_cache_renders_offline` falharam nos `todo!()` do `account_cache`. Implementação → GREEN 57/57 (9 testes novos).

### Como cada teste do Review Focus está coberto

| Teste (nome do plano) | O que prova |
|---|---|
| `back_forward_reuses_page_without_refetch` (RF4) | Abre A (espera Ready), abre B, voltar → A volta `Ready` **na hora** e o contador de GETs de A não muda; avançar → B idem. Uso do `Router` real como as telas farão. |
| `window_request_deduplicated` (RF2) | Mesma visão pedida 2× + visão menor DENTRO da janela em voo → exatamente 1 GET `offset=100`; após absorver, re-pedir não gera novo GET. |
| `stale_generation_discarded` (geração por fluxo) | 1ª carga lenta (400 ms) + re-emissão → resposta viva vence; a resposta atrasada da geração 1 chega depois e é descartada (título segue "Resposta Viva"); sem cascata (2 cargas, não 3). |
| `eviction_caps_hold` (despejo) | 13 playlists → 12 (a menos usada cai); 17 álbuns → 16; `Artist`+`ArtistTopTracks` no mesmo balde 11 → 10; 9 mixes → 8; 9 shelves → 8; Home sem capa nunca cai; e LRU-não-FIFO: retocar a mais antiga muda quem cai. |
| `cache_is_scoped_to_account` (RF3) | Conta A grava Home+coleção; B lê `None` (envelope); A lê o seu; B grava sem tocar no arquivo de A; purge de A apaga só o de A (o de B sobrevive). |
| `home_cache_renders_offline` (RF5) | Snapshot semeado da conta 12345678 + sessão `SignedIn` num servidor SEM endpoints de Home: o cache pinta `Ready` **imediatamente** (sem rede/espera); a resposta viva falha (404 no feed v2 e na página v1) e o cache fica na tela; 1 tentativa só, sem cascata. |
| `foreign_or_broken_snapshots_are_ignored` | Ausente → `None`; corrompido → `None`; versão 99 → `None`. |
| `hex_file_names_per_account` | `12345678 → cache/home/bc614e.json`, `42 → cache/library/2a.json`. |
| `each_route_kind_loads_its_page` (extra) | O dispatch de cada tipo: artista (herói + 1ª janela), top tracks, mix (cabeçalho `pages/mix` + faixas), shelf (página de dados → 1 shelf, 2 cards). |

## Verificação

- `nix develop -c cargo test -p tidalgpui` → **57/57 ok** (48 anteriores + 9 novos).
- `nix develop -c scripts/check.sh` → **exit 0** (fmt + clippy `-D warnings` workspace + testes workspace; 277 testes no workspace: 11+8+57+41+4+14+142).
- Smoke: `nix develop -c timeout 8 cargo run -p tidalgpui` → **exit 124**, log com `Running target/debug/tidalgpui`, **0 panics**.
- Concorrência: o agente paralelo (model/tidal) commitou `c178c1e` (cartões de shelf com marcas — `Shelf.items: Vec<ShelfCard>`, absorvido nos meus testes), `1da5d8f` (cabeçalho de mix — ligado ao store) e tinha trabalho não commitado de busca v2 durante a fase B; um run no meio falhou a compilar `tidal` (`cannot find search in dto`), esperei ~60 s e re-corri limpo — regra do briefing aplicada. `cargo fmt` foi aplicado só nos meus arquivos (rustfmt direto) para não tocar o trabalho em voo do outro agente.

## Arquivos

- `crates/app/src/pages.rs` (novo) — módulo.
- `crates/app/src/pages/store.rs` (novo) — o armazenamento.
- `crates/app/src/pages/store/tests.rs` (novo) — 6 testes.
- `crates/app/src/account_cache.rs` (novo) — cache por conta + 3 testes.
- `crates/app/src/main.rs` — `mod pages;` + `mod account_cache;`.

Fora de `crates/app`: nada (respeitada a restrição de concorrência); `Cargo.toml` raiz intocado (hex sem dependência nova).

## Auto-revisão e preocupações

- **`ensure_loaded` re-emite em `Loading`**: é a letra do plano ("Loading ou ausente") e o caminho do tentar-de-novos; quem chama por quadro dispararia em cascata — por isso o contrato documentado é "na navegação". Se T10 quiser chamar por render, o gate é barato de apertar (flag de falha), mas hoje ninguém chama assim.
- **Falha de página não tem estado de erro** (`Loadable` é só `Loading|Ready`, a lei do plano): fica `Loading` (esqueleto) + `log::warn` sem segredo (o `tidal` garante `Display` sem URLs de stream). O aviso na tela fica para a tela decidir.
- **Purge é por arquivo da conta**, não o diretório inteiro (diferente do TidalFast, que remove os dirs): preserva o cache de outra conta no mesmo disco; RF3 coberto pelo teste. Se a fase quiser o comportamento TidalFast (remover os dirs), é uma troca local em `purge`.
- **Leitura do cache na thread da UI**: arquivo pequeno, o mesmo padrão de `Settings::load` na largada; gravação/purge é que são no runtime.
- **Janela que falha** deixa `pending` no `WindowedList`, mas o registro em voo do store é liberado — o próximo scroll re-pede e o `absorb` limpa o `pending` (retry funciona, sem duplicar em voo).
- **Shelf com títulos diferentes e mesmo path** são chaves distintas no mapa (o `encode` ignora o título) — duplicação possível e aceitável; se incomodar, T10 normaliza por `encode`.
- `mix: Option<model::Mix>` tolera herói ausente (o `pages/mix` às vezes omite) — a tela mostra a lista de qualquer jeito.

## Correção da revisão — `Failed` com aviso e tentativa de novo

**Commit:** `d9ea396 fix(app): página que falha tem aviso e tentativa de novo` (uma correção atômica sobre `f5ea535`, direto na `main`).

**Achado do revisor:** página que falhava ficava `Loading` para sempre (esqueleto sem retorno, sem tentar de novo) — as telas (T10–T12) precisam de estado de erro para construir sobre `Loadable`.

### O que mudou (`crates/app/src/pages/store.rs`)

1. **Forma escolhida:** `Loadable<T>` ganhou `Failed { notice: String, generation: u64 }` — a geração acompanha a falha pelo mesmo disciplina dos dados: o guarda em `apply_page` (que já descartava resposta de geração velha) vale para o AVISO também — uma falha atrasada de geração velha nunca sobrescreve um estado mais novo (nem `Ready` nem `Failed` de emissão mais recente).
2. **Transição:** falha de página em `Loading` → `Failed { notice: error.to_string(), generation: era }` (legível, sem segredos nem URLs — o `Display` do crate `tidal` garante; testado). Caso especial preservado: se o CACHE da Home está pintado na tela (mesma geração), a falha da resposta viva NÃO o derruba — offline segue mostrando o que a conta viu por último (o teste `home_cache_renders_offline` continua verde e cobre isso).
3. **`ensure_loaded`** numa rota `Failed` RE-EMITE (tentar de novo ao voltar/revistar, como o "Back/Forward re-`ensure_loaded`" da referência): cai no mesmo caminho de `Loading`/ausente, com geração nova — a falha velha não pode sobrescrever o novo resultado. Página `Ready` continua NUNCA re-buscada (RF4 intacto — `back_forward_reuses_page_without_refetch` verde). `request_window` só serve página `Ready` (o `else` retorna). O contrato chamada-na-navegação e o re-emit de `Loading` ficam como estavam (item 3 do achado); purge/arquivos intactos (aceitos).
4. **Janelas:** falha de JANELA não marca a página `Failed` (a página está pronta, o buraco é local: o registro em voo é liberado e o próximo scroll re-pede) — só a carga da página inteira vira aviso.

### TDD

- **RED:** `failed_page_shows_notice_and_refetches` falhou (a página nunca chegava a `Failed` — a condição do `until` esgotava o tempo); `stale_failure_does_not_overwrite_ready` nasceu VERDE — é o PINO do invariante que o guarda de geração já garantia para respostas, agora estendido ao aviso: protege o caminho novo de inserção de regressão. Primeira versão do teste usava HTTP 500, que a API do `tidal` retrata automaticamente (5xx/429 têm tentativa com backoff) e consumia a resposta seguinte do script — trocado para 404 (falha imediata, sem retentativa), documentado no teste.
- **GREEN:** 59/59 no crate (57 + 2 novos); `scripts/check.sh` exit 0 (fmt + clippy `-D warnings` + workspace; 291 testes: 11+8+59+41+4+14+154); smoke `timeout 8 cargo run` → exit 124, 0 panics.

### Nota de concorrência (regra aplicada)

O `check.sh` da correção bateu três vezes no trabalho em voo do agente paralelo (model/tidal — T6): (1) `transient_failure_holds_and_retries` do `engine` falhou sob a carga dos builds paralelos dele (flake: 5 s vs 0,2 s de rotina; re-verde sozinho depois), (2) `PlaylistFolder`/`RecentItem` sem uso no `model` a meio commit, (3) `fmt --check` no `collection.rs` não commitado dele. Esperei a T6 assentar (commits `ff97963`/`6cd98ad`) e o `check.sh` final passou limpo — nenhum arquivo fora de `crates/app` tocado.

---

## Correção da revisão final do épico F3 (2 IMPORTANT + MINORs 3–9)

Revisão: `/tmp/opencode/f3-final-review.md`. Quatro commits atômicos sobre `da5fa2c`, tudo em `crates/app`:

1. `7401813 fix(app): estado por conta nas telas` — **IMPORTANT 1 + MINOR 7**
2. `8328ed1 fix(app): rolagem restaurada no voltar` — **IMPORTANT 2**
3. `9dde5ab fix(app): imagens válidas, log sem query e duplicatas` — **MINOR 3, 4, 5, 6**
4. `1938435 fix(app): leituras fora da UI e limpeza` — **MINOR 8, 9**

### IMPORTANT 1 + 7 — estado por conta (vazamento em memória)

`HomeView` e `CollectionView` agora observam a sessão com o carimbo da **conta** (`account_id`): trocou de conta (entrou outra, ou saiu) → bump na geração (mata em voo), dados limpos (tabelas/contagens/artistas/grids zerados) e a conta nova re-pede; a MESMA conta seguida não re-pede. `CollectionView` ganhou o observador da sessão que faltava (7a: login B com a Coleção aberta carrega os grids) e `start_grids` só marca `started` DEPOIS de ter API. O mesmo rearranjo de `album.rs`/`playlist.rs` (7b): `extras_for`/`recs_for` marcados só depois do `api()` — a página aberta sem sessão não trava mais os extras/recomendações (o login que chega busca; ambos os arquivos tinham o mesmo bug, o teste nomeado cobre o álbum).

- `home_sections_reset_between_accounts`: A carrega (recents 31/top 32/artist 11) → sign-out → sign-in B (87654321, fixtures próprias) → seções RE-PEDIDAS (2× `me/player/recently-played`) e mostram **só** o dado de B (41/42/22). RED→GREEN (antes: `sections_started` nunca resetava → B herdava A → timeout).
- `collection_resets_between_accounts`: grids de A (album 501) na Coleção aberta → sign-out → sign-in B **sem sair da Coleção** → grids de B (601), nenhum de A, re-pedido único. RED→GREEN.
- `extras_fetch_after_sign_in`: página do álbum aberta signed-out → login → review (404→`None`) + créditos (1) buscados e aplicados. RED→GREEN (antes: flag marcada sem API → `until` esgotava).

### IMPORTANT 2 — rolagem restaurada no voltar/avançar

O `overflow_y_scrollbar` do kit guarda o offset no estado da janela **por id do elemento** — que morre quando a rota troca (e era UM id compartilhado por todas as rotas). Seam escolhido (documentado no código): a **shell é dona do `ScrollHandle` por rota** (`Route::encode()` como chave, teto de 60 com LRU pelo uso, como o histórico) e a área de conteúdo foi reescrita espelhando o componente do kit (wrapper `flex_1 min_h_0 relative overflow_hidden` → `ScrollBounce` → área `size_full overflow_y_scroll track_scroll(&handle) lock_scroll_axis` → coluna `flex_none h_auto min_h_full` com os paddings; scrollbar sobreposto pelo mesmo trait) — o handle sobrevive na shell e voltar para a rota reatacha o offset DELA. `back_forward_restores_scroll`: Home alta (20 recents) rolada 400px pelo seam → abre álbum (rolagem própria, nasce no topo) → volta → `home-feed` na MESMA posição e offset `-400` no handle. Ajustes de fidelidade ao kit descobertos no caminho: `overflow_hidden` no wrapper (item flex abrir mão do mínimo) e `flex_none` no conteúdo (sem isso o item flex encolhe de volta e nada transborda) — sem eles o offset era achatado a 0.

### MINOR 3/4/5/6

- Avatar `url(100,100)` → `url(80,80)` (fotos de usuário: só 80/160/320/750/1080; 403 com 100) — `top_bar.rs` + docs.
- Capa de playlist da sidebar `url(80,80)` → `url(160,160)` (quadradas de playlist: 160 é o menor válido) — doc da linha explica.
- Log do store: `log_key(&route)` — busca loga `search:*`, nunca a consulta do usuário (ambos os sítios: falha de página e falha de janela).
- `Router::open` não empurra a rota CORRENTE (sem duplicatas no cap 60); comentário reescrito para o comportamento real (reabrir fica — `Ready` nunca re-busca e a rolagem é por rota). Teste `reopening_current_route_pushes` substituído por `reopen_current_does_not_push` (voltar cai DIRETO na Home, sem degrau repetido).

### MINOR 8/9 — leituras fora da UI e limpeza

- `Pages`: o snapshot da Home lê no **runtime** (`spawn` + `spawn_blocking`) quando a conta entra, atrás de geração (`snapshot_era`), e fica **na memória** — `ensure_loaded(Home)` pinta dele (zero disco na thread da UI); a leitura de fundo também pinta Home em `Loading` com a era do pedido vivo em voo (a resposta viva vem por cima; offline, o cache fica). Sign-out zera o snapshot com as páginas.
- `Sidebar::load_cache`: o snapshot da biblioteca lê no runtime, atrás da geração — pinta só se a lista ainda está `Loading`; a viva vence por cima.
- `HomeView::library_tiles`: o snapshot da biblioteca fica em memória — lido UMA vez por conta (carimbo `library_for`), renovado quando a resposta viva da Home chega (geração da página muda) — nunca a cada render.
- `#![allow(dead_code)]` de módulo removido dos três arquivos; só sobrou o aviso de `home_dir`/`library_dir` (usados pelos testes como o desenho do layout em disco) — allow pontual e documentado por item, não por módulo. Docs de "ainda sem chamadores" atualizadas (eram mentira pós-T12).

### Verificação

- TDD onde testável: os 5 testes nomeados (`home_sections_reset_between_accounts`, `collection_resets_between_accounts`, `back_forward_restores_scroll`, `extras_fetch_after_sign_in`, `reopen_current_does_not_push`) nasceram RED pelos motivos certes (timeout/estado herdado/flag travada) e ficaram GREEN com a correção; `sidebar_playlists_cache_first` e `home_cache_renders_offline` adaptados à leitura de fundo (espera real pela pintura do cache — ms, bem antes do atraso da resposta viva).
- `nix develop -c scripts/check.sh` → **exit 0** (fmt + clippy `-D warnings` workspace + 316 testes: 11+8+82+41+4+16+154).
- `nix build .#default -L` → **exit 0**.
- Smoke `nix develop -c timeout 8 cargo run -p tidalgpui` → **exit 124, 0 panics**.
- Fora de escopo: MINOR 10 (strings de erro em PT na UI EN) — adiado ao i18n da F7, nenhum `Display` tocado.
