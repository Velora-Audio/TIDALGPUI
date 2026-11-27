# F3 Navegação: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Navegar no app como no desktop do TIDAL: histórico voltar/avançar, Home com shelves, Busca (v2 + sugestões), páginas de Álbum, Artista, Playlist, Mix e Coleção — e **tocar a partir de cada página**; cache de conta mostra Home offline.

**Architecture:** `model` ganha `WindowedList` (paginação em janelas p/ listas longas), tipos de shelf/card e `Video`. `tidal` ganha os endpoints que faltam (home v2+v1, artista completo, extras de álbum, busca v2+sugestões, coleção). O `app` ganha o roteador (pilha de histórico cap 60), o armazenamento de páginas por id (com geração e despejo LRU), o cache de conta por `{version, account_id}` (vence offline, resposta viva ganha, purge no logout) e as telas. Referência de estrutura: recon `/tmp/opencode/f3-recon-navigation.md`; comportamento e medidas: `labs/TidalFast` (egui — reescrever, não copiar).

**Tech Stack:** o que já existe (GPUI-KIT 0.11, tokio, reqwest, serde). Nada novo de dependência — conferir no pre-flight.

**Spec:** `docs/superpowers/specs/2026-11-26-tidalgpui-design.md` (roteiro linha F3; levantamento: `/tmp/opencode/f3-recon-navigation.md`)

## Global Constraints

- Raiz: `/home/gusmunix/Developer/TidalGPUI/source`. Tudo via `nix develop -c ...`. Verificação por tarefa: `cargo check/clippy -D warnings/test -p <crate tocado>`; `scripts/check.sh` no último commit da tarefa.
- Commits atômicos em português `tipo(escopo): descrição`, cada um compilando sozinho.
- Direção: `tidal → model`; `app` é o único crate GPUI; `engine`/`audio-out` intocados nesta fase; nada de TIDAL fora de `tidal`.
- Fixtures JSON copiadas de `labs/TidalFast/src/api/tidal/fixtures/` (dados). Testes de rede só contra `test_server`. Strings de UI em inglês (i18n/catálogos é F7 — sem shim agora).
- URLs de stream nunca em log/Debug (padrão F2); imagens: só tamanhos válidos do TIDAL (tabela do recon §6 — tamanho desconhecido dá 403).
- Geração em cada fluxo por página: resposta atrasada não sobrescreve navegação do usuário.
- Antigravity desativado: N3 → `mistral/mistral-large-4`, N4 → `mistral/zai-glm-5-3`.

## Rulings da fase

- **`known_item` NÃO é portado**: nosso `model::Track` já carrega tudo (o do TidalFast completava linhas de listas pobres); nada a completar.
- **Capa custom de playlist (upload) → F4** (anda com edição etag); F3 fica com tamanhos/`pick_image`.
- **Sticky bar compacta**: entra se for barata na tarefa da tela; o resto do polish (tilt, blur de backdrop) fica para F7/F4.
- **Feed (activities/unseen) → F8** (não está na lista F3); `ui/blocked` (artistas bloqueados) → F4 junto da fila (o motor filtra).

## Review Focus

1. **Faixa morta numa página** (404 no `playback_info`, protegida): linha toca nada e **pula com aviso** — a página não trava (coberto na F2; a página só aciona `Player::play_ids`). Teste T11 (`dead_track_in_page_skips_not_freezes`).
2. **Playlist com milhares de faixas**: scroll fundo carrega janelas SEM duplicar nem pular itens; absorção de janelas vizinhas correta. Testes T1 (`window_absorbs_neighbors`, `window_no_overlap_no_gap`) — é o `WindowedList` que garante.
3. **Cache de conta não vaza entre contas**: login A → cache gravado; logout → purge; login B não vê dado de A (`account_id` no envelope confere). Teste T8 (`cache_is_scoped_to_account`).
4. **Voltar/avançar restaura a página viva** sem re-fetch (cache por id com geração) e a rolagem volta onde estava. Teste T8 (`back_forward_reuses_page_without_refetch`).
5. **Home offline mostra o cache** (snapshot por conta) e a resposta viva atrasada não sobrescreve dados na tela. Testes T8 (`home_cache_renders_offline`), T10 (skeleton → dado vivo vence).

---

### Task 1: `model`: janelas de lista e shelves (N1, DeepSeek Flash)

