# R6 — Sidebar (11, 12) e página da playlist (18): TidalFast × TidalGPUI

Levantamento somente-leitura. Alvo `/home/gusmunix/Developer/TidalGPUI/source` (TidalGPUI),
referência `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast` (TidalFast).
Captura de referência: `Captura_de_tela_20261129_115812.png` (sidebar: **Música, Feed,
Explorar, Coleção** com flyout aberto; seção "Todas as playlists" com `+` e ordenação;
linhas de playlist com capa + nome + subtítulo).
Escopo: itens 11 (curtidas na sidebar), 12 (ordem da sidebar + menu de Coleção) e
18 (página da playlist idêntica à do TidalFast, com fundo de capa desfocado como em
playlist/mix/rádio — `paint_cover_backdrop` em `src/ui/mod.rs` e `playlist_hero` em
`src/ui/collection.rs`).

---

## 1. Captura 115812 — o que ela mostra (referência)

- Nav: `Música`, `Feed`, `Explorar`, `Coleção` (com `›`), **nesta ordem** — Feed antes de
  Explorar; sem linha de Upload, sem linha de busca, sem linha "Liked Songs" na navegação.
- Flyout da Coleção (7 itens): `Mixes & Radio`, `Playlists`, `Álbuns`, `Músicas`, `Vídeos`,
  `Perfis`, `Salvar para mais tarde`. Sem "Purchases", sem "Downloaded", sem "History".
- "Todas as playlists" com `+` (criar) e botão de ordem; linhas com capa + título +
  subtítulo (`192 itens`, `19 itens`, `TIDAL`).

---

## 2. Item 11 — Músicas curtidas não ficam na sidebar

### TidalFast (referência)

- `labs/TidalFast/src/ui/sidebar.rs:1397-1401` (`playlist_rows`): a entrada de curtidas
  entra **sempre e primeiro**, sem depender de pin:
  `entries.push(liked)` quando `needle` vazio ou casa — antes de todas as playlists.
- `sidebar.rs:461-488` (`liked_entry`): nome = `gettext("Tracks")` (`:474`), subtítulo =
  contagem (`liked_song_count`, `:464`) ou `"Playlist"` (`:466`); `page: Page::LikedSongs`
  (`:477`); toca a coleção da conta (`entry_play_uri`, `:58-68`, chave `LIKED_SONGS_KEY`).
- Menu da linha (`sidebar.rs:3448-3471`): `Play now` + pin. Ordenação: pins primeiro
  (`order_entries`, `:611-618`); `LibrarySort::Tidal` preserva `liked` no topo (`:608`).

### TidalGPUI (alvo) — onde diverge

- `source/crates/app/src/library.rs:274-304` (`sidebar_entries`): `Entry::Liked` **só
  entra se `LIKED_KEY` estiver em `prefs.pinned`** (`:286-288`); comentário `:276-277`
  assume "só entra fixada". Sem pin, a lista começa direto nas playlists/pastas.
- Em compensação o GPUI tem uma **linha de navegação** `nav-liked-songs`
  (`shell/sidebar.rs:434-445`, rail `:1105-1116`) que o TidalFast/TIDAL não têm
  (lá, curtidas são linha da lista, não da navegação).
- `shell/sidebar.rs:696-740` (`liked_row`): capa = coração sobre `fill_30`, subtítulo
  fixo `PLAYLIST` (não a contagem de faixas como no Fast `:464`).

### Proposta (tarefas pequenas)

- **T11a — Curtidas sempre na lista.** Em `library.rs:278-304`, inserir `Entry::Liked`
  no topo de `entries` incondicionalmente (espelhar Fast `:1399-1401`), mantendo o pin
  só como posição. Assinatura inalterada. Teste: `library` (novo `#[test]` ao lado dos
  existentes) — `sidebar_entries(&[], &[], &[], &LibraryPrefs::default())` contém
  `Entry::Liked` sem nenhum pin; e `unpinned_order` não a inclui.
