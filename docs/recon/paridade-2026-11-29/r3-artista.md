# R3 — Página do artista (item 6 do pedido) — levantamento somente leitura

Data: 2026-11-29. Escopo: cabeçalho + botões sem rótulo, abas, 5 faixas populares
com capa, "ver todos" (300 músicas), carrosséis que cabem na largura com setas e
"Ver tudo", páginas de listagem. Capturas-base:
`Captura_de_tela_20261129_113256-1.png` (herói + abas Tudo/Música/Sobre),
`..._113450-1.png` (5 populares com capa, colunas TÍTULO/ARTISTA/ÁLBUM/DUR. + `+`♥),
`..._113740.png` (listagem numerada com capa, Reproduzir/Aleatório).

Referências: `labs/TidalFast/src/ui/artist.rs` (+ `collection.rs`, `widgets.rs`,
`model.rs`, `api/tidal/{mod.rs,pages.rs}`), `source/crates/app/src/shell/pages/
{artist,shelf,grid,cards,page_list}.rs`, `router.rs`, `pages/store.rs`,
`crates/tidal/src/catalog.rs`, Talune
`talune-app/client/src/components/comum/Trilho.svelte`.

## 1. O que o TidalFast faz (referência a portar)

Herói — `labs/TidalFast/src/ui/artist.rs:498-554`
- `artist_hero`/`artist_hero_own`: nome 32pt à esquerda + seguidores ("163,9 mil fãs",
  `followers_label`, `:474-494`, compacto com vírgula decimal em pt-BR).
- `ARTIST_NAME_TOP = 253.0` (`:554`): texto assentado no pé do retrato.
- Bio inline 2 linhas + "Read more" → diálogo (`artist_bio`, `:560-618`; diálogo
  `bio_dialog`/`reader_dialog`, `:735-889`).
- Fundo: `backdrop` (`:1228-1291`) — retrato 575px (`PORTRAIT`, `:1291`) em 3 cópias,
  véu `Rect 480` alto (`:1239`), dim 20 % centro / 60 % laterais, fade para a cor da página.

Botões "sem rótulo" — `artist_actions` (`:891-1029`), via `collection.rs`
- Play pill + Shuffle pill (`PILL_WIDTH = 160`, `collection.rs:1840`) à esquerda;
  à direita Follow/Following (cyan quando segue, `:1007-1025`), Artist radio, Share,
  More — `captioned_button` = **ícone sobre a legenda**, 80×48 (`BUTTON_WIDTH`,
  `collection.rs:1849`).
- Responsivo por largura — `header_fit` (`collection.rs:1953-~2060`): primeiro os gaps
  encolhem, depois as legendas caem (ícone 48px + tooltip, `icon_only`, `:2089`),
  depois Share/Credits caem para o More; em `HEADER_NARROW` só ficam primeiro botão +
  More. `ARTIST_CONTROLS_GAP = 92.0` (`artist.rs:1032`) entre fan-count e controles.
- Sticky: `STICKY_AFTER = 440.0` (`:1638`), `sticky_header` (`:1644-1902`) com foto
  redonda, nome, mesmos 6 botões (sem legenda em barra estreita), fundo = foto com
  blur + véu (`:1704-1715`).

Top tracks (5 com capa) — `:55-208`
- Título seção 19pt + "View all" à direita (`:59-117`, gap 16 abaixo, `:117`); mostra
  `limit = 5` (`:135`), linhas 54px (`:140`), **com capa** (`show_cover: true`,
  `:171`), sem coluna `#` (a capa é o play), cabeçalho TÍTULO/ARTISTA/ÁLBUM/DUR
  (`table_header`, `:168-179`), colunas BPM/KEY quando há `audio_analysis`.
- Clique toca **o artista a partir da faixa** (contexto = `artist.uri`, `:121-134`).
- "View all" → `Page::ArtistTopTracks` (`:106-109`).

