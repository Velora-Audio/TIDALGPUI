# R2 — Página de álbum: paridade TidalGPUI × TidalFast (itens 2, 3 e 5)

Levantamento somente-leitura. Referência: `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast`
(`src/ui/{collection,album_credits,album_extras,menus,widgets,sticky,mod}.rs`,
`src/api/{models,tidal/{mod,convert,pages}}.rs`). Alvo: `/home/gusmunix/Developer/TidalGPUI/source`
(`crates/app/src/shell/pages/{album,header,track_table}.rs`, `shell/{track_menu,item_menu,playlist_picker,quality_pill}.rs`,
`crates/{model/src/catalog,tidal/src/{dto/catalog,catalog},app/src/{router,pages/store,messages}}.rs`).
Talune: `/home/gusmunix/Developer/Velora Audio/{talune-core,talune-app,talune-protocol,talune-api}`.
Capturas vistas: `tidaloriginalcerto.png` (álbum Desire no TIDAL, header `# TÍTULO ARTISTA DUR.`),
`tidalgpui errado.png` (fundo preto chapado, sem foto do artista, filtro "Filtrar faixas" sobrando),
`Captura_de_tela_20261129_112508.png` (créditos no TidalFast: abas Créditos/Info + cards por faixa).

## 1. Referência TidalFast — página de álbum (`collection.rs`)

- Herói (`collection.rs:68-72,118-350`): capa **240 pt** (`HERO_ART`), 24 pt abaixo do header
  (`HERO_TOP=14` + margens), sombra `0 16 32 black 40%`, raio 2; coluna de dados 32 pt à direita,
  centrada na capa; título `h2` 32 pt que encolhe até 18 (`l.184-197`); byline 20 pt de altura com
  **foto 20×20 redonda (raio 10)** antes do 1º nome (`hero_byline`, `collection.rs:509-521`);
  meta em **caps 10 pt semibold tracking 1.2, branco 80%** (`meta_style`/`caps_galley`, `l.726-768`);
  linhas: `"12 TRACKS (52:22)"` (`tracks_and_time`, `l.4479`) e ano; badge de qualidade fecha a
  última linha, 8 pt depois do texto (`l.303-327`): 22 de altura, raio 8, 8 pt bold caps tracking
  .96, fundo na cor do tier a 10% — **MAX `#ffd432`, HIGH `#33ffee`, LOW cinza `b3`**
  (`quality_badge`, `l.833-872`).
- Fundo de capa (`ui/mod.rs:503-672`): **álbum = capa nítida (grande, 1280 px) sob véu preto 60%**
  (`ALBUM_VEIL=0.6`, `linear-gradient(rgba(0,0,0,.6), #000)`), caixa = top 450 pt da página
  (`COVER_BACKDROP_HEIGHT=450`, `cover_backdrop_rect`), `background-position: 50% center`; playlist/mix
  = a mesma caixa **com `blur(50px)`** sob véu 40% (`COVER_BACKDROP_BLUR=50`, `BLURRED_VEIL=0.4`).
  Pintura em `widgets.rs:143-226` (`paint_cover_wash`, `veil_shade`, `cover_wash_meshes`); blur de GPU
  via paint callback em `ui/backdrop.rs:1-20`; cache de capas desfocadas em `images.rs:889-1010`
  (`SoftenedCovers`, LRU `HELD_COVERS`).
- Capa animada: `HeroImages.video` = `videoCover` (`collection.rs:4150`); pintada sobre a fixa se
  `settings.animated_covers` (`hero_cover`, `l.470-481`; `video_cover.rs:1` — loop silencioso H.264;
  URL em `api/tidal/convert.rs:360`).