- **T11b — Remover a linha de navegação duplicada.** Apagar `nav-liked-songs` de
  `render_panel` (`sidebar.rs:434-445`) e do rail (`:1105-1116`); checar `Route::LikedSongs`
  continua alcançável pela linha da lista (`liked_row` `:735-737`). Teste: shell/sidebar
  `tests` — `nav-liked-songs` ausente, `playlist-row-liked` presente e clicável.
- **T11c — Subtítulo com contagem.** `liked_row` (`sidebar.rs:716-728`): subtítulo =
  contagem de `Pages::page(Route::LikedSongs)` (como Fast `:461-465`), fallback
  `PLAYLIST`. Teste de render com servidor local (padrão de `pages/collection.rs:1338`).

---

## 3. Item 12 — Ordem da sidebar e menu/flyout de Coleção

### Ordem das linhas de navegação

| Posição | Captura (alvo) | TidalFast `navigation()` (`sidebar.rs:2186-2299`) | TidalGPUI `render_panel` (`shell/sidebar.rs:366-446`) |
|---|---|---|---|
| 1 | Música | Music (`:2186-2198`) | Music (`:367-376`) |
| 2 | **Feed** | Explore (`:2199-2211`) | Explore (`:377-385`) |
| 3 | **Explorar** | Feed (`:2212` via `feed_row`) | Feed (`:386-399`) |
| 4 | Coleção | Upload (`:2213`, some com `hide_uploads_tab` `:1621-1632`) | Upload (`:400-408`) |
| 5 | — | Coleção (`:2287-2299`, `collection_active` cobre 9 páginas `:808-821`) | Search (`:409-419`) |
| 6 | — | — | Coleção (`:420-433`) |
| 7 | — | — | Liked Songs (`:434-445`) |

- A captura **não** é igual nem ao Fast (Feed↔Explore trocados; sem Upload) nem ao GPUI
  (que ainda soma Search + Liked Songs). Busca no Fast mora na topbar — não há
  `sidebar-search` (grep em `sidebar.rs` só acha "search" em comentários/filtro de texto).
- Medidas das linhas (iguais nos dois, manter): Fast `nav_row` = pill **208×40 a 16 px
  da borda, raio 12, caixa de ícone 24, rótulo 14 semibold a 56 px** (`sidebar.rs:1655-1665`);
  GPUI `NAV_ITEM_HEIGHT = 40` (`shell/sidebar.rs:75`), `ROW_HEIGHT = 52` (`:79`),
  `ROW_ART = 36` (`:80`), rail `RAIL_WIDTH = 72` (`:86`) = Fast `RAIL_WIDTH = 72`
  (`sidebar.rs:14`).

### Flyout/submenu de Coleção

- TidalFast `collection_items` (`sidebar.rs:1984-2010`): **9 itens** nesta ordem —
  Mixes & Radio, Playlists, Albums, Tracks (=LikedSongs), Videos, Profiles (=Artists),
  Purchases, Save for Later, Downloaded (própropro, `:2004-2008`). Linhas **190×40**
  (`:2105`), clique abre `Page::*` (`:2159-2161`); clique na linha Coleção abre
  `Page::LikedSongs` (`:2084-2086`).
- Captura: **7 itens** — sem Purchases e sem Downloaded.
- TidalGPUI `flyout` (`shell/sidebar.rs:898-971`): 6 seções (`Mixes…Artists`, `:899-906`)
  + Save for Later, History, Downloads (`:928-953`) = **9 linhas, conjunto diferente**:
  tem History/Downloads (ausentes na captura e no Fast), não tem Purchases; `Artists`
  rotulado `PROFILES` ("Profiles"). Clique abre `Route::Collection` + `show_section`
  (`:916-925`) em vez da página própria de cada seção.
