# R4 — Coleção/Biblioteca/Configurações (auditoria v1)

Recon somente-leitura. Worktree `feat/auditoria-v1`. Todos os caminhos abaixo são
relativos à raiz do repo, salvo indicação contrária.

### E1 — Clique em Coleção só abre o dropdown
- Pedido do autor: "Clicar em Coleção não faz nada, apenas abre o dropdown (como já faz)."
- Estado atual: hoje o clique NAVEGA. A linha `nav-collection` é um `nav_row`
  comum cujo `on_click` abre `Route::Collection`
  (`crates/app/src/shell/sidebar.rs:421-429`, `nav_row` em
  `crates/app/src/shell/sidebar.rs:1455-1492`, `on_click` em
  `crates/app/src/shell/sidebar.rs:1489`). O dropdown é um flyout de HOVER, não
  de clique: `with_flyout` abre enquanto `over_collection || over_flyout`
  (`crates/app/src/shell/sidebar.rs:868-893`) e cada linha do flyout chama
  `collection::show_section` + `router.open(Route::Collection)`
  (`crates/app/src/shell/sidebar.rs:913-921`). No rail recolhido vale o mesmo:
  `rail_row("nav-collection", …)` abre a rota no clique
  (`crates/app/src/shell/sidebar.rs:1533`, sem tooltip de propósito em
  `crates/app/src/shell/sidebar.rs:1529-1532`).
- Causa raiz / lacuna: não há "modo só-dropdown". O pedido inverte o
  comportamento atual: quer o rótulo como âncora de hover (sem navegação no
  clique), com a navegação acontecendo só pelas linhas do flyout.
- Referência: TidalFast lista as páginas da coleção como itens próprios
  (`collection_items`, ordem Mixes/Playlists/Albums/Tracks/Videos/Profiles/… em
  `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/ui/sidebar.rs:1985-2011`)
  e submenu com `data-test` por página (`submenu_test` em
  `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/ui/sidebar.rs:2017-2031`);
  lá cada linha navega para a própria `Page`. Não há precedente de "linha que
  não navega".
- Mudança proposta: em `crates/app/src/shell/sidebar.rs`, separar a âncora do
  flyout da navegação — `with_flyout` passa a receber um `div` sem `on_click`
  (ou com `on_click` só abrindo o flyout no touch), mantendo `flyout_row`
  (`crates/app/src/shell/sidebar.rs:1428-1451`) como único caminho para
  `Route::Collection` + `show_section` (`crates/app/src/shell/…​:917-919`).
  Espelhar no rail (`rail_row` em `crates/app/src/shell/sidebar.rs:1495-1535`).
  Atualizar `crates/app/src/shell/sidebar/tests.rs:1137-1230` (hover + clique
  por seção).
- Teste que prova: `sidebar/tests.rs` — `collection_label_click_opens_no_route`
  (clica em `nav-collection`, afirma `current() != Route::Collection`; abre
  cada `collection-flyout-{slug}`, afirma `Route::Collection`).
- Tamanho: P · Arquivos tocados: `crates/app/src/shell/sidebar.rs`, `crates/app/src/shell/sidebar/tests.rs`
- Dúvida para o autor: no teclado/touch sem hover, como abrir a Coleção? Recomendação:
  manter Enter na linha abrindo a última seção visitada.

### E2 — "Faixas" vira "Músicas" + barra de filtragem
- Pedido do autor: "Faixas trocar para Músicas e colocar barra de filtragem."
- Estado atual: o pill da seção usa `messages::TRACKS_TITLE` = `"Tracks"`
  (`crates/app/src/shell/pages/collection.rs:123`,
  `crates/app/src/messages.rs:339`). A tabela da seção Tracks nasce SEM filtro
  nem ordenação (`TrackTable::new` em
  `crates/app/src/shell/pages/collection.rs:324-339`), enquanto a página
  `LikedSongsView` cria OUTRA tabela sobre a mesma rota COM filtro+ordenação
  (`enable_sorting` + `enable_filter(messages::FILTER_TRACKS)` em
  `crates/app/src/shell/pages/collection.rs:997-1000`). Filtros de texto só
  existem nos grids com `Shelf` (`filter_placeholder` em
  `crates/app/src/shell/pages/collection.rs:176-183`, campo em
  `crates/app/src/shell/pages/collection.rs:724-743`); Tracks/Videos não têm
  `Shelf` (`shelf()` retorna `None` em
  `crates/app/src/shell/pages/collection.rs:131-139`).