- Ações (`actions_row`, `l.894-981`): pills **160×48, gap 16** (Play branca, Shuffle cinza) à esquerda;
  à direita botões **80×48 com legenda embaixo, gap 8** (`l.890-893`): Add/Adicionado, Download,
  **Créditos** (só álbum, some na própria página de créditos — `credits_album` `l.984`,
  `credits_shown` `l.1029`), Share, More; gaps: 48 sobre os controles, 48 até a tabela
  (`HERO_CONTROLS_GAP`/`HERO_TABLE_GAP=48`, `l.1576-1578`); página de álbum **não tem filtro**
  (`actions(..., None)` em `l.3828-3833`). Estreita (`HEADER_NARROW=600`, `l.1858`): só 1º botão + More.
- Tabela (`widgets.rs:2597-2783,3334-3899`): linhas **48 pt**; colunas `# 42` + título + artista +
  álbum (fora na página do álbum) + **duração 77** + célula de botões (`number 42`, `time 77`,
  botões 100 com `#` / 130 sem, `l.2707-2717`; mínimos título 150 / artista 120 / álbum 110;
  `<800` some duração+botões, `<600` só `#`+título, `TABLE_NO_TIME=800`, `TABLE_TITLE_ONLY=600`).
  Cabeçalho 36 pt, **12 pt semibold caps branco 60%** (`table_header`, `l.2843`). Hover: **ícone de
  play sobre o número** (`l.3417-3433`), botões `"…"`, **`"+"` (add-to-playlist direto,
  `ROW_ADD=Icon::RowAdd`, `l.3901-3908`)** e coração **sempre visíveis, 24 pt, gap 8, branco 60%**
  (`l.3780-3782`); coração/…"…" somem fora do hover só quando vazios (`l.2257-2262, 3830-3835`).
  Multi-disco numerado por volume com títulos (`volume_spans`, `l.3835-3841`).
- Menu de faixa (`menus.rs:1084-1224`): ordem Play next, Add to queue, **Add to playlist >**
  (**Create new playlist, Show all playlists, RECENT 4** — `RECENT_PLAYLISTS=4`, `l.35,489-576`),
  Remove from playlist, coleção, Save for Later, Go to track radio, Go to album (fora na própria),
  **Credits (só da faixa que toca)**, Go to artist (submenu se >1), **Share >** (heading
  "Share with anyone" + texto, **Copy link + Copy embed code** — `ShareOpts`, `l.339-483`),
  Download, plugins. **Cabeçalho com capa 38 (raio 2), título e artistas** (`head`, `l.132-190`).
  Menu do álbum (`l.1582-1624`): Play now, Play next, Add to queue, Add to playlist (com prefetch),
  coleção, Save for Later, Go to artist, Share, Download, **Credits → `ShowAlbumCredits`**.
- Rodapé (`collection.rs:3875-3915`): 24 pt após a tabela, data (`format_date`), faixas+duração,
  linhas `℗`/`©` mescladas por texto (`copyright.kind P→℗, C→©`, `l.3886-3911`).
- Seções (`album_extras.rs:354-428`): Other versions / More by artist / Related albums /
  Related artists, lidas quando o rodapé chega perto (`near`, 600 pt de folga), 40 pt entre elas,
  cada uma com **View all → `pages/single-module-page/…`** (`pages.rs:604-640` — `album_shelves`
  classifica por `showMore.apiPath` + tipo `ALBUM_LIST`/`ARTIST_LIST`).
- Barra fixa (`sticky.rs:1-130,251-351`): **88 pt (capa 64 + 12/12)**, capa + título + byline +
  ações como botões com legenda (68 rotulado / 44 só-ícone, título mín 140); wash da capa
  desfocada a 0.4 + **fade de gradiente vertical de 10 px** (`l.288-311`).

## 2. Créditos + aba Info (`album_credits.rs`, `album_extras.rs:18-31`)

- Rota `/album/{id}/credits`: mesmo herói (**data longa** "September 27, 2011" em vez do ano —
  `album_hero(..., full_date=true)`, `collection.rs:4110-4136`) e mesmas ações **sem Créditos**;
  abas **Credits / Info** (16/24 medium, gap 40, aberta em accent + linha 2 px — `tabs`, `l.131-182`),
  32 pt sob os controles (`l.117`).