"Ver todos" (listagem, captura `..._113740`) — `top_tracks` (`:1295-1397`)
- Título 27pt + nome do artista linkado; linha `Actions` com **Play + Shuffle**
  (`actions_row`, `:1370`); tabela numerada **com capa** (`show_cover: true`,
  `numbered: true`, `:1383-1386`), paginada por scroll (`can_load_more`, `:1390`).
  Captura mostra ~300 faixas — o endpoint é paginado, a página carrega por janelas.

Discografia em carrosséis — `discography` (`:1036-1149`)
- **5 shelves independentes** (não chips!): Albums, EPs & Singles, Compilations,
  **Live albums**, Appears on (`shelves`, `:1046-1106`), cada uma pulada quando vazia;
  filtro por `album_type` (`ArtistSection::lists`, `model.rs:1152-~1163`); skeleton
  enquanto qualquer grupo carrega (`:1108-1113`).
- Cada shelf: `shelf_more` (`widgets.rs:5201`) → `CardSizing::FEED` (`widgets.rs:4103`):
  `min_width 170` (`CARD_MIN_WIDTH`, `widgets.rs:22`), `gap 16` (`CARD_GAP`),
  `columns = floor((width+gap)/(min+gap))` (`:4116-4118`), card estica para preencher
  (`width()`, `:4120-4123`). "View all" **só quando estoura uma fileira** (`overflows`,
  `artist.rs:1122`). Setas paginam 1 página (`page = (card+gap)*columns`, slide suave
  0.35s `SHELF_SLIDE`, `widgets.rs:5184/5257`); cabeçalho = título + setas + View all
  (`section_header_parts`, `:5050-5181`, setas 16px antes do View all).
- "View all" → `Page::ArtistSection(id, section)` (`:1136-1139`) → grade virtualizada
  que carrega rolando (`section`, `:1401-1618`, `virtual_collection_cards`).

Demais seções — mesma receita (shelf + View-all-condicional + `ArtistSection`):
Playlists (`:214-245`), Vídeos (`:247-275`, `SHELF_SIZING` próprio de `videos.rs`),
Fans also like (`:277-338`), **Credits** (`:340-393`, tabela 5 linhas + View all →
`ArtistSection::Credits`).
- Playlists/Credits vêm dos **módulos da página** `pages/artist` (`api/tidal/
  pages.rs:546-595` `artist_modules`, chamado em `api/tidal/mod.rs:3019-3024`), com
  `more` (caminho `pages/data/…`) para o "View all"; `playlists_all`/`credits_all`
  carregados sob demanda na `section`.
- Perfil próprio (uploader): Edit no lugar de Follow, sem Artist radio, Play/Shuffle
  só com uploads, "Uploaded tracks" (5), "Your profile is empty" (`:2049-2397`).

Abas Tudo/Música/Sobre (captura `..._113256`)
- **Não existem no TidalFast**: `artist.rs` não tem tabs; a página é scroll único
  (herói → bio → ações → top → discografia → playlists → vídeos → relacionados →
  créditos). As abas são do player web do TIDAL, não há `Route`/estado para elas em
  nenhum dos dois codebases. Ver §5 (decisão pendente).

## 2. O que o TidalGPUI tem hoje (gaps)

`crates/app/src/shell/pages/artist.rs` (doc `:1-16` já lista os desvios assumidos)
- Herói: foto redonda 320 (`HERO_PHOTO`, `:47`) + nome + seguidores — **sem** retrato
  de fundo/backdrop, sem bio inline expansível com links (bio = clamp de 300 chars +
  Read more, `:55/486-523`), sem diálogo de bio, sem sticky com foto/blur (sticky atual
  = título + ações, `header.rs:92-128`; desvios assumidos em `header.rs:89-91`).
- Ações (`:221-249`): Play + Shuffle (pills do kit) + **Artist radio com rótulo** +
  Follow + Share + More — botões `ghost` com ícone+legenda **sempre** (`header.rs`):
  sem modo ícone-sobre-legenda 80×48, sem colapso responsivo (`header_fit`),
  sem tooltip. Pedido item 6 = mesmos botões do álbum **sem rótulo** → gap aberto.