**Files:** Create `crates/model/src/shelf.rs`, `crates/model/src/video.rs`, `crates/model/src/windowed.rs`; Modify `lib.rs`, `catalog.rs`.

**Interfaces:**
- `WindowedList<T>`: prefixo conhecido + `windows: BTreeMap<u32, Vec<T>>` (chave = offset); `fn window_at(&mut self, offset: u32, limit: u32) -> WindowNeed` (`Ready(offset)` ou `Missing(offset, limit)` — sem duplicar pedido); `fn absorb(&mut self, offset: u32, items: Vec<T>, total: u32)` (mescla janelas vizinhas, nunca sobrepõe); `fn item_at(&self, index: usize) -> Option<&T>`; `fn total(&self) -> u32`. Puro, sem I/O.
- `shelf.rs`: `pub struct Shelf { pub title: Option<String>, pub layout: ShelfLayout, pub items: Vec<ShelfItem>, pub more: Option<String> }`; `pub enum ShelfLayout { Cards, Compact, Shortcuts, List }`; `pub enum ShelfItem { Track(Track), Album(Album), Artist(Artist), Playlist(Playlist), Mix(Mix), Video(Video), Promo { title: Option<String>, image: Option<Image>, path: Option<String> }, Shortcut { title: String, image: Option<Image>, path: String }, Unknown }`; `pub enum CardMark { Upload, Spotlighted, PayToStream }` (derives do crate).
- `video.rs`: `pub struct Video { pub id: VideoId, pub title: String, pub artists: Vec<ArtistRef>, pub cover: Option<Image>, pub duration_secs: u32, pub release_date: Option<String> }`.

- [ ] **Step 1: Testes que falham** (nomes do Review Focus + unitários): `window_absorbs_neighbors`, `window_no_overlap_no_gap` (janela 0-99 + 100-199 funde; buraco no meio não funde), `window_at_não_duplica_pedidos`, `window_item_at_prefixo`, `window_total`.
- [ ] **Step 2:** FAIL. **Step 3:** Implementar. **Step 4:** `cargo test -p tidalgpui-model` → PASS.
- [ ] **Step 5: Commit** `feat(model): janelas de lista, shelves e vídeo`.

### Task 2: `tidal`: Home e shelves (N3, Mistral Large 4)

**Files:** Create `crates/tidal/src/pages.rs`, `dto/pages.rs`; fixtures `home_feed_v2.json`, `home_page_v1.json`, `shelf_data.json`, `view_all_v2.json`.

**Interfaces:**
- `impl TidalApi`: `pub async fn home(&self) -> Result<Vec<model::Shelf>, ApiError>` — v2 `home/feed/static?deviceType=BROWSER&platform=WEB&limit=20` seguindo `cursor` (máx. 3 páginas) com **fallback v1 `pages/home`** se o feed falhar/vazio; shelves achatadas (layouts, CardMark, promo 550x400, "Because you liked"); tipos desconhecidos pulados, nunca erro.
- `pub async fn page_shelves(&self, path: &str) -> Result<Vec<model::Shelf>, ApiError>` — serve `pages/data/<uuid>`, `pages/<slug>`, caminhos v2 com prefixo (`v2/artist/<MODULE>/view-all?artistId=&limit≤50&offset=`) e shelves preguiçosas (`dataApiPath`/`showMore.apiPath`), com adivinhação de forma do recon §2.
- DTOs privados; conversão em `dto/pages.rs`; nenhum URL de stream em Debug.
- [ ] **Step 1: Testes:** `home_v2_maps_shelves` (valores concretos), `home_v1_fallback_when_feed_empty`, `page_data_returns_shelves`, `view_all_v2_path`, `unknown_module_types_are_skipped`.
- [ ] **Step 2–4:** FAIL → implementar → PASS (`cargo test -p tidalgpui-tidal`).
- [ ] **Step 5: Commit** `feat(tidal): home e shelves`.

### Task 3: `tidal`: artista completo (N2, GLM Flash)

**Files:** Modify `crates/tidal/src/catalog.rs`, `dto/catalog.rs`; fixtures `artist_albums.json`, `artist_bio.txt|json`, `artist_videos.json`, `similar_artists.json`, `artist_page.json`.