- Causa raiz / lacuna: rótulo em inglês + tabela da Coleção sem `enable_filter`;
  o filtro existe só na instância duplicada de Curtidas (ver E6).
- Referência: TidalFast chama a página de `Tracks`
  (`SearchFilter::Songs => "Tracks"` em
  `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/model.rs:913`, sidebar
  `Page::LikedSongs` rotulada `"Tracks"` em
  `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/ui/sidebar.rs:1993`) e o
  filtro da página de faixas diz `"Filter tracks"`
  (`/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/ui/collection.rs:970-976`).
  "Músicas" é decisão de produto nossa (pt-BR), sem precedente no TidalFast.
- Mudança proposta: `crates/app/src/messages.rs:339` — trocar `TRACKS_TITLE`
  para `"Songs"` (+ tradução pt-BR "Músicas"); `CollectionSection::Tracks::label`
  passa a refletir. Em `crates/app/src/shell/pages/collection.rs:324-339`,
  ligar `table.enable_filter(messages::FILTER_TRACKS)` (+ `enable_sorting` se
  paridade com Curtidas). Opcional: `library::track_view` (filtro por
  título/artista/álbum) já existe no patch salvage (ver § patches).
- Teste que prova: `collection.rs`/`sidebar/tests.rs` —
  `collection_tracks_section_filters_by_title_artist_album` (digita no filtro,
  afirma linhas visíveis; pill lê "Músicas"/"Songs").
- Tamanho: P · Arquivos tocados: `crates/app/src/messages.rs`, `crates/app/src/i18n/*.json`, `crates/app/src/shell/pages/collection.rs`, `crates/app/src/shell/sidebar/tests.rs`
- Dúvida para o autor: renomear só o pill da Coleção ou também `Page::LikedSongs`
  ("Liked Songs")? Recomendação: renomear os dois juntos (são a mesma lista).

### E3 — Aba de vídeos não funciona
- Pedido do autor: "Aba de vídeos não funciona." (na coleção)
- Estado atual: a seção Videos é um vazio estático. `shelf()` retorna `None`
  para `Videos` (`crates/app/src/shell/pages/collection.rs:137`), o corpo chama
  `videos_blank` (`crates/app/src/shell/pages/collection.rs:554-556`,
  definido em `crates/app/src/shell/pages/collection.rs:1256-1279`,
  `"Videos aren't available here yet"` em `crates/app/src/messages.rs:559`).
  `fetch_grids` lê albums/artists/playlists/mixes/collection_playlists
  (`crates/app/src/shell/pages/collection.rs:464-472`) — vídeos nunca são
  pedidos. O cabeçalho do módulo assume: "Videos (ainda sem leitura: só o
  vazio)" (`crates/app/src/shell/pages/collection.rs:3-5`).
- Causa raiz / lacuna: falta o endpoint + a leitura + o grid. `crates/tidal`
  expõe `favorite_tracks/albums/artists/mixes/ids` em
  `crates/tidal/src/collection.rs:73-146`, mas NÃO tem `favorite_videos`.
  Leitura de vídeo existe só para catálogo (`catalog.rs:202`, `playback.rs:21`).
- Referência: TidalFast tem `Page::Videos` de verdade: lista `library.videos`
  alimentada por `ApiRequest::FavoriteVideos` (`/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/app.rs:5502-5505`,
  resposta em `…/app.rs:7802-7813`), grid 16:9 próprio
  (`/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/ui/videos.rs:176-194`)
  com vazio "No favourite videos" (`…/videos.rs:66-72`) e endpoint documentado
  `POST users/{id}/favorites/videos` com `videoIds`
  (`/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/api/tidal/tests.rs:546-566`,
  conversão em `…/convert.rs:320`).
