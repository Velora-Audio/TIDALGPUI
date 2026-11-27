> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 12 — `app`: Artista, Mix, Coleção e Busca (N4, GLM 5.3)

**Status: COMPLETE** — commits `446b900` + `b0c8130` direto na `main` (base `2f4a440`).

## O que foi implementado

### Página de artista (`shell/pages/artist.rs`, commit 1)
- **Herói**: foto redonda 320 (tamanho válido, recon §6), nome (`PAGE_TITLE`), contagem de seguidores formatada como o desktop (`1,951,000 followers`).
- **Ações**: um pill `Play` que toca as top tracks carregadas via `Player::play_ids` (pela `TrackTable::play_from`) — "Play top tracks" É este Play (o brief manda os dois serem o mesmo; sem botão duplicado).
- **Bio**: seção "About" com clamp INLINE de caracteres (300 chars + "Read more"/"Show less", `artist-bio-more`). Escolha documentada: inline clamp, não diálogo — mais simples e testável; clamp de LINHA fica para o polish F7.
- **Discografia**: os TRÊS chips do ruling da revisão do T3 — `Albums`, `Singles & EPs`, `Compilations` — trocando o grupo exibido **client-side** (os três grupos vêm prontos na página); grade de cards de álbum (`cards::card_grid`).
- **Top tracks**: as primeiras 10 na tabela compacta (`row_cap`) + "Show all" → `Route::ArtistTopTracks`, que renderiza o herói compacto + a tabela inteira VIRTUALIZADA (scroll fundo → janelas).
- **Similares**: "Fans also like" em fileira de cards redondos; **Vídeos**: fileira de cards SEM rota, SEM menu, SEM play (vídeo é F8).

### Mix (`shell/pages/mix.rs`, commit 2)
Herói do cabeçalho T4 (imagem URL pronta, subtítulo, título, contagem) + pill Play + tabela janelada; cabeçalho ausente degrada para herói genérico (o `Option` do store já trazia).

### Coleção (`shell/pages/collection.rs`, commit 2)
- Trocador de seções (pills Tracks/Albums/Artists/Playlists, `collection-section-*`).
- **Tracks** = a tabela janelada de `favorite_tracks` — a MESMA página `Route::LikedSongs` do store (a view garante `ensure_loaded`), com **coração cheio em cada linha** (estado de render; favoritar/de-favoritar é F6, sem toggle).
- **Albums/Artists/Playlists** = grades de cards (`favorite_albums`/`favorite_artists`/`user_playlists`, uma busca por sessão atrás de geração, como as seções finais da Home).
- **`LikedSongsView`**: a rota `Route::LikedSongs` renderiza a tabela das curtidas com título "Liked Songs" + contagem.

### Busca (`shell/pages/search.rs`, commit 2)
- Roda `search_v2(query, 50)` **pelo store** (`PageData::Search`): `Loading` → esqueleto (pills + 3 fileiras) → resultados.
- **Pills** All/Tracks/Albums/Artists/Playlists/Videos: MOSTRAM/ESCONDEM seções **client-side**, sem re-query (testado: o contador de pedidos não muda).
- **Top hit** hero card (capa, tipo, título, subtítulo; clique → rota — faixa → o álbum dela; vídeo sem rota, F8).
- **"Did you mean"** acima dos resultados: clique abre a rota da consulta corrigida (busca nova = `open` com novo pedido; testado).
- Trocar de consulta é trocar de rota (cada `Route::Search { query }` é página própria); reabrir a MESMA consulta reusa a página viva (voltar/avançar), como nas outras rotas; uma busca pronta despeja as de consultas velhas (ver "Decisões").

### Dispatch da shell (`shell/mod.rs`)
`Shell::content_area` (agora método) resolve TODAS as rotas: Home/Álbum/Playlist (T10/T11), **Artista/TopTracks, Mix, Coleção, Curtidas, Busca e Shelf** (T12) — nenhuma rota deixa a área em branco (o placeholder sumiu; testado).

### Shelf (`shell/pages/shelf.rs`, commit 2)
`Route::Shelf` → título da rota + as shelves de `page_shelves` como fileiras de cards — o MESMO código da Home, extraído para o módulo compartilhado.

### Cards compartilhados (`shell/pages/cards.rs`, commit 1)
`CardView`/`describe`/fileira/grade/esqueleto extraídos da Home (ids preservados — os testes T10 seguem verdes) e reusados por Home, artista, busca, coleção e shelf; grade `flex_wrap` para discografia/coleção/"Top artists"; card de vídeo sem menu.

### Home "Top artists" (carry-forward T10/T11)
Seção final "Top artists" como grade de cards de artista (o mesmo `card_grid` da Coleção). **Decisão documentada**: o v1 NÃO tem endpoint de artistas mais ouvidos — o TidalFast cría o dele vazio ("TIDAL keeps no listening history it shares"); a seção mostra os artistas seguidos (`favorite_artists`, 50), os artistas da conta.

### Deep link da busca (carry-forward T7)
`tidal://search/<q>` e `tidal:search:<q>` → `Route::Search { query }` com a consulta **decodificada de %XX** — `percent_decode` à mão em `router.rs`, a mesma abordagem dos cursores do T3 (sem dependência nova).

## TDD (Step 1 → FAIL → implement → PASS)

| Teste | Onde | Evidência FAIL | PASS |
|---|---|---|---|
| `artist_page_sections_render` | `pages/store/tests.rs` (entidade) | compile error E0609 (`ArtistData` sem `followers`/`discography`/`similar`/`videos`) | ok |
| `deep_link_search_decodes_percent` | `router/tests.rs` | runtime panic (`None != Some(Search)`) | ok |
| `liked_songs_list_loads` | `collection.rs` (janela real) | escrita antes da view existir | ok |
| `search_pills_filter_state` | `search.rs` (janela real) | id `search-section-tracks` ausente (1ª rodada) | ok |
| `every_route_renders_a_view` | `shell/tests.rs` (janela real) | idem | ok |