- Top tracks: **`TOP_TRACKS_SHOWN = 10`** (`:52`) ≠ 5 do pedido/TidalFast (`artist.rs:135`
  `limit = 5`); tabela `Compact` **sem capa** (`covers: false`, `:150-154`) ≠ captura
  `..._113450` (capa 40px + TÍTULO/ARTISTA/ÁLBUM/DUR. + `+`♥); sem colunas BPM/KEY;
  sem "faixa toca o artista" (ver TrackTable/Player — a confirmar na F3/F4).
- "Show all" → `Route::ArtistTopTracks` (`router.rs:64`) existe, mas a página
  (`top_tracks_page`, `artist.rs:527-581`) tem **só Play, sem Shuffle**, herói compacto
  160 (`:49`), tabela `Virtual` **sem capa** (`covers: false`, `:161-168`). Suporte a
  300 faixas: OK por construção (`WINDOW = 100`, `store.rs:49`, `request_window`,
  `store.rs:322-369` + `PageList`, `page_list.rs`).
- Discografia: **3 chips + grade** (`:375-431`, `card_grid` que quebra linha) ≠ 5
  carrosséis do pedido/TidalFast; sem Live albums e sem Appears on separados
  (`Discography`, `store.rs:166-170`; `ReleaseFilter` tem `AppearsOn`, mas o store só
  busca 3 grupos, `store.rs:933-935` — e `AppearsOn.as_query() == "COMPILATIONS"`,
  `model/catalog.rs:169-173`, i.e. quarto grupo "de graça" no mesmo filtro).
- Similar (`:434-457`) e vídeos (`:459-482`): `card_row` — tem setas, mas **sem
  cabeçalho "Álbuns —( )— Ver tudo" e sem rota de listagem** (sem `ArtistSection`,
  sem View-all). Sem seção Playlists, sem seção Credits.
- `pages/store.rs` `load_page Artist` (`:924-952`): 9 joins (artist, toptracks,
  followers, bio, 3× albums, similar, videos) — **faltam**: módulos
  `pages/artist` (playlists + credits + `more`), `playlists_all`, `credits_all`,
  grupo AppearsOn/Live. `artist_page()` existe no tidal (`catalog.rs:270`) mas o
  store não chama.

Medidas TidalFast × TidalGPUI (carrossel/cards)
| peça | TidalFast (`ui/widgets.rs`) | TidalGPUI (`cards.rs`/`explore.rs`) |
|---|---|---|
| card base | `CARD_WIDTH 204` (`:16`), texto 52 (`:24`) | `CARD_WIDTH 204.0` (`cards.rs:50`) ✔ |
| gap fileira | `CARD_GAP 16` (`:20`) | `CARD_GAP 16.0` (`cards.rs:52`) ✔ |
| largura mín. | `CARD_MIN_WIDTH 170` (`:22`) | **ausente** — `card_element` largura fixa 204 (`cards.rs:743`), `paged_row` não recalcula por largura |
| colunas p/ largura | `CardSizing::columns/width` (`:4116-4123`) | `grid.rs:42` `columns()` — **só usado no `PageGrid` (grade)**, nunca na fileira |
| setas | header 24px, slide 1 página 0.35s (`:5013-5181`, `:5184`) | `explore::arrows/arrow` (`explore.rs:134/219`, FADE 96 + ARROW 32) — genéricas e OK, mas `paged_row` (`cards.rs:995`) não mede "cabe na largura" p/ esconder setas nem faz "View all só se estourar" |
| cabeçalho shelf | título + setas + View-all-condicional (`shelf_more`, `:5201`) | `shelf_section` (`cards.rs:880`) tem View-all sempre-que-`more`, mas artista usa `card_row` **sem cabeçalho** |
| página de listagem | `ArtistSection` → grade virtual + footer (`artist.rs:1401-1618`) | só `Route::Shelf{title,path}` genérica (`router.rs:67`) + `page_grid` (`grid.rs`) — sem seção de artista |