**Interfaces:**
- `pub enum ReleaseFilter { Albums, EpSingles, Compilations, AppearsOn }` com `fn as_query(self) -> &'static str`; `pub async fn artist_albums(&self, id: ArtistId, filter: ReleaseFilter, offset: u32, limit: u32) -> Result<Page<Album>, ApiError>` (`artists/{id}/albums?filter=`) com **dedupe uma-versão-por-título** (a primeira de cada título, como o TidalFast).
- `pub async fn artist_bio(&self, id) -> Result<Option<String>, ApiError>` (`artists/{id}/bio`, 404 → None); `pub async fn artist_videos(&self, id, offset, limit) -> Result<Page<Video>, ApiError>`; `pub async fn similar_artists(&self, id) -> Result<Vec<Artist>, ApiError>` (OpenAPI `artists/{id}/relationships/similarArtists`); `pub async fn artist_page(&self, id) -> Result<Vec<model::Shelf>, ApiError>` (`pages/artist?artistId=`, módulos → shelves; T2 já cobre o `view-all`).
- [ ] **Step 1: Testes:** `artist_albums_filter_and_dedupe`, `bio_404_is_none`, `artist_videos_page`, `similar_artists_map`, `artist_page_modules`.
- [ ] **Step 5: Commit** `feat(tidal): discografia, bio, vídeos e similares`.

### Task 4: `tidal`: extras de álbum, mix e recomendações (N2, GLM Flash)

**Files:** Modify `catalog.rs`, `dto/`; fixtures `album_review.json`, `album_credits.json`, `album_page.json`, `mix_header.json`, `playlist_recommendations.json`.

**Interfaces:**
- `pub async fn album_review(&self, id: AlbumId) -> Result<Option<String>, ApiError>`; `pub async fn album_credits(&self, id) -> Result<Vec<model::Credit>, ApiError>` com `pub struct Credit { pub name: String, pub role: Option<String> }` (model); `pub async fn album_page(&self, id) -> Result<Vec<Shelf>, ApiError>` (footer shelves); `pub async fn mix(&self, id: &MixId) -> Result<Mix, ApiError>` (`pages/mix?mixId=&deviceType=BROWSER` MIX_HEADER); `pub async fn playlist_recommendations(&self, id: &PlaylistId, offset, limit) -> Result<Page<Track>, ApiError>`.
- [ ] **Step 1: Testes:** um por endpoint com valores de fixture. **Step 5: Commits** `feat(tidal): review, créditos e páginas de álbum` + `feat(tidal): cabeçalho de mix e recomendações`.

### Task 5: `tidal`: busca v2 e sugestões (N2, GLM Flash)

**Files:** Modify `search.rs`, `dto/`; fixtures `search_v2.json`, `suggestions.json`.

**Interfaces:**
- `pub async fn search_v2(&self, query: &str, limit: u32) -> Result<model::SearchResultsV2, ApiError>` (`v2/search?query=&types=ARTISTS,ALBUMS,TRACKS,VIDEOS,PLAYLISTS&limit=&includeDidYouMean=true`) com `SearchResultsV2 { top_hits: Option<SearchTopHit>, tracks: Page<Track>, albums, artists, playlists, videos: Page<Video>, did_you_mean: Option<String> }`; `SearchTopHit::{Track, Album, Artist, Playlist, Video}`.
- `pub async fn suggest(&self, query: &str) -> Result<Vec<model::SearchTopHit>, ApiError>` (`v2/suggestions?query=&limit=8`, `directHits`); vazio → sem requisição (como a F1).
- [ ] **Step 1: Testes:** `search_v2_maps_all_kinds_and_top_hit`, `did_you_mean_surface`, `suggest_maps_direct_hits`, `blank_query_no_request`. **Step 5: Commit** `feat(tidal): busca v2 com sugestões`.

### Task 6: `tidal`: coleção e listas do usuário (N3, Mistral Large 4)

**Files:** Create `crates/tidal/src/collection.rs`, `dto/collection.rs`; fixtures `favorites_tracks.json`, `favorites_ids.json`, `user_playlists.json`, `folders.json`, `recently_played.json`, `top_tracks_user.json`.