- Mudança proposta: `crates/tidal/src/collection.rs` — novo
  `TidalApi::favorite_videos(offset, limit)` (+ `unfavorite` se houver) no padrão
  dos demais; `CollectionGrids` ganha `videos: Vec<model::Video>`; `fetch_grids`
  (`crates/app/src/shell/pages/collection.rs:458-500`) lê em `join!`; seção
  Videos vira grid com `library::video_view` + card 16:9 (novo `video_card`,
  rota `Route::Video`) em vez de `videos_blank`.
- Teste que prova: `crates/tidal` — `favorite_videos_page` (fixture
  `favorites/videos`, afirma ids); `sidebar/tests.rs` —
  `collection_videos_grid_shows_favorites` (mock com vídeos, afirma cards).
- Tamanho: G · Arquivos tocados: `crates/tidal/src/collection.rs`, `crates/tidal/tests/fixtures/favorite_videos.json` (nova), `crates/app/src/library.rs`, `crates/app/src/shell/pages/collection.rs`, `crates/app/src/shell/pages/cards.rs`, `crates/app/src/shell/sidebar/tests.rs`
- Dúvida para o autor: vídeos abrem player próprio ou página? Recomendação:
  rota `Route::Video` existente (usada pelo Save for Later) — confirmar.

### E4 — Grid melhor para os perfis (artistas)
- Pedido do autor: "Usar grid melhor para os perfis." (artistas/perfis na coleção)
- Estado atual: todos os grids usam o mesmo `collection_grid` de cards fixos de
  232 px (`COLLECTION_CARD_WIDTH` em `crates/app/src/shell/pages/cards.rs:414`,
  grid em `crates/app/src/shell/pages/cards.rs:616-651`); o card de artista só
  muda `round: true`, `text_height: 74.0`, sem subtítulo/meta
  (`artist_card` em `crates/app/src/shell/pages/collection.rs:888-903`, cover
  redonda em `crates/app/src/shell/pages/cards.rs:486-559`). Ordenação/filtro
  por `library::artist_view` (nome; `crates/app/src/library.rs:406-419`).
- Causa raiz / lacuna: card de 232 px foi desenhado para álbum/playlist; para
  perfil redondo ele desperdiça espaço e mostra poucos por linha. Não há coluna
  responsiva nem variante "perfil".
- Referência: TidalFast usa colunas responsivas
  (`virtual_collection_cards`: nº de colunas = largura disponível /
  `COLLECTION_CARD_MIN = 212.0` em
  `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/ui/widgets.rs:4645-4682`)
  e o card de artista é `CardCover::portrait` só com o nome
  (`/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/ui/library.rs:168-184`,
  `ARTIST_TEXT = 74.0` em `…/library.rs:17`, mesma altura que a nossa).
- Mudança proposta: `crates/app/src/shell/pages/cards.rs:616-651` —
  `collection_grid` ganha variante/largura para artistas (colunas pela largura
  disponível ou card menor redondo, ex. 160–180 px), mantendo
  `library::artist_view`; `artist_card` (`collection.rs:888-903`) ajusta
  `text_height` ao novo diâmetro.
- Teste que prova: teste de UI/janela — `collection_artists_grid_uses_round_compact_cards`
  (largura X → N colunas, covers redondas, nome centralizado).
- Tamanho: M · Arquivos tocados: `crates/app/src/shell/pages/cards.rs`, `crates/app/src/shell/pages/collection.rs`
- Dúvida para o autor: diâmetro-alvo dos perfis (ex. 160 px) e nº mínimo de
  colunas? Recomendação: seguir o TidalFast (mín. 212 px → deriva N colunas).