- Aba Credits: grade `repeat(auto-fill, minmax(350px,1fr))`, gap 24, 56 pt mais estreita à direita
  (`CARD_MIN=350`, `CARD_GAP=24`, `l.38-40,494-506`); card = banda 72 (número + título + artistas +
  `…` com o `item_menu` da faixa) sobre papéis (rótulo caps 10 + nomes 14, `Cell`, `l.195-250`;
  nomes em ordem alfabética, artistas do TIDAL viram links); divisória `#303036`/1 px entre papéis;
  cores dark: corpo `surface`, banda `#242429`, linha branca 4% (`CardColors`, `l.391-411`).
- Aba Info (`info_tab`, `l.617-783`, coluna 752): "Album Review" (texto TiVo com links + fonte),
  depois "Additional Credits" (papéis do lançamento).
- Endpoints (`api/tidal/mod.rs:2576-2632`): `GET albums/{id}/review` (**404 = sem review**),
  `GET albums/{id}/credits` (papéis do lançamento), `GET albums/{id}/items/credits?limit=100&offset=`
  (por faixa, **pula vídeos**, até 1000 faixas). Parse: `parse_credits`, `parse_album_items_credits`
  (`mod.rs:3740+`; testes `tests.rs:993,1278` + fixtures `album_items_credits.json`, `album_review.json`).

## 3. TidalGPUI hoje — o que existe e o que falta

- `pages/album.rs:1-274`: herói 320 (`HERO_COVER=320`, não 240), **byline antes do título, sem foto**,
  meta só faixas+duração (`TRACKS_DURATION`), sem ano; `quality_pill` existe (`quality_pill.rs:65` —
  rótulos/cores/22 pt/raio 8 OK) mas sempre do `audioQuality`, nunca das tags; ações = pills do kit +
  coração/share/more ghost inline — **sem Créditos, sem Download, sem layout 80×48, sem filtro
  removido** (`enable_filter(FILTER_TRACKS)` em `album.rs:106`); **sem rodapé, sem shelves, sem
  backdrop**; `sticky()` (`album.rs:180`, `header.rs:92-128`) = barra 64 genérica **sem capa, sem
  byline, sem véu/fade** (desvio assumido em `header.rs:89-91`).
- `pages/track_table.rs`: linhas 48 OK; cabeçalho `#/Title/Artist/Album/Duration` 32 pt com sort
  (`column_header`, `l.1626-1723`) — **sem caps 12/semibold-60% do TIDAL, sem coluna `+`, sem
  play-sobre-número no hover** (número estático `l.1319-1330`; coração + `…` 28 px aparecem no
  group-hover `l.1478-1564`, mas **falta o botão `+`**); texto: título corre com `text_10` mas
  artista `text_20` e duração `text_30` — pedido item 2 quer **todas as linhas na cor do título**.
- Menus: `track_menu.rs:143-191` — ordem próxima da referência, mas **sem cabeçalho com capa**,
  **sem submenu Share** (só `CopyLink`, `l.182` — sem heading, sem embed), Credits só na faixa que
  toca (igual à referência); `RECENT=4` em `playlist_picker.rs:26` (o pedido item 3 pede 10 —
  **diverge do TIDAL/TidalFast, que usam 4**); `item_menu.rs:267-284` — álbum sem Share/embed e
  **Credits reabre a rota do álbum (`l.737-739`, no-op)** em vez da página de créditos.
- Créditos: **inexistentes como página** — sem `Route::AlbumCredits` (`router.rs:45-119`),
  `AlbumData` = só `album + tracks` (`store.rs:129-132`), `load_page` não busca review/credits/shelves
  (`store.rs:909-915`). Mas a API já existe: `album_review`, `album_credits`, `track_credits`,
  `album_track_credits`, `album_page` (`tidal/src/catalog.rs:60-120`, com testes e fixtures
  `album_review.json`, `album_credits.json`, `album_page.json`); `model::{Credit,TrackCredits}`
  existem (`model/src/catalog.rs:95-113`).