**Interfaces:**
- `pub async fn favorite_tracks(&self, offset, limit) -> Result<Page<Track>, ApiError>` (`users/{id}/favorites/tracks?order=DATE&orderDirection=DESC`); idem `favorite_albums/artists`; `pub async fn favorite_ids(&self, kind: FavoriteKind) -> Result<Vec<TrackId-or-AlbumId>, ApiError>` (`favorites/ids?limit=9999`); `pub async fn user_playlists(&self, offset, limit) -> Result<Page<Playlist>, ApiError>`; `pub async fn playlist_folders(&self) -> Result<Vec<PlaylistFolder>, ApiError>` (v2 `my-collection/playlists/folders`, `pub struct PlaylistFolder { pub id: String, pub name: String, pub parent: Option<String> }`); `pub async fn recently_played(&self, limit) -> Result<Vec<RecentItem>, ApiError>` (`me/player/recently-played?before=`, itens: faixa/álbum/artista/playlist com played_at); `pub async fn user_top_tracks(&self) -> Result<Vec<Track>, ApiError>` (`me/toptracks?limit=50`).
- [ ] **Step 1: Testes:** um por endpoint. **Step 5: Commit** `feat(tidal): favoritos, playlists do usuário e recentes`.

### Task 7: `app`: roteador e histórico (N2, GLM Flash)

**Files:** Create `crates/app/src/router.rs` (+ `router/tests.rs`).

**Interfaces:**
- `pub enum Route { Home, Search { query: String }, Collection, Album(AlbumId), Artist(ArtistId), ArtistTopTracks(ArtistId), Playlist(PlaylistId), Mix(MixId), Shelf { title: String, path: String }, LikedSongs }` (+`encode()` p/ chave de rolagem); `pub struct Router` (entidade GPUI): `history: Vec<Route>` cap 60 + índice; `open(route, cx)` (truncate+push+notify), `back/forward(cx) -> Option<Route>`, `current()`, `can_back/forward()`; teclas Alt+←/→ ligadas na shell; deep link `parse_tidal_uri("tidal://…", "https://tidal.com/browse/…") -> Option<Route>` (auto, sem rede).
- [ ] **Step 1: Testes:** `open_pushes_and_truncates_forward`, `cap_60_drops_oldest`, `back_forward_restore`, `deep_link_parses_browse_and_scheme`.
- [ ] **Step 5: Commit** `feat(app): roteador com histórico e links`.

### Task 8: `app`: páginas por id e cache de conta (N4, GLM 5.3)

**Files:** Create `crates/app/src/pages/store.rs`, `crates/app/src/account_cache.rs` (+ testes).

**Interfaces:**
- `Pages` (entidade): mapa `Route → Loadable<PageData>` com `Loadable::{Loading, Ready { data, generation }}`; `WindowedList<Track>` para faixas de álbum/playlist; despejo LRU com capas do TidalFast (12 playlists, 16 álbuns, 10 artistas, 8 mixes, 8 shelves); `request_window(route, offset, limit)` produz o pedido SEM duplicar em voo; resposta com geração velha descartada. PageData por rota: `Album { album, tracks: WindowedList<Track> }` etc.
- `account_cache`: `Cache<T> { version: 1, account_id, data }` em `dirs.cache/home|library/<hex(account_id)>.json` via `write_atomic`; `load_home/save_home`, `load_library/save_library`; leitura no arranque (após SignedIn) atrás de geração — resposta viva vence; **purge no logout** (observar `Session`); `account_id` divergente → ignora.
- [ ] **Step 1: Testes (nomes do Review Focus):** `cache_is_scoped_to_account`, `home_cache_renders_offline`, `back_forward_reuses_page_without_refetch`, `window_request_deduplicated`, `eviction_caps_hold`.
- [ ] **Step 5: Commits** `feat(app): armazenamento de páginas com geração` + `feat(app): cache de conta por id`.

### Task 9: `app`: sidebar viva e topbar de busca (N3, Mistral Large 4)

**Files:** Modify `shell/sidebar.rs`, `shell/top_bar.rs`.

**Interfaces:**
- Sidebar: linhas Music/Explore(estático)/Search/Collection + **playlists do usuário** (via T6, cache-first, skeleton); recolher (Ctrl+B, persiste em Settings — acrescentar campo com `#[serde(default)]`); overlay de "tocando" no contexto; clique → `Router::open`.
- Topbar: setas voltar/avançar habilitadas por `can_back/forward`; campo de busca com **dropdown de sugestões** (`suggest` com debounce ~200 ms; setas navegam, Enter abre Search); pill de qualidade e avatar seguem como estão.
- [ ] **Step 1: Testes:** `sidebar_opens_route`, `suggestions_dropdown_debounces_and_navigates` (janela real, teclas). **Step 5: Commits** `feat(app): sidebar com playlists do usuário` + `feat(app): busca no topo com sugestões`.

