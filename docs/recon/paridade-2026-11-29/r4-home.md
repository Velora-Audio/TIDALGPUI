# R4 — Aba Música/Home: seções, grade × carrossel, cabeçalho "Porque…", "Minhas músicas", remoção e tradução (itens 7, 8, 9)

Levantamento somente-leitura. Alvo `/home/gusmunix/Developer/TidalGPUI/source` (TidalGPUI),
referência `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast` (TidalFast).
Caminhos abaixo são relativos à raiz de cada repo, salvo indicação.

Capturas (todas mostram o cliente oficial TIDAL em pt-BR, não os clones — ver §F):
- `Captura_de_tela_20261129_114408.png`: "Tocadas Recentemente" em **grade** 3 colunas × 3
  fileiras (capa, título, artista, menu `…`); grade de atalhos 3×2 no topo com o tile
  "Minhas músicas / My Tracks" (capa em degradê) levando a Coleção > Faixas.
- `Captura_de_tela_20261129_114539.png`: seção "Porque Você Ouviu / Blonde On Blonde" —
  cabeçalho em **duas linhas com a capa pequena do disco ouvido à esquerda**
  ("PORQUE VOCÊ OUVIU" pequeno + "Blonde On Blonde" grande), "Ver todos" à direita, e o
  carrossel de sempre abaixo (capas quadradas).

---

## A. Inventário das seções do item 7 (onde cada uma vive)

Todas as seções nomeadas no item 7, exceto as 3 finais client-side, são **shelves vindas
do servidor** (`home/feed/static` v2 com fallback `pages/home` v1). O app só imprime
`shelf.title` verbatim. Referências de código da Home do alvo:
`crates/app/src/shell/pages/home.rs` (`feed()` em `:356-442`, `shelf_row()` em `:619-626`
→ `cards::shelf_section()`).