## 4. Campos da API que faltam no modelo/DTO do TidalGPUI

| Campo TIDAL | TidalFast | TidalGPUI | Efeito |
|---|---|---|---|
| `artist.picture` nos artistas do álbum | `Album.artists[].picture` → avatar (`collection.rs:4176-4190`; fallback `known_artist` 40 px) | `ArtistRef` sem `picture` (`model/catalog.rs:8-11`); DTO descarta (`dto/catalog.rs:42-66`) — só `Artist.picture` solo existe | sem foto circular no byline |
| `mediaMetadata.tags` | `quality_tags` → `QualityBadge::of` (`models.rs:260-264`; `convert.rs:670`) | ignorado; badge só de `audioQuality` | selo MAX errado quando `audioQuality=HIGH` + tag `HIRES_LOSSLESS` |
| `videoCover` | URL animada (`convert.rs:360`) | ignorado no DTO (fixtures têm `videoCover:null`) | sem capa animada |
| `copyrights[]` (kind P/C) | `Vec<Copyright>`, mescla ℗/© (`collection.rs:3886-3911`) | `copyright: Option<String>` único | rodapé perde 2ª linha |
| `release_date`, `numberOfTracks`, duração | herói + rodapé | existem — só não renderizados no rodapé | — |
| review/bio, credits, items/credits, `pages/album?albumId=` | `album_review/album_credits/album_shelves` | endpoints existem; **nada no store/UI** | item 5 inteiro |

## 5. Limitações GPUI-KIT / GPUI (fonte na dependência)

- **Sem blur/backdrop-filter no GPUI 0.3.14**: `shell/now_playing/backdrop.rs:3-11` documenta —
  nada de `blur()`/`saturate()` no estilo nem transformação afim p/ `img`/`div`; o workaround
  adotado é CPU off-thread (`image` crate, blur raio 28 em capa 256 + saturação 1.3). Para o álbum
  isso **não bloqueia**: o TIDAL usa capa **nítida** sob véu 60% + gradiente (só playlist/mix têm
  `blur(50px)`); `linear_gradient`/`linear_color_stop` **existem** no gpui (já usados em
  `pages/cards.rs:325-330`) e `img().object_fit(Cover)` cobre `background-size: cover`.
- `letter-spacing` (tracking 1.2 das metas, .96 do badge): token existe
  (`typography::TextStyle.letter_spacing`, usado em `quality_pill.rs:44-50`) mas o comentário em
  `quality_pill.rs:43-44` registra que **o GPUI não aplica tracking** — aceitar aproximação.
- GPUI-KIT fonte: `labs/GPUI-KIT/crates/{base,component,…}` (workspace pinado `gpui-kit =0.11.0`,
  `Cargo.toml:12`); `linear_gradient` em `component/src/attachment.rs:1374`, `button.rs:1441`.

## 6. Como o Talune obtém créditos (para espelhar contrato)

- `talune-api/src/catalog.rs:1125-1180` `album_credits_inner`: `albums/{id}/review` (**404=None**),
  `albums/{id}/credits` (papéis do lançamento), `albums/{id}/items/credits` paginado
  (`limit=CREDITS_PAGE`, até `MAX_CREDITS_TRACKS=1000`, `truncate`), erro que não seja 404 propaga.
- Contrato: `talune-protocol/src/lib.rs:1858` `AlbumCredits { review, roles, tracks }`;
  dispatch `talune-engine-dispatch/src/catalog.rs:184`; `CHANGELOG`: `catalog.albumCredits`
  (review + créditos + items/credits). Porém `talune-app/tasks/plano-itens-1-10.md:129` e
  `todo.md:167`: **cliente ainda não consome** — plano é texto/review abaixo de ano·faixas·duração
  + créditos em modal (diferente das abas do TidalFast/TIDAL).

## 7. Proposta de tarefas (pequenas, independentes, cada uma com teste)