### Task 10: `app`: Home (N3, Mistral Large 4)

**Files:** Create `shell/pages/home.rs`.

**Interfaces:**
- Consome T2 (`home`, `page_shelves`) + T8 (cache offline-first: cache → tela, resposta viva substitui) + T7 (roteador para "View all" → `Route::Shelf`).
- Coluna central cap 1500px; abas For you / Staff Picks (uploads → F8, ocultar sem feed); atalhos do `SHORTCUT_LIST` senão 6 playlists recentes; shelves como fileiras de cards (capa, título, subtítulo, `…` menu com Play/Go to); skeletons (3 fileiras) durante o carregamento; offline sem cache → estado vazio com texto; Recentemente tocadas / Top faixas / Top artistas como seções finais.
- [ ] **Step 1: Teste:** `home_cache_then_live_wins` (janela real: cache pinta, resposta substitui, geração velha descartada). **Step 5: Commit** `feat(app): home com shelves e offline`.

### Task 11: `app`: páginas de Álbum e Playlist (N3, Mistral Large 4)

**Files:** Create `shell/pages/{album.rs,playlist.rs}` + `shell/pages/track_table.rs` (compartilhada).

**Interfaces:**
- Hero (capa 320, título, artista/criador, contagem/duração) + ações: Play (pill), **tocar da página** via `Player::play_ids` com as faixas carregadas; tabela de faixas virtualizada com `WindowedList` (scroll fundo → `request_window`; faixa morta pula com aviso — Review Focus 1); número/duração/ícone tocando; recomendações ao fim da playlist (T4); menu de contexto `…`: Play, Go to album/artist, Copy link; na página de álbum: seções de **review** (texto) e **créditos** (lista `Credit`) quando houver (dados da T4).
- [ ] **Step 1: Testes:** `dead_track_in_page_skips_not_freezes`, `deep_scroll_loads_windows_without_gaps` (entidade Pages). **Step 5: Commits** `feat(app): página de álbum` + `feat(app): página de playlist`.

### Task 12: `app`: Artista, Mix, Coleção e Busca (N4, GLM 5.3)

**Files:** Create `shell/pages/{artist.rs,mix.rs,collection.rs,search.rs}`; Modify `shell/mod.rs` (dispatch por rota).

**Interfaces:**
- Artista: hero com foto, seguidores, Play/Play top tracks, bio (diálogo), discografia por filtro (chips), top tracks (primeiras 10 + "show all" → `ArtistTopTracks`), similares, vídeos (cards — **tocar vídeo é F8**: sem botão).
- Mix: hero do cabeçalho (T4) + faixas (track_table). Coleção: grids de Álbuns/Artistas/Playlists/Vídeos favoritos + **Liked Songs** (tabela de `favorite_tracks`) + faixas favoritadas com coração (estado local; favoritar/de-favoritar é F6 — sem toggle agora).
- Busca: pills de filtro (All/Tracks/Albums/Artists/Playlists/Videos), resultados por seção com top hit no topo, "did you mean" clicável.
- Dispatch: `Shell::render` escolhe a página por `Router::current()`, todas observando `Router`/`Pages`/`Player`.
- [ ] **Step 1: Testes:** `artist_page_sections_render`, `liked_songs_list_loads`, `search_pills_filter_state`. **Step 5: Commits** `feat(app): página de artista` + `feat(app): mix, coleção e busca`.

## Saída da F3 (verificação do épico)

- `scripts/check.sh` → 0; contagem de testes registrada.
- Fumaça ao vivo (autor): navegar Home → álbum → artista → playlist → coleção; **tocar de cada tipo de página**; voltar/avançar com rolagem restaurada; busca com sugestões e did-you-mean; playlists do usuário na sidebar; **Home offline** (desligar a rede) mostra o cache; logout apaga o cache; faixa morta pula com aviso.
- Revisão final de épico com revisor fresco; veredito no ledger; apagar workspace SDD.