| Seção do pedido | Origem (servidor × cliente) | Alvo | TidalFast |
|---|---|---|---|
| Atalhos (5 discos + "Minhas músicas") | `SHORTCUT_LIST` do feed → grade de tiles no topo; fallback: 6 playlists da biblioteca | `home.rs:494-527` (`shortcuts()`), tiles `tile()` `:531-568`; fallback `library_tiles()` `:574-613` | `src/ui/home.rs:156-186` (`quick_access_tiles()`), grade `:272-480`; mesmas constantes (`TILE_HEIGHT 60`, `TILE_ART 44`, 3 colunas — alvo copia em `home.rs:57-62`) |
| "Álbuns sugeridos para você", "Álbuns que você vai curtir", "Rádio personalizada", "Mixes personalizados", "Porque você ouviu <disco>", "<década> e mais", "Porque você gostou", "Novas e recomendadas", "Playlists de usuários…", "… and more", "Artistas favoritos", "Explorar essenciais", "Seus favoritos que ficaram para trás", "Suas playlists favoritas", "Playlists populares no TIDAL", "Seu histórico de plays" | Servidor: módulos do feed v2 (`HORIZONTAL_LIST`, `HORIZONTAL_LIST_WITH_CONTEXT`, `TRACK_LIST`, `COMPACT_GRID_CARD`, `MAGAZINE`, `SHORTCUT_LIST`…), títulos já localizados conforme o `locale` pedido | Parse em `crates/tidal/src/dto/pages.rs:510-570` (`feed_shelf()`); render em `crates/app/src/shell/pages/cards.rs:880-966` (`shelf_section()`) | Parse em `src/api/tidal/pages.rs:293-396` (`feed_shelves()`/`feed_shelf()`); render da aba principal em `src/ui/home.rs:484-546` (`tidal_shelves()`); abas Staff Picks/Uploads em `src/ui/home_feeds.rs:68-113` (`show()`) |
| "Tocadas recentemente" (grade) | Servidor (`COMPACT_GRID_CARD`; no fixture do TidalFast aparece como `TRACK_LIST` `moduleId: "recent"` — `src/api/tidal/fixtures/home_feed_v2.json:32`) | `home.rs:387-394` + seção client-side `track_section()` `:445-463` (tabela compacta, não grade) | Seção client-side `recently_played()` `src/ui/home.rs:757-842` (carrossel) + `songs()` em grade só nas abas Staff Picks/Uploads (`home_feeds.rs:201-242`) |
| "Porque você ouviu/gostou <disco>" com capa | Servidor (`HORIZONTAL_LIST_WITH_CONTEXT`, disco ouvido no `header.data|item`) | Só o **texto** do header é anexado ao título (`dto/pages.rs:516-532`); a capa é descartada (`model::Shelf` só tem `title/layout/items/more` — `crates/model/src/shelf.rs:6-13`) | Idem: texto anexado (`pages.rs:312-327`), capa descartada (`Shelf` em `src/api/models.rs:966-1013` não tem campo de capa de header) |
| "Minhas músicas" (tile → Coleção > Faixas) | **Não existe em nenhum dos dois clones** (grep em `labs/TidalFast/src` por `My Tracks|Minhas músicas` retorna zero; no alvo `shortcuts()` só usa `SHORTCUT_LIST` ou as 6 playlists) | Rota de destino já existe: `Route::LikedSongs` (`crates/app/src/router.rs:71`, serializa `"liked"` em `:116`) | Destino existe: `Page::LikedSongs` (`src/ui/sidebar.rs:477`, entrada `liked_entry()` `:461-480`) |
| "Seus artistas mais ouvidos" (item 8, remover) | Seção **client-side** ao fim do feed, depois das shelves (incl. a shelf do servidor "Your listen history") | `home.rs:403-426` (grade `card_grid` com `TOP_ARTISTS`), dados de `favorite_artists` em `fetch_sections()` `:291-299` (o comentário em `:291-294` admite: "o TIDAL v1 não tem endpoint de artistas mais ouvidos"; limite `TOP_ARTISTS_LIMIT 50` em `:56`) | `src/ui/home.rs:102-104` + `top_artists()` `:844-923` ("Your top artists"); dados em `app.home.top_artists` (`src/model.rs:835`), carga/restauração em `src/app.rs:2315,2754,4861-4864,4967` |
| Destaques "Featured" (item 9) | Servidor (`MAGAZINE`/`FEATURED_PROMOTIONS`, imagem 550×400) | `describe()` mapeia `Promo` em `cards.rs:605-615`, mas `card_element()` (`:728-785`) desenha **capa quadrada** `CARD_WIDTH` (204px, `:50`) via `cover_image()` (`:662-689`, `w==h==size`) + título/subtítulo — proporção errada, sem kicker/texto | `promo_card()` (`home_feeds.rs:493-585`) com `PROMO_ASPECT = 400/550` (`:47`), altura `promo_height()` (`:483-491`: imagem + 16 + kicker 10/12 + 8 + título 18/24 + 4 + texto 14/20; título 2 linhas sem texto senão 1, texto ≤ 2), fileira `FeaturedRow::Feed` (`:399-443`: cards de 300pt, gap 16, 1–8 colunas preenchendo a largura) vs `::Module` (boxes de 250pt, gap 24) |

---

## B. Tradução: causa raiz (comprovada no código)

**Causa raiz: o `locale` enviado à API do TIDAL é uma constante fixa em inglês nos dois
projetos; os títulos das seções vêm do servidor já localizados nesse idioma, e a UI os
imprime verbatim sem passar por nenhum catálogo.**

1. Alvo: `crates/tidal/src/pages.rs:22-23` — `pub(crate) const LOCALE: &str = "en-US"`,
   usado em `home_feed_v2()` (`:46-50`), `home_page_v1()` (`:69-75`) e `page_value()`/
   view-all (`:99-101`). O mesmo fixo aparece em `crates/tidal/src/feed.rs:51-57`
   (`feed_query()`) e `crates/tidal/src/activity.rs:39-41` (`locale_query()`). Testes
   cravam o inglês: `pages.rs:241,447,490`, `feed.rs:143`, `activity.rs:80`,
   `catalog.rs:843,1134` (`path.contains("locale=en-US")`).