### E5 — Implementar o "Salvar para mais tarde"
- Pedido do autor: "Implementar o Salvar para mais tarde." (TIDAL tem 'Save for Later'? ver TidalFast e crates/tidal; endpoint?)
- Estado atual: JÁ IMPLEMENTADO no núcleo, com lacuna só em vídeos. Endpoint no
  `crates/tidal`: `userCollectionSaveForLaters/me/relationships/items`
  (GET/POST/DELETE, `type` = albums/tracks/artists/playlists/videos) em
  `crates/tidal/src/save_later.rs:1-130` (`SaveKind` com `Video` em
  `…/save_later.rs:25-31`, `save_later_page` em `…:100-109`, `set_save_later`
  em `…:111-131`). Entidade otimista `SaveLater::toggle/refresh` em
  `crates/app/src/save_later.rs:1-90`. Página com abas
  All/Albums/Tracks/Artists/Playlists em
  `crates/app/src/shell/pages/save_later.rs:40-84` — vídeos EXCLUÍDOS de
  propósito (`shows()` filtra `Video` em `…/save_later.rs:78-84`, "aba de vídeos
  fica para a F8" em `…/save_later.rs:5-6`). Entrada no flyout da Coleção
  (`save-for-later` → `Route::SaveForLater` em
  `crates/app/src/shell/sidebar.rs:926-942`).
- Causa raiz / lacuna: o pedido está 90% atendido; falta (a) aba/tab de vídeos
  na página e (b) divulgar o recurso (só aparece no flyout-hover da Coleção).
- Referência: TidalFast usa o MESMO endpoint (`save_later_url` em
  `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/api/tidal/save_later.rs:53-62`,
  `save_later`/`set_save_later` em `…:61-84`, detalhe por `SaveKind::Video =>
  self.video()` em `…:79`). TIDAL tem o recurso ("Save for Later"), sim.
- Mudança proposta: `crates/app/src/shell/pages/save_later.rs:40-84,216-222` —
  incluir `SaveKind::Video` (nova aba Videos, `Route::Video` já existe);
  card/detalhe de vídeo via `TidalApi::video`. Nada a criar em `crates/tidal`.
- Teste que prova: `save_later` (entidade) + página — `save_for_later_shows_videos_tab`
  (lista com `(SaveKind::Video, id)`, afirma card; toggle guarda/tira).
- Tamanho: P (só aba de vídeos; núcleo pronto) · Arquivos tocados: `crates/app/src/shell/pages/save_later.rs`, testes da página
- Dúvida para o autor: "Mix não tem Save for Later" (`crates/tidal/src/save_later.rs:10-11`) —
  manter mixes fora? Recomendação: sim, endpoint não suporta.

### E6 — Músicas curtidas = Coleção > Músicas (sem duplicar)
- Pedido do autor: "Músicas curtidas pode ser a mesma (não dois componentes separados) que o Coleção > Músicas."
- Estado atual: DOIS `TrackTable` sobre a MESMA rota/dado. `CollectionView`
  cria `tracks` sem filtro/ordenação
  (`crates/app/src/shell/pages/collection.rs:324-339`,
  `TableSource::Route(Route::LikedSongs)`, prefixo `"collection-tracks"`) e
  `LikedSongsView` cria OUTRO `table` COM filtro+ordenação
  (`crates/app/src/shell/pages/collection.rs:981-1000`, prefixo `"liked"`).
  O dado é um só: `PageData::LikedSongs(LikedSongsData)` em
  `crates/app/src/pages/store.rs:122,241`, carregado em `…/store.rs:1327-1366`.
  Os estados (Loading/Failed/Ready) são lidos do mesmo `Pages`
  (`collection.rs:674` vs `collection.rs:1046`).
- Causa raiz / lacuna: cada view instanciou sua tabela; além do desperdício,
  divergem (filtro só em Curtidas — ver E2) e têm `header_end`/sticky próprios
  (`collection.rs:965-1035`).
- Referência: TidalFast tem UMA página (`Page::LikedSongs`, encode/decode
  `"liked"` em `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast/src/model.rs:175,212`),
  listada no submenu como `"Tracks"` (`sidebar.rs:1993`); sem duplicação.
- Mudança proposta: injetar UMA entidade `TrackTable`
  (`TableSource::Route(Route::LikedSongs)`, `enable_filter(FILTER_TRACKS)` +
  `enable_sorting`) na shell e passá-la às duas views
  (`CollectionView::new` em `collection.rs:315-382` e `LikedSongsView::new` em
  `collection.rs:974-1010` passam a receber o `Entity<TrackTable>`); remover a
  construção duplicada. Prefixo/test-ids unificados.
- Teste que prova: `sidebar/tests.rs` —
  `liked_songs_and_collection_tracks_share_one_table` (mesma entidade; filtro
  digitado num lado reflete no outro; uma linha de ação Play/Shuffle).
- Tamanho: M · Arquivos tocados: `crates/app/src/shell/pages/collection.rs`, `crates/app/src/shell/mod.rs` (ou onde as views são montadas), `crates/app/src/shell/sidebar/tests.rs`
- Dúvida para o autor: manter títulos diferentes ("Liked Songs" vs "Músicas")
  com corpo idêntico? Recomendação: sim, só o cabeçalho difere.

### E7 — Filtro "Offline" em cada coleção
- Pedido do autor: "Nas coleções, em cada uma adicionar um filtro para ver os Offline (pensar com UX)."
- Estado atual: NÃO EXISTE filtro offline por seção. O "offline" hoje é estado
  de PÁGINA INTEIRA (vazio com "go online"):
  `offline_blank` em `crates/app/src/shell/pages/collection.rs:1281-1307`,
  usado em tracks (`…:679-680`), grids (`…:814-815`) e liked (`…:1052-1053`).
  Downloads existem (`DownloadStore` em `crates/library/src/downloads.rs:201`,
  `save_kept_collection` em `crates/library/src/queue.rs:335`), mas nenhuma
  seção da Coleção filtra por "baixado".
- Causa raiz / lacuna: falta o predicado "está baixado?" por tipo + o controle
  de UX por seção. O helper genérico `offline_view` (filtro por predicado) está
  só no patch salvage, não na árvore.
- Referência: TidalFast tem página `Downloaded` própria (última em
  `collection_items`, `sidebar.rs:2005-2010`) e marca `is_kept`/coleções
  (`ui/collection.rs:1493-1539`), mas não tem toggle "Offline" por seção da
  coleção — UX a definir aqui. Talune não se aplica (player local).
- Mudança proposta: por seção (Mixes/Playlists/Albums/Músicas/Videos/Profiles):
  chip/toggle "Offline" ao lado do filtro que aplica `library::offline_view`
  (predicado via `DownloadStore`: faixa baixada / álbum com faixas baixadas /
  playlist espelhada). Assinatura: `library::offline_view<'a, T>(items: &'a [T],
  downloaded: impl Fn(&T) -> bool) -> Vec<&'a T>` (+ `track_view`/`video_view`
  do patch para compor filtro texto × offline). Estado do toggle por seção na
  view (não persistido) ou em `LibraryPrefs` se o autor quiser persistir.
- Teste que prova: `library::offline_view_keeps_only_downloaded_items`
  (unit) + UI `collection_offline_chip_filters_each_section` (marca 1 item
  baixado, liga chip, afirma só ele visível; desliga, volta tudo).
- Tamanho: M · Arquivos tocados: `crates/app/src/library.rs`, `crates/app/src/shell/pages/collection.rs`, `crates/app/src/shell/sidebar/tests.rs`
- Dúvida para o autor: o chip filtra (esconde o resto) ou só sinaliza com selo
  "Offline"? Recomendação: filtrar (pedido literal), com contagem "N offline".

### C10 — Configurações "bagunçadas": copiar as do TidalFast
- Pedido do autor: "Achei as configurações meio bagunçadas, copia a do TidalFast."
- Estado atual (nossa estrutura — `crates/app/src/shell/pages/settings/mod.rs`):
  5 abas iguais às do TidalFast (`SettingsTab::ALL` em `mod.rs:77-83`, títulos
  em `mod.rs:95-103`). Ordem das seções por aba (`sections_of`,
  `mod.rs:289-330`): General → appearance, language, window, advanced;
  Playback → audio, video, playback; Downloads → downloads, storage; Account →
  account; About → about, updates. Busca cruza abas via `section_rows` +
  `section_matches` (`mod.rs:387-571`).
- Referência (estrutura do TidalFast — `labs/TidalFast/src/ui/settings.rs`):
  mesmas 5 abas, mesma ordem (`SettingsTab` em `settings.rs:221-230`, tabs em
  `settings.rs:286-290`, "TIDAL's General, Account and About, with playback
  and download settings on tabs of their own" em `settings.rs:217-219`,
  coluna 816 em `settings.rs:216`). Ordem de render por aba (por `if …_tab`):
  Account → account (`settings.rs:406-433`); Playback → audio quality
  (`settings.rs:494-554`), video quality (`settings.rs:556-598`), playback on
  this computer (`settings.rs:672-824`, contém Allow explicit em
  `settings.rs:608-660` + Blocked em `settings.rs:821-830`), equalizer
  (`settings.rs:1511-1530`); General → appearance (`settings.rs:921-1140`,
  contém Theme/Colour-from-art/titlebar/covers/metadata/Hide-Uploads/collection-in-sidebar
  + language/zoom em `…:856-900`), window and tray (`settings.rs:1189-1240`),
  plugins TidaLuna (`settings.rs:1255-1280`), proxy+advanced
  (`settings.rs:1285-1470`); Downloads → downloads (`settings.rs:1565-1678`),
  storage (`settings.rs:1713-1840`); About → about (`settings.rs:1848-1900`),
  updates (`settings.rs:1945-2010`).
- Causa raiz / lacuna (mapeamento):

  | Nossa seção (aba) | Seção TidalFast (aba) | Diferença |
  |---|---|---|
  | audio — device/saída (Playback, 1ª) | audio quality (Playback, 1ª) | Mesma posição, conteúdo difere: nossa qualidade está na 3ª seção |
  | video (Playback, 2ª) | video quality (Playback, 2ª) | OK, mesma posição |
  | playback — quality+explicit+… (Playback, 3ª) | playback on this computer (Playback, 3ª) + blocked + equalizer | Conteúdo ≈ igual, mas qualidade/explícito enterrados na 3ª seção; equalizador aqui é rota separada |
  | appearance+language (General) | appearance incl. language/zoom (General) | Nossa language separada; TidalFast embute |
  | window (General, 3ª) | window and tray (General, 2ª) | OK |
  | advanced+proxy+client-ids (General, 4ª) | advanced+proxy+TIDAL client (General, 4ª) | OK, mesma posição |
  | downloads/storage (Downloads) | downloads/storage (Downloads) | OK |
  | account (Account) | account c/ avatar+plano (Account) | OK |
  | about+updates (About) | about+updates (About) | OK |
- Mudança proposta: sem reescrever conteúdo, reordenar `sections_of`
  (`mod.rs:289-330`) para a ordem do TidalFast dentro de cada aba e quebrar a
  seção `playback` gigante: Playback → quality (extrair `quality()` de
  `playback.rs` para seção própria "Audio quality" em 1º), video (2ª),
  playback-on-this-computer (3ª, com explicit/AI/autoplay/…, igual ao TidalFast),
  blocked/equalizer links; General → appearance (com language/zoom dentro, como
  o TidalFast) → window → advanced (proxy+client-ids dentro). Manter
  `section_rows` (`mod.rs:387-548`) sincronizado para a busca não regredir.
- Teste que prova: `settings/tests.rs:99 settings_sections_follow_tidalfast`
  (ordem por aba) + `settings/tests.rs:1114 downloads_and_about…` — estender
  com `playback_quality_is_first_section`.
- Tamanho: M · Arquivos tocados: `crates/app/src/shell/pages/settings/mod.rs`, `crates/app/src/shell/pages/settings/playback.rs`, `crates/app/src/shell/pages/settings/appearance.rs`, `crates/app/src/shell/pages/settings/language.rs` (fundir), `crates/app/src/shell/pages/settings/tests.rs`
- Dúvida para o autor: fundir Language dentro de Appearance (como TidalFast) ou
  manter seção própria? Recomendação: fundir — menos abas internas, igual ao
  TidalFast.

### B7 — "Modo explícito" só aparece na busca
- Pedido do autor: "Achei pesquisando mas nas configurações não achei o modo explícito para ativar reprodução." (provável: conteúdo explícito)
- Estado atual: o toggle EXISTE e está numa seção real, não só na busca. É
  `settings-explicit` em `crates/app/src/shell/pages/settings/playback.rs:272-291`
  ("Allow explicit content", ajuda em `crates/app/src/messages.rs:119-120`),
  dentro de `SettingsView::playback()` (`playback.rs:248-389`), seção
  `"playback"` (`PLAYBACK_COMPUTER`) da aba Playback
  (`mod.rs:311-319`), indexado para busca em
  (`mod.rs:438-465` inclui `ALLOW_EXPLICIT`/`ALLOW_EXPLICIT_HELP`). Modelo:
  `allow_explicit`/`allow_ai` default `true` em
  `crates/app/src/settings.rs:113-121`, aplicados via `ContentFilter` em
  `playback.rs:250,280-288`. Teste cobre ligar/desligar + persistência
  (`settings/tests.rs:337-349`) e busca com/sem acento (`…/tests.rs:667-734`).
- Causa raiz / lacuna: é DESCUBERTA, não ausência. Hipóteses, em ordem: (1) a
  aba padrão é General e o toggle mora na aba Playback, 3ª seção ("playback",
  depois de audio e video) — exige trocar de aba E rolar; (2) o nome da seção
  ("Playback on this computer") não sugere "conteúdo explícito"; (3) a busca
  (`fold_search`/`section_matches`, `mod.rs:552-601`) mostra a linha fora da
  aba, então parece que ela "só existe na busca". TidalFast tem o mesmo
  endereço (seção "Playback on this computer", `allow_explicit` em
  `labs/TidalFast/src/ui/settings.rs:600-660`, aba Playback), então copiar o
  TidalFast (C10) sozinho NÃO resolve — lá também é 3ª seção.
- Referência: TidalFast `allow_explicit` + ajuda "When on, music labeled with
  the E badge will be playable…" (`settings.rs:608-661`); ajuda nossa equivalente
  em `messages.rs:120`.
- Mudança proposta: (a) quebrar a seção `playback` (C10) trazendo qualidade +
  Allow explicit/AI para o topo da aba Playback (ou seção própria "Content");
  (b) checar deep-link/âncora da aba Playback (`open_on` no TidalFast em
  `settings.rs:232-234`; nosso `set_tab`) para a quality-pill e buscas caírem
  na seção certa; (c) opcional: duplicar o toggle também como linha "Blocked"
  (já existe botão `settings-open-blocked` em `playback.rs:378-387`).
- Teste que prova: `settings/tests.rs` —
  `explicit_toggle_visible_on_playback_tab_without_search` (abre aba Playback
  sem buscar, afirma `settings-explicit` visível acima da dobra/na 1ª seção).
- Tamanho: P (se dentro do C10; sozinho, mover 2 linhas de seção) · Arquivos tocados: `crates/app/src/shell/pages/settings/playback.rs`, `crates/app/src/shell/pages/settings/mod.rs`, `crates/app/src/shell/pages/settings/tests.rs`
- Dúvida para o autor: aceitar seção própria "Conteúdo" (Explicit+AI+Blocked)
  no topo do Playback, divergindo do TidalFast? Recomendação: sim — resolve a
  descoberta sem quebrar a paridade das demais seções.

## Patches salvage (não revisados) — aproveitáveis?
- `muse-prev-313bda780291.patch` (273 linhas): lógica pura APROVEITÁVEL —
  `library::track_view` (filtro título/artista/álbum), `library::video_view`
  (filtro+ordenação), `library::offline_view` (predicado genérico) e
  `playlist_backdrop_cover` + testes em `crates/app/src/library/tests.rs`.
  Não faz o wiring de UI (o próprio plano do patch lista como "pendências de
  merge": E2/E3/E4/E6/E7 em `collection.rs`/`cards.rs`/`playlist.rs`/`top_bar.rs`
  e vídeos em `save_later.rs`). Recomendação: aplicar a parte
  `crates/app/src/library*.rs` + `crates/library`, refazer a UI por este R4.
  O hunk em `crates/library/src/recent_searches.rs` (teste de capa) pertence a
  outro domínio — separar.
- `muse-prev-74c04df8b951.patch` (504 linhas): APROVEITAR COM CORTE. Bom:
  `AudioQuality::ALL`/`label()`/`settings_key()` em `crates/model/src/quality.rs`
  + âncoras `SETTINGS_QUALITY_SECTION/ANCHOR` e setters isolados
  (`set_allow_explicit`/`set_allow_ai`) em `crates/app/src/settings.rs`.
  Ruim: reordenação gigante só com comentários de grupo ("Conta e rede → …")
  sem mudar a ordem de render (que mora em `settings/mod.rs:sections_of`, não
  em `settings.rs`) — churn sem efeito visual + risco serde. Recomendação:
  cherry-pick `quality.rs` + setters/âncoras, descartar o reordenamento de
  campos; a ordem real se resolve no C10 acima.

## Mapa de arquivos
- `crates/app/src/shell/sidebar.rs`: E1 (âncora sem navegação + rail), E5 (flyout save-for-later)
- `crates/app/src/shell/sidebar/tests.rs`: E1, E2, E3, E6, E7 (testes de clique/seção/filtro/tabela única)
- `crates/app/src/shell/pages/collection.rs`: E1 (`show_section`), E2 (filtro Tracks + rótulo), E3 (grid vídeos + `fetch_grids`), E4 (`artist_card`), E6 (tabela única), E7 (chip offline)
- `crates/app/src/shell/pages/cards.rs`: E3 (card 16:9 vídeo), E4 (grid responsivo / variante redonda)
- `crates/app/src/messages.rs` + `crates/app/src/i18n/*.json`: E2 (TRACKS_TITLE → Songs/Músicas), E7 (rótulo Offline)
- `crates/app/src/library.rs`: E2/E3/E7 (`track_view`, `video_view`, `offline_view`), E4 (`artist_view` mantida)
- `crates/app/src/library/tests.rs`: E2, E3, E7 (units dos views)
- `crates/tidal/src/collection.rs` (+ fixture `favorite_videos`): E3 (endpoint `favorite_videos`)
- `crates/app/src/pages/store.rs`: E6 (fonte única `LikedSongsData`; sem mudança esperada, só leitura)
- `crates/app/src/shell/mod.rs` (montagem das views): E6 (injetar tabela única)
- `crates/app/src/shell/pages/save_later.rs`: E5 (aba Videos), E3 (dúvida `Route::Video`)
- `crates/app/src/save_later.rs`: E5 (sem mudança esperada; entidade pronta)
- `crates/library/src/downloads.rs` + `crates/library/src/queue.rs`: E7 (predicado "baixado")
- `crates/app/src/shell/pages/settings/mod.rs`: C10 (ordem das seções), B7 (âncora/seção de conteúdo)
- `crates/app/src/shell/pages/settings/playback.rs`: C10 (quebrar seção), B7 (explicit no topo)
- `crates/app/src/shell/pages/settings/appearance.rs` + `language.rs`: C10 (fundir language)
- `crates/app/src/shell/pages/settings/tests.rs`: C10, B7
- `crates/app/src/settings.rs`: B7/C10 via patch-74 (só setters + âncoras; SEM reorder)
- `crates/model/src/quality.rs`: C10 via patch-74 (`ALL`/`label`/`settings_key`)
- Sem conflito entre si: E1×E5 (sidebar), E2×E6 (mesma tabela — FAZER JUNTOS no mesmo agente), E3×E5 (vídeo: endpoint × aba save-later — mesmo agente ideal), C10×B7 (settings — mesmo agente).