Talune (como dimensiona) — `Trilho.svelte:15-27,161,392,48-53,219-220,269-290`
- `calcularColunasDinamicas(viewport)`: **5 colunas ≤1520px → 10 colunas ≥1880px**,
  interpolado; `tamanhoPagina` opcional sobrescreve.
- Item: `flex: 0 0 calc((100% − (col−1)·gap) / col)` (`:392`) — N cards inteiros sempre
  preenchem a largura (equivale a `CardSizing::width` do TidalFast).
- Setas: anterior/próxima desabilitadas nas bordas (`podeVoltar/podeAvancar`, `:165`),
  passo = **1 card + gap medidos no DOM** (`calcularPassoDoCartao`, `:48-53`),
  scroll suave nativo (`:215-221`); `VerTudo` link ao lado das setas (`:288-290`).
- Lição: TidalFast calcula por largura disponível (colunas = floor), Talune fixa
  colunas por viewport (5–10) e divide; ambos garantem "a quantidade que couber".
  Para GPUI (layout por medida, sem CSS): a fórmula do TidalFast
  (`columns`/`width` com min 170 + gap 16) é a portável; o passo-por-seta do Talune
  (1 card) é mais simples que a página-inteira do TidalFast.

Endpoints que faltam no `crates/tidal` / store (item 6)
1. `pages/artist?artistId=` → módulos Playlists/Credits (+ `more`): `artist_page()`
   existe (`catalog.rs:270-273`) mas **não é chamado** pelo store.
2. Listagens das seções: `page_shelves(more)` genérico existe (`catalog.rs`,
   via `pages.rs`) e `Route::Shelf` existe — falta só a rota/estado por seção do
   artista (álbuns, singles, compilações, live, appears-on, playlists, vídeos,
   fãs, créditos). TidalFast: `Page::ArtistSection` (`model.rs:1098-1122`) + paginação
   (`LoadMoreArtistAlbums`, `model.rs:1772`).
3. Grupo AppearsOn/Live: `artist_albums(AppearsOn)` = mesmo `COMPILATIONS` do v1
   (`model/catalog.rs:219-221`, teste `catalog.rs:1239-1247`) — o split é client-side
   por `album_type` (como `ArtistSection::lists`, `model.rs:1154+`); Live = idem.
4. `artist_top_tracks` paginado além de 100: endpoint OK (`catalog.rs:132-146`);
   store `WINDOW=100` + `request_window` OK — só falta a UI pedir/janelar.
5. Perfil próprio (uploads): sem equivalente (fora do item 6; citar p/ não perder).

Tradução: chaves `artist.*` existem em inglês (`messages.rs:472-481`:
`ARTIST_RADIO_BUTTON`, `TOP_TRACKS`, `SHOW_ALL`, `SINGLES_AND_EPS`, `COMPILATIONS`,
`FANS_ALSO_LIKE`, `ARTIST_ABOUT`, `READ_MORE`, `VIEW_ALL`); conferir catálogo pt-BR
antes de fechar (item 7 relata seções sem tradução; artista pode estar igual).

## 3. Proposta de tarefas pequenas (cada uma = 1 PR testável)

1. **Top tracks 5 com capa** — `artist.rs:145-159`: `covers: true` no `top10`
   (+ `TableLayout`/coluna capa na `track_table.rs`); `TOP_TRACKS_SHOWN` 10→5
   (`artist.rs:52`); cabeçalho TÍTULO/ARTISTA/ÁLBUM/DUR. + `+`♥ (reuso §4).
   Teste: `artist_page_sections_render`-like c/ 5 linhas e capa.
2. **"Show all" 300 músicas com Play + Shuffle** — `top_tracks_page` (`:527-581`):
   `covers: true` no `all_tracks`, botão Shuffle ao lado do Play (espelhar
   `header::shuffle_button`), título "Top Tracks" + contagem (`TRACKS.fill`, já usado
   `:535`). Teste: render da rota `ArtistTopTracks` c/ ambos os botões.