2. TidalFast: `src/api/tidal/mod.rs:54` — `const LOCALE: &str = "en_US"` (notar o formato
   **divergente**: underscore vs hífen do alvo), usado no home feed, páginas, busca e
   activity (`mod.rs:1086,1104,1123,2711,2936,3049`; `search.rs:194`; `activity.rs:199`).
   Testes cravam `locale=en_US` (`src/api/tidal/tests.rs:1029,1058,1393,1420`).
3. Nenhum dos dois traduz título de servidor: alvo `cards.rs:909-913`
   (`div().child(shelf.title…)` direto); TidalFast `widgets::shelf_more()` recebe
   `&shelf.title` verbatim (`home.rs:528-540`, `home_feeds.rs:99-107`); o "Because…"
   só concatena o `header.data|item.title|name` verbatim (alvo `dto/pages.rs:517-531`;
   TidalFast `pages.rs:313-326`).
4. O que **é** traduzido são só as seções client-side, e as chaves existem nos dois
   catálogos: alvo `messages.rs:500-503` (`RECENTLY_PLAYED`, `TOP_ARTISTS`, `FOR_YOU`,
   `STAFF_PICKS`) + `pt-BR.po:1349-1363` ("Reproduzidos recentemente",
   "Artistas mais ouvidos", "Para você", "Escolhas da equipe"), `VIEW_ALL`
   (`messages.rs:481`, `po:1274`); TidalFast `gettext(app.locale, "Recently played" |
   "Your top artists" | "Your top tracks" | "For you" | "View all" …)` (`home.rs:501,
   766,776,797,853,863,878,1039-1040`) + `assets/i18n/pt-BR.po:61,2019,2213,2455,2459,2467`
   ("Your top artists" → "Seus artistas mais ouvidos", `:2459`). Por isso só as seções
   client-side saem em pt-BR e todo o resto do feed sai em inglês.
5. Formato do locale a enviar é questão aberta: alvo usa `en-US`, TidalFast `en_US`; para
   pt-BR será preciso sondar a API (`pt-BR` × `pt_BR`) — ver tarefa T1.

Nota de vocabulário (item 8): o pedido escreve "Seus artistas mais ouvidos", que é a
tradução **do TidalFast** ("Your top artists" → `pt-BR.po:2459`); no alvo a seção
equivalente chama-se `TOP_ARTISTS` = "Top artists" → "Artistas mais ouvidos"
(`messages.rs:501`, `pt-BR.po:1353-1355`) em `home.rs:403-426`.

---

## C. Grade × carrossel (o que portar do egui)

- Alvo ignora o layout: `shelf_section()` (`cards.rs:880-966`) só filtra `Pills|Links`
  (`:889-894`) e desenha **tudo** como `paged_row()` carrossel (`:952-957`, setas em
  `explore::arrows()`); `card_grid()` (`:1032-1047`, quebra de linha) só serve à
  discografia e aos top-artists da Home. `ShelfLayout::Compact` do parse (`dto/pages.rs:
  533-537`: `COMPACT_GRID_CARD → Compact`, `SHORTCUT_LIST → Shortcuts`) nunca vira grade.
- TidalFast na aba principal faz o mesmo (tudo carrossel em `tidal_shelves()`); a grade
  existe só nas abas Staff Picks/Uploads: `songs()` (`home_feeds.rs:201-242`) com as
  constantes `:30-45` (`SONG_ROW 72`, `SONG_COVER 56`, `SONG_ROWS 3`, `SONG_COLUMNS 3`,
  `SONG_COLUMN_MIN 200`, `SONG_GAP 32`), `song_columns()` (`:43-45`, 3→2→1 colunas
  conforme a largura, sempre 3 fileiras — `shown = min(len, colunas*3)`), preenchimento
  **por coluna primeiro** (`col = pos/rows`, `row = pos%rows`, `:230-241`), capa 56 com
  play no hover, título 14 semibold + artista 14, `E` de explícito, `…` a 35% de branco
  (`:244-374`), teste de larguras em `home_feeds.rs:624-635`.