- Medidas: GPUI `FLYOUT_ROW = (190, 40)` (`shell/sidebar.rs:89`) = Fast 190×40.
  Menus: Fast `MENU_WIDTH = 232` conteúdo, `SUBMENU_WIDTH = 192` (`menus.rs:29-33`),
  linhas 42, título 12 semibold; cabeçalho 74 de altura, capa 38 raio 2 a 12/20, título
  14 semibold + subtítulo 12 semibold `#afafb6` (`menus.rs:132-190`). GPUI
  `MENU_WIDTH = 240`, `SUBMENU_WIDTH = 200` (`playlist_menu.rs:20-21`) — 8 px a mais.

### Proposta (tarefas pequenas)

- **T12a — Reordenar navegação pela captura.** Em `render_panel` (`shell/sidebar.rs:366-446`)
  e `render_rail` (`:1027-1116`): ordem Music, Feed, Explore, [Upload], Collection; apagar
  `nav-search` e `nav-liked-songs` (busca fica na topbar; curtidas na lista — ver T11b).
  Teste: ids de nav na ordem `nav-music < nav-feed < nav-explore < nav-collection`.
- **T12b — Flyout = 7 itens da captura.** Em `flyout` (`:898-971`): remover History e
  Downloads (viram só seção/página própria se já existir rota), remover Purchases se um
  dia for adicionado; cada linha abre a rota da seção (`Route::LikedSongs` p/ Tracks etc.)
  em vez de `Route::Collection` + `show_section`. Verificar pt-BR: `Álbuns/Músicas/Vídeos/
  Perfis/Salvar para mais tarde` em `assets/i18n/pt-BR.po`. Teste: flyout tem 7 linhas com
  os slugs (mixes, playlists, albums, tracks, videos, artists, save-for-later).
- **T12c — Larguras de menu.** `playlist_menu.rs:20-21`: 240→232 (conteúdo) e 200→192,
  checando o `min_w` do kit; aplicar o mesmo em `item_menu`/outros menus se repetirem
  as constantes. Teste de regressão visual/golden existente do menu, se houver.

---

## 4. Item 18 — Página da playlist idêntica à do TidalFast

### 4.1 Fundo de capa desfocado (o que o GPUI não tem em nenhuma página)

- Fast `cover_backdrop` (`src/ui/mod.rs:512-548`): backdrop para `Playlist`, `Album`/
  `AlbumCredits`, `Mix` e `Radio` (só no esquema escuro, `:516`). `paint_cover_backdrop`
  (`:593-718`): caixa = **topo 450 pt da página** (`COVER_BACKDROP_HEIGHT = 450`, `:580`;
  `cover_backdrop_rect`, `:572-577`); playlist/mix/rádio = cover pequena (80 px, `:545`)
  **borrada 50 px** (`COVER_BACKDROP_BLUR = 50`, `:586`) sob **véu preto 40 % → preto
  sólido no pé** (`BLURRED_VEIL = 0.4`, `:563`); álbum = cover grande nítida sob véu
  60 % (`ALBUM_VEIL = 0.6`). Posição: playlist mostra o **topo** da capa, álbum o
  **meio** (`:665-672`, `:706-713`).
- GPUI: **nenhum** backdrop em `pages/{playlist,mix,radio,collection,album}.rs`
  (grep `backdrop|blur|paint_cover|cover_wash|scrim` em `crates/app/src` só acha
  `now_playing/backdrop.rs` — pipeline CPU de blur raio 28 em cover 256 px + saturação
  1.3, `:60-84` — e sombras de diálogo). Ou seja: a técnica existe na base, mas nenhuma
  página de coleção a usa.
- Proposta **T18a — Backdrop nas 4 páginas.** Novo `shell/pages/cover_backdrop.rs`:
  `fn backdrop_url(route: &Route, pages: &Pages) -> Option<String>` (80 px, espelha
  Fast `:520-548`) + `fn paint(view, cover_url, tidal) -> AnyElement` (faixa absoluta
  topo, altura 450, blur via `RenderImage` pré-desfocado como `now_playing/backdrop.rs::
  prepare`, véu gradiente 40 %→preto; álbum: nítido + 60 %). Usar em `PlaylistView`,
  `MixView`, `RadioView` (+ álbum quando existir). Teste: unit `backdrop_url` por rota;
  teste de render (página tem `playlist-backdrop` com altura 450).