3. **Carrossel que cabe na largura** — portar `CardSizing::{columns,width}`
   (`widgets.rs:4096-4124`, min 170/gap 16) p/ `cards.rs` (ou `grid.rs`); `paged_row`
   (`cards.rs:995`) passa a medir a largura e dimensionar N cards inteiros; setas só
   quando estoura (como `shelf_sized_arrows`, `:5228+`). Teste: `columns()` p/ 5
   larguras (espelhar `grid.rs:148-155`).
4. **Cabeçalho de seção do artista** — novo `section_header` em `cards.rs` (ou reuso
   de `explore::module_header`, `explore.rs:104-131`): título + `(‹) (›)` + Ver tudo;
   card_row do similar/vídeos ganha o cabeçalho. Teste: ids `artist-*-header`.
5. **5 carrosséis na discografia** — trocar chips+`card_grid` (`artist.rs:375-431`)
   por 5 `paged_row` (Albums, EPs & Singles, Compilations, Live albums, Appears on),
   split client-side por `album_type` (regra `model.rs:1154+` do TidalFast); buscar o
   4º grupo (`AppearsOn` → mesmo `COMPILATIONS`, `store.rs:933-935` + filtro).
   Teste: store `discography` c/ 4 grupos.
6. **Rotas de listagem por seção** — `Route::ArtistSection(id, ArtistSection)`
   (`router.rs:45-93`, espelhar enum `model.rs:1098-1122` do TidalFast) + página em
   `page_grid` (`grid.rs`) + "Ver tudo" abrindo a rota; reutilizar `ShelfView`/`page`
   se couber, senão página fina nova. Teste: `every_route_renders_a_view`.
7. **Módulos Playlists + Credits do artista** — chamar `artist_page()` no
   `load_page Artist` (`store.rs:924-952`), estender `ArtistData` (`:148-159`) com
   `playlists: Vec<Playlist>` (+ `more`) e `credits: Vec<Track>`; shelves com a
   receita do §1 + seção Credits (tabela 5 + View all). Teste: fixture
   `pages/artist` (padrão `artist_modules`, `pages.rs:1007-1065` do TidalFast).
8. **Botões do cabeçalho sem rótulo + responsivo** — variante `header.rs` estilo
   `captioned_button` 80×48 ícone-sobre-legenda (`collection.rs:1826`), `labels: bool`
   por largura (`header_fit`, `:1953`), Share/More colapsando; aplicar em artista
   (depois álbum, item 3). Teste: snapshot/golden por largura.
9. **Abas Tudo/Música/Sobre** — decisão de produto pendente (não existe no TidalFast;
   captura é do web): ou fora do escopo (página scroll único como TidalFast) ou nova
   tarefa de design+rotas. Não implementar sem ruling.

## 4. Reutilizável por álbum e Home

- **Carrossel dimensionado (§3.3)**: serve Home (`shelf_section`, `cards.rs:880`) e
  busca/coleção (`collection_grid` usa `page_grid`, mesma fórmula) — trocar o 204
  fixo pelo `width()` calculado; `explore::arrows/arrow` já servem às setas.
- **Cabeçalho título+setas+Ver-tudo (§3.4)**: Home, álbum ("Mais álbuns do artista",
  item 3 do pedido) e playlist — um só `section_header`.
- **`page_grid` + `PageList`** (`grid.rs`, `page_list.rs`): listagens de seção do
  artista, do álbum e "Ver tudo" da Home — mesma grade virtualizada.
- **Tabela com capa + `+`♥ + Play-a-partir-daqui (§3.1/3.2)**: top tracks do artista
  = tabela do álbum (item 3) com `show_album: true`; `TrackTable::CurrentRoute` +
  `PlayContext::Artist` já existem (`track_table.rs:954`).
- **Herói + sticky + backdrop**: o sticky com foto/blur e o `header_fit` valem para
  álbum (item 3) e playlist (item 18) — implementar uma vez em `header.rs`.