- Ou seja: nem o TidalFast faz a grade na aba principal — o comportamento da captura é
  o do cliente oficial para `COMPACT_GRID_CARD`. Portar = implementar a grade no alvo
  (tarefa T3), usando `home_feeds.rs:30-45,201-374` como especificação executável.

## D. Cabeçalho "Porque você ouviu/gostou" com capa (o que falta nos dois)

- Nenhum dos dois guarda a capa do header: parses só concatenam o nome
  (alvo `dto/pages.rs:516-532`; TidalFast `pages.rs:300-327`), e os modelos não têm o
  campo (alvo `crates/model/src/shelf.rs:6-13`; TidalFast `models.rs:966-1013` tem
  `subtitle/info/promos/marks/module_id`, mas nada de header-cover).
- Render oficial (captura `…_114539`): mini-capa à esquerda + kicker pequeno
  ("PORQUE VOCÊ OUVIU") + título grande (o disco) + "Ver todos" à direita; carrossel
  normal abaixo. Tarefa T4 (modelo + parse + variante de cabeçalho em `shelf_section()`).

## E. "Minhas músicas" e remoção (itens 7-fim e 8)

- Tile inexistente nos dois (ver §A). Peça a criar no alvo: tile à grade de atalhos com
  título `messages::LIKED_SONGS` ("Liked Songs" → pt-BR "Músicas curtidas"? conferir
  `po:582`), subtítulo vazio ou contagem, capa (a do tile oficial é um degradê; usar
  placeholder `tidal.image_placeholder` de `cover_image()` ou primeira capa das
  curtidas), rota `Route::LikedSongs` (== Coleção > Faixas). Tarefa T5.
- Remoção (item 8): no alvo, excluir `home.rs:403-426` (seção `home-top-artists-section`)
  + eventual limpeza de `fetch_sections()` (`:291-299`, `favorite_artists`), `TOP_ARTISTS_LIMIT`
  (`:56`), campos `top_artists` (`:115`) e `sections_snapshot()` (`:343`) / teste
  `home_sections_reset_between_accounts` (`:1265+`, respostas `artists_json()` `:1220`).
  No TidalFast o equivalente é `home.rs:102-104,844-923` + `model.rs:835`.

## F. Observação sobre as capturas e o "TidalFast não tem"