1. **Foto do artista no DTO/modelo** — `tidal/src/dto/catalog.rs:ArtistDto` (manter `picture` no
   `into_artist_ref`), `model/src/catalog.rs:ArtistRef { picture: Option<Image> }`; teste: fixture
   `album.json` → `artists[0].picture == Some(...)`.
2. **Tags/videoCover/copyrights no modelo** — `AlbumDto`: `mediaMetadata.tags → quality_tags:
   Vec<String>`, `videoCover → Option<String>`, `copyrights: Vec<Copyright{kind,text}>`;
   `model::Album` idem + `QualityBadge::of(&[String])` portado (`collection.rs:805-831`);
   `quality_pill` passa a receber o tier das tags; testes unitários (MAX/HIGH/LOW/none).
3. **Fundo do álbum** — `pages/album.rs`: `img` da capa em largura total atrás do herói
   (top 450, `background-position center` via `ObjectFit::Cover`), véu preto 60% +
   `linear_gradient` até preto sólido; reutilizar `thread` de blur do now-playing só p/ playlist/mix
   depois; teste de janela: pixel/elemento `album-backdrop` atrás do `album-hero`.
4. **Herói fiel** — capa 240, título 32→18, byline com avatar 20 redondo clicável, meta caps
   (`TRACKS_DURATION` + ano + badge das tags), ordem capa|título|artista|faixas(duração)|ano+qualidade;
   teste de janela compara `album-hero`/`album-artist-0`/meta.
5. **Ações do cabeçalho** — botões 80×48 com legenda embaixo (Add, Download toggle, **Créditos**,
   Compartilhar, Mais), pills 160×48, gaps 48/48; **remover `enable_filter`** do álbum;
   `Header::Credits` abre `Route::AlbumCredits`; testes `entries`-like p/ `ActionIds`.
6. **Tabela do álbum** — coluna `+` (abre `playlist_picker::submenu` ancorado), play sobre o `#` no
   hover (troca número→ícone, tocando→`audio-lines`), cabeçalho `# TÍTULO ARTISTA DUR.` caps 12
   semibold 60% + coluna sem título p/ `+`/coração, todas as células de texto em `text_10`;
   testes: `displayed_tracks`, hover-visibility, sort (estender `track_table` tests).
7. **Menu de faixa** — cabeçalho capa 38/título/artistas + submenu Compartilhar (heading, texto
   "podem ser abertas em outros serviços", Copiar, Código embed via `dialogs::Request::Embed`);
   manter RECENT=4 do TIDAL e anotar divergência do pedido (10); testes `entries`/`fill`.
8. **Rodapé + seções** — data completa, faixas, linhas ℗/©; `AlbumData.shelves: Vec<Shelf>`
   via `api.album_page` lazy (quando rodapé visível) + fileiras com View all → `Route::Shelf`;
   testes de store com `TestServer` (`album_page.json`).
9. **Barra fixa com capa** — `header.rs::sticky_bar`: capa 64 + título + byline + ações compactas,
   wash 0.4 + fade 10 px, altura 88; testes de visibilidade por scroll (`sticky_visible`).
10. **Página de créditos** — `Route::AlbumCredits`, `store.AlbumCreditsData { review, credits }`
    (`album_review` + `album_credits` + `album_track_credits` full, cap 1000), `pages/album_credits.rs`:
    herói data longa sem botão Créditos, abas Credits/Info, grade de cards (350/gap 24, banda 72,
    `…` por faixa, links de artista), Info (review + fonte + Additional Credits); testes de janela
    com fixtures (`album_credits.json`, `album_items_credits.json`, `album_review.json`).
11. **Capa animada** — `videoCover` URL + overlay de vídeo mudo em loop sobre `hero_image`,
    atrás de `settings.animated_covers`; teste: com setting off, sem overlay.
12. **i18n pt-BR** — novas strings (`Créditos`, `Info`, `Additional Credits`, `Album Review`,
    embed, `℗/©` inalterados) em `messages.rs` + `assets/i18n/pt-BR.po`; teste `messages` cobre chaves.