- `artist_page_sections_render` confere o ruling: os TRÊS filtros reais pedidos UMA vez cada (`filter=ALBUMS`, `EPSANDSINGLES`, `COMPILATIONS`) e NENHUM `APPEARS_ON`; herói (nome, `Some(1_951_000)`, bio com `[wimpLink]` virado texto), os três grupos da discografia, similares e vídeos.
- `liked_songs_list_loads`: navega `Route::LikedSongs`, as linhas `liked-row-0/1` pintam da fixture, a página fica `Ready` no store.
- `search_pills_filter_state`: pills escondem/mostram seções SEM novo pedido (contagem de GETs conferida); "Did you mean" abre `Search{"daft punk"}` e dispara o 2º pedido com a consulta corrigida.
- `every_route_renders_a_view`: as 10 variantes de `Route` abrem e renderizam sem pânico, cada raiz aparece (`home`, `album-page`, `playlist-page`, `artist-page`, `artist-toptracks-page`, `mix-page`, `collection-page`, `liked-songs-page`, `search-page`, `shelf-page`) e o `page-placeholder` não existe mais.

## Verificação

- `nix develop -c cargo test -p tidalgpui` → **78 passed, 0 failed** (70 na base + 8 novos: 4 de commit 1, 4 de commit 2).
- `nix develop -c cargo clippy -p tidalgpui --bins --tests` → 0 warnings.
- `nix develop -c scripts/check.sh` → **0** (fmt + clippy `-D warnings` workspace `--all-targets` + `cargo test --workspace`): **293 testes** (app 78, engine 45, model 16, tidal 154).
- `nix build .#default -L` → **exit 0**.
- Smoke `timeout 8 ./result/bin/tidalgpui` → **exit 124** (rodou os 8 s, sem pânico; sem URL de stream no log).

## Arquivos

**Criados**: `shell/pages/{artist.rs, cards.rs, mix.rs, collection.rs, search.rs, shelf.rs}`.
**Modificados**: `shell/mod.rs` (dispatch por rota + views novas), `shell/pages/{mod.rs, home.rs, track_table.rs, album.rs, playlist.rs}`, `pages/store.rs`, `pages/store/tests.rs`, `router.rs`, `router/tests.rs`, `shell/tests.rs`.

## Portado vs novo (TidalFast → TidalGPUI)

- **Reescrito (não copiado)**: cards/fileiras/grades (egui→GPUI-KIT, tokens F0); pills de seção e filtro (os `data-test` do TidalFast viraram ids `search-pill-*`/`collection-section-*`); discografia por chips (TidalFast tem grupos a mais — Live Albums etc. — o ruling da revisão do T3 manda TRÊS, os que o v1 serve); top hit hero; "Did you mean"; liked songs.
- **Padrões da casa**: geração por página (store), esqueleto/aviso/offline blank por tela, `Player::play_ids` da página, faixa morta pula no player (Review Focus 1 já coberto).
- **Reuso interno**: `TrackTable` (ganhou `TableSource::Route`, `hearts`, `row_cap`), `cards::*` (Home+artista+busca+coleção+shelf), `describe`/`cover_image`.

## Decisões (documentas no código)

1. **Home "Top artists"** usa `favorite_artists` (seguidos) — não existe endpoint de "mais ouvidos" no v1 (o TidalFast cría o vazio). Marcado como CONCERN abaixo.
2. **Busca: uma página só** — ao ficar `Ready`, a página da consulta nova despeja as de consultas velhas no `apply_page` (o balde da Busca não tem capa LRU; sem isso, consultas acumulavam para sempre).
3. **Coleção Tracks** = a página `Route::LikedSongs` do store (`TableSource::Route`), garantida carregada pela view — uma lista só, um scroll fundo só, sem duplicar o dado.
4. **Bio**: clamp de caracteres inline (300) com "Read more" — linha-a-linha é polish F7.
5. **Discografia**: primeira página por filtro (teto 100 do v1, dedupe de uma-versão-por-título já no `tidal`); grades de cards NÃO são janeladas nesta fase.
6. **Play do artista**: um único pill `Play` ("Play top tracks" é o mesmo gesto, sem botão duplicado).

## Concerns

1. **"Top artists" da Home não são "mais ouvidos"**: são os seguidos — é o dado real mais próximo que a API dá; se a revisão preferir, a seção renomeia fácil ("Artists you follow") ou sai.
2. **`TestServer` roteia sem ver a query**: o teste da discografia não pode amarrar resposta↔filtro (3 respostas no mesmo caminho saem em ordem de chegada); ele confere o que dá a garantir — os TRÊS filtros reais pedidos uma vez cada + grupos preenchidos — e o mapeamento filtro→grupo é código direto no `load_page` (revisável).
3. **Search top-hit de faixa** leva ao álbum dela (não há tela de faixa nesta fase) — igual ao TidalFast, que resolve faixa via álbum.
4. Os grids da Coleção e as seções finais da Home pedem **uma vez por sessão** (padrão das seções da Home): voltar à Coleção não refresca os grids nesta fase.

## Commits

- `446b900` `feat(app): página de artista` — store `ArtistData` estendido (herói completo + seções), `cards.rs` extraído, `TrackTable` com `row_cap`, Home "Top artists", dispatch artista/toptracks.
- `b0c8130` `feat(app): mix, coleção e busca` — mix, coleção (+ curtidas), busca, shelf, dispatch completo, `TableSource::Route`+`hearts`, deep link `tidal://search` com percent-decode.