### 4.2 Herói da playlist

- Fast `playlist_hero` (`collection.rs:3986-4030`) sobre `hero()` (`:118-350`): capa
  **240** (`HERO_ART`, `:68`), sombra `0/16/32` preto 40 % (`:415-424`), raio 2, coluna
  de dados **32 à direita centrada na capa**, `HERO_TOP = 14` (`:72`); rótulo de tipo
  (`Collaborative/Public/Playlist`, `:4000-4006`); título 32→18 por encolhimento
  (ou quebra ≤720 px, `HERO_NARROW`, `:354`); descrição 14 máx 680 px/2 linhas; byline
  44 px com links (`:269-277`, 1ª linha = criador clicável via `owner_byline`, `:4515`);
  meta em **maiúsculas**, linhas a cada 31 px (`:327`), resto do byline + badge de
  qualidade 8 px após (`:303-326`); playlist estreita empilha e centraliza com capa
  **192** (`STACKED_ART`, `:356`, `stack_narrow: true`, `:4027`).
- GPUI `PlaylistView::page` (`pages/playlist.rs:283-373`): capa **320** (`HERO_COVER`,
  `:46`), criador pequeno **acima** do título, título `PAGE_TITLE`, descrição,
  meta `TRACKS_DURATION` — sem rótulo de tipo, sem byline clicável, sem contagem de
  seguidores (`saves_text`, Fast `:4466`), sem colaboradores (`:4584-...`), sem
  "Add collaborator", sem badge, sem empilhamento estreito.
- Proposta **T18b — Herói paridade.** Reescrever `page()` (`playlist.rs:283-373`):
  capa 240 + sombra, coluna a 32 px, `kind` (`COLLABORATIVE/ PUBLIC/ PLAYLIST`),
  byline 1ª linha = criador (link `Route::...`), meta em caps com seguidores +
  duração, badge de qualidade, `stack_narrow` ≤ limiar. Manter ids de teste
  (`playlist-hero`, `playlist-title`). Testes: herói mostra kind + seguidores (servidor
  local, padrão `playlist.rs:686-756`); byline do criador abre a rota certa.

### 4.3 Linha de ações + filtro + tabela

- Fast `actions_row` (`collection.rs:894-981`): Play + Shuffle pills, coração save
  (fora em playlist própria), Share, Download toggle, Edit (própria), More; filtro
  **40 de altura, raio 12, largura total, 40 abaixo dos controles e 40 acima da
  tabela** (`filter_field`, `:1052-1112`, placeholder "Filter playlist on title, artist
  or album"); tabela playlist = numerada + capa + álbum + **added (exceto época
  1970-01-01) + added-by se colaborativa** (`collection.rs:3640-3674`); `Recommended`
  p/ editável (`:3675-3701`); `actions_row` do mix/rádio + **16 px antes da tabela**
  (`radio.rs:151`, `:271`).
- GPUI (`pages/playlist.rs:219-256`, `header.rs`): Play + Shuffle + coração + Share +
  More; filtro/sort via `TrackTable` (`playlist.rs:131-134`); **sem** Download toggle,
  sem Edit na linha, sem medida 40/40/40 documentada; barra fixa `sticky_bar` 64 px
  sem capa/veu (desvio admitido em `header.rs:89-91`).
- Proposta **T18c — Ações/tabela.** Adicionar Download toggle + Edit (própria) à linha
  (`playlist.rs:219-256`, seguindo `header.rs:131-220`); conferir colunas added/added-by
  no `TrackTable` (se faltarem, nova tarefa); filtro com placeholder de playlist e
  espaçamentos 40/40. Teste: linha tem `playlist-download`/`playlist-edit`; tabela mostra
  coluna added exceto data 1970.