As capturas `…_114408`/`…_114539` exibem pt-BR ("Tocadas Recentemente", "Porque Você
Ouviu") e comportamentos (grade `COMPACT_GRID_CARD`, header com capa, tile "Minhas
músicas") que **nenhum dos dois clones reproduz hoje**: ambos pedem `locale` fixo em
inglês (§B) e ambos descartam a capa do header (§D); a grade `Compact` só existe no
TidalFast nas abas Staff Picks/Uploads, não na principal (§C). Logo, as capturas são o
cliente oficial (referência visual) e o TidalFast é a referência de *construção*
(constantes, parse, fileiras featured) — não a prova de que a tradução/layout já
funcionam nele.

---

## G. Proposta de tarefas pequenas (só o alvo; TidalFast é consulta)

- **T1 — locale da UI na API.** Mapear `i18n::Locale::tag()` (`crates/app/src/i18n.rs:
  40-46`: `pt-BR`, `en`, …) para o parâmetro `locale` do TIDAL (sondar `pt-BR` × `pt_BR`;
  hoje `en-US` em `crates/tidal/src/pages.rs:23` e `en_US` no TidalFast
  `src/api/tidal/mod.rs:54`). Assinatura: guardar o locale no `TidalApi`/construtor
  (hoje as queries são montadas sem conhecer a UI: `pages.rs:46-50,69-75,99-101`,
  `feed.rs:51-57`, `activity.rs:39-41`) e atualizar os asserts `locale=en-US`
  (`pages.rs:241,447,490`, `feed.rs:143`, `activity.rs:80`, `catalog.rs:843,1134`).
  Teste: feed_page com `locale=pt-BR` retorna títulos em pt-BR (mock com títulos
  "Tocadas recentemente"); teste de formato do locale para cada `Locale::tag()`.
- **T2 — tradução residual client-side.** Conferir se falta alguma chave das seções
  client-side (`RECENTLY_PLAYED`, `TOP_TRACKS` — ver `messages.rs:473` e `po:1242`,
  `TOP_ARTISTS`, `FOR_YOU`, `STAFF_PICKS`, `VIEW_ALL`, `NOTHING_HERE`); o teste de
  cobertura de catálogo (`crates/app/src/i18n/tests.rs:83+`, "texto escrito direto na
  tela" recusado — `messages.rs:1-6`) já barra regressão.
- **T3 — grade `Compact`.** Em `cards.rs:880-966`, desviar `ShelfLayout::Compact` para
  grade de faixas 3×3 (espelhar `home_feeds.rs:30-45,201-374`: `SONG_ROW/COVER/ROWS/
  COLUMNS/GAP`, `song_columns()`, ordem por coluna, `…` por faixa via `item_menu` como
  em `card_element()` `:735-784`). Teste: shelf `COMPACT_GRID_CARD` com 9 faixas rende
  `id` de grade (não `paged_row`) com 3 colunas a 1085px.
- **T4 — header "Porque…" com capa.** Estender `model::Shelf` (`model/src/shelf.rs:6-13`)
  com `header_title: Option<String>` + `header_cover: Option<Image>`; parse do
  `header.data|item.{title|name}` + imagem (uuid→`Image`, como `present()`/`cover_url()`
  em `dto/pages.rs:29-31` e `cards.rs:657-659`) sem concatenar no `title`; variante de
  cabeçalho em `shelf_section()` (mini-capa + kicker + título + View all). Teste: fixture
  `HORIZONTAL_LIST_WITH_CONTEXT` com header rende título duplo e capa (espelhar
  `src/api/tidal/pages.rs:809-810`: "Because you liked Sample Record").
- **T5 — tile "Minhas músicas".** Em `home.rs:500-527`, anexar após o `SHORTCUT_LIST`
  (ou ao fallback `library_tiles()` `:574-613`) um `CardView { title:
  messages::LIKED_SONGS.text(), route: Some(Route::LikedSongs), … }`. Teste: grade com
  5 discos + tile "Minhas músicas" que abre `Route::LikedSongs`.
- **T6 — remover top-artists (item 8).** Excluir `home.rs:403-426` (+ `track_section`
  segue para recents/top), limpar `fetch_sections()` (`:291-299`), `TOP_ARTISTS_LIMIT`
  (`:56`), campo `top_artists` (`:115`), `sections_snapshot()` (`:339-348`) e o teste
  `:1265+`. Teste: feed com shelf "Your listen history" não renderiza seção de
  artistas abaixo.
- **T7 — featured 550×400 (item 9).** Novo `promo_element()` em `cards.rs` (ao lado de
  `card_element()` `:728-785`): largura fluida por colunas como
  `FeaturedRow::Feed` (`home_feeds.rs:411-443`: cards 300pt, gap 16, 1–8 colunas) e altura
  `promo_height()` (`:483-491`) com kicker/título/texto — hoje `describe()` (`:605-615`)
  joga a 550×400 num card quadrado de 204px. Requer estender `ShelfItem::Promo`
  (`model/src/shelf.rs:41-45`) com kicker/texto/item (vindo de `PromotionDto`
  `dto/pages.rs:182-195`, que já lê `header/short_header/short_sub_header`). Testes:
  aspecto 550:400 em qualquer largura; 3 colunas a 1085px (≈351px, cf.
  `home_feeds.rs:674-691`); título 1–2 linhas e texto ≤2.