### 4.4 Mix e Rádio (mesmo fundo; heróis próprios)

- Fast mix (`radio.rs:181-298`): kind "Mix", **título na cor do mix** (`mix_title_color`,
  `:300-321`), subtítulo ou **"With A, B…"** (`featuring`, `:353-389`), **sem meta de
  contagem** (`meta: Vec::new`, `:221`), ações = play + coração + **reload** (sem share;
  `Actions` `:246-263`), tabela não numerada, sem added.
- Fast radio (`radio.rs:22-178`): kind "Radio", descrição "With…", byline **"Based on
  this X" com link** (exceto seed faixa, `:56-64`/`:343-351`), meta contagem+tempo,
  ações = play + **reload + "Save as playlist"** (`radio_actions`, `:323-341`), tabela
  não numerada, sem filtro.
- GPUI mix (`pages/mix.rs:194-249`): mostra **contagem TRACKS** (diverge), sem cor no
  título, sem "With…", ações com share+more e **sem reload**. GPUI radio
  (`pages/radio.rs:463-556` + `:163-195`): próximo do Fast (play/reload/save), mas
  **sem linha "With…"** e fallback de capa só da semente (Fast `:38-41` usa `page.images`
  quando vazio).
- Proposta **T18d — Mix paridade** (`pages/mix.rs`): cor no título (`title_color` do
  modelo), linha "With…" (`featuring`, 4 nomes), remover meta de contagem, trocar
  share+more por reload (+manter more?). Teste unit `featuring` (espelha Fast
  `radio.rs:391-430`) + teste de render.
- Proposta **T18e — Rádio paridade** (`pages/radio.rs`): linha "With…" + fallback de
  capa; conferir numeração/filtro da tabela contra Fast (`numbered: false`, sem filtro).
  Teste de render com seed de artista.

### 4.5 Menu da playlist na sidebar

- Fast linha de playlist (`sidebar.rs:3383-3420`): menu = `context_menu_items` completo
  (Play now, Shuffle, Play next, Add to playlist [Create new + Show all + RECENT 4,
  `menus.rs:489-592`], Move to folder, Save for Later, Edit/Collaborators NEW/Make
  private-public/Delete se própria senão Follow/Unfollow, Share, Download —
  `menus.rs:1625-1720`) + pin (`:3406`) + "Sort by recently played" se ordem própria
  (`:3407-3419`).
- GPUI sidebar (`shell/sidebar.rs:829-847` + `playlist_menu.rs:32-80`): `fill_with` com
  `lead` vazio → clique direito na sidebar tem **só** Move to folder, Edit, Make
  private/public, Delete + pin — **sem** Play now/Shuffle/Play next/Add to playlist/
  Share/Download/Collaborators/Follow. O `ItemMenu` completo (`item_menu.rs:286-303`)
  só aparece nos cards/headers.
- Proposta **T18f — Menu da sidebar = menu completo.** `Sidebar::playlist_menu`
  (`shell/sidebar.rs:829-847`): compor `playlist_menu::fill_around` com `lead` =
  Play now/Shuffle/Play next/Add to playlist (+cabeçalho capa/título, Fast
  `menus.rs:1548-1559`) em vez de `fill_with`. Acrescentar Collaborators NEW e
  Follow/Unfollow onde faltarem (`item_menu.rs:286-303`, `playlist_menu.rs:89-138`).
  Teste: menu da linha tem `Play now` + `Add to playlist` + `Share`.

---

## 5. Ordem de execução sugerida

T11a → T12a/T12b (mesmos arquivos, mesmo teste de shell) → T18a (backdrop, base das
páginas) → T18b → T18c → T18d/T18e → T18f → T12c. Cada tarefa com teste; textos novos
em `messages.rs` + `assets/i18n/{en,pt-BR}.po` (cobertura total exigida por
`i18n/tests.rs`).
