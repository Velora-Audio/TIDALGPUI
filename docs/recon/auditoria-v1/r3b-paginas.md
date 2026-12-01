# R3B — Páginas (D5–D10)

### D5 — Botões do artista + setas dos carrosséis sempre visíveis (disabled)
- Pedido do autor: "ícones diferentes de como devem ser — ícones centralizados e pequenos sem formato redondo com semitransparência"; "carrosséis mostrar as duas setas < > só que disabled quando não der"; onde a página do artista chama copiar/compartilhar.
- Estado atual: `crates/app/src/shell/pages/header.rs:70` `ROUND_BUTTON: 48.0`; `round_button` em `crates/app/src/shell/pages/header.rs:104-114` é `ghost()` + `rounded_full()` 48×48 com ícone de 20 — redondo no contorno, mas `ghost` não tem fundo próprio (o próprio `captioned_button` documenta "sem fundo próprio" em `crates/app/src/shell/pages/header.rs:77-78`), logo sem a pastilha semitransparente. Usado em `crates/app/src/shell/pages/artist.rs:239` (play), `:271` (follow), `:275` (share), `:295` (more). Setas: `crates/app/src/shell/pages/cards.rs:1221-1225` só renderiza `if overflow && visible`; `crates/app/src/shell/pages/cards.rs:1735-1739` (`paged_row`) e `crates/app/src/shell/pages/explore.rs:193-202` (pills) só renderizam `if visible` — nunca `disabled`. Compartilhar: `crates/app/src/shell/pages/artist.rs:274-280` copia `share_link(&route)` (`crates/app/src/shell/pages/header.rs:332`) ao clipboard + `toast LINK_COPIED`; o Mais (`crates/app/src/shell/pages/artist.rs:286-315`) leva Aleatório + menu do item.
- Causa raiz / lacuna: o `ghost` do kit não pinta fundo; ninguém preencheu a pastilha. As setas somem em vez de desativar — não há `.disabled()` em nenhuma seta (`crates/app/src/shell/pages/explore.rs:261-277`).
- Referência: TidalFast não se aplica aqui (egui não tem o `ghost` do GPUI); o padrão pedido é pastilha circular semitransparente atrás do glifo.
- Mudança proposta: `header.rs:104` `round_button` ganha `.bg(tidal.surface_10)` (ou token semitransparente equivalente) mantendo `rounded_full`; `cards.rs:1221`, `cards.rs:1735`, `explore.rs:193` passam a renderizar sempre as duas setas com `.disabled(!visible)` (e no `shelf`, `.disabled(!overflow)` combinado).
- Teste que prova: `artist_header_share_copies_link` (`artist.rs`, clica `artist-share`, afirma clipboard + toast); `shelf_arrows_disabled_sem_overflow` (`cards.rs`, fileira estreita: `*-previous`/`*-next` existem e estão disabled).
- Tamanho: M   ·  Arquivos tocados: `shell/pages/header.rs`, `shell/pages/artist.rs`, `shell/pages/cards.rs`, `shell/pages/explore.rs`
- Dúvida para o autor: a pastilha deve usar `surface_10` cheio ou com opacidade (ex. 0.6)? Recomendo opacidade 0.6 para manter o "semitransparência" sobre o herói.

### D6 — Aba Sobre no artista (bio + "Os fãs também gostam")
- Pedido do autor: "Mover o Sobre artista para aba Sobre com 'Os fãs também gostam' com o carrossel."
- Estado atual: sem abas na página do artista (campos em `crates/app/src/shell/pages/artist.rs:126-131`: só `bio_expanded`/`about`, nenhum `tab`). A bio é inline na visão geral: `crates/app/src/shell/pages/artist.rs:402-406` chama `self.bio(...)`, que rende heading `ARTIST_ABOUT` + clamp + `artist-bio-more` em `crates/app/src/shell/pages/artist.rs:461-495`. "Os fãs também gostam" (`FANS_ALSO_LIKE`) é só mais um carrossel da visão geral: `ArtistSection::Related` em `crates/app/src/shell/pages/artist.rs:757-759`, dentro do loop de `artist_sections` em `crates/app/src/shell/pages/artist.rs:436-448`.
- Causa raiz / lacuna: ninguém separou visão geral de Sobre; bio e Related moram na mesma coluna.
- Referência: padrão de abas com sublinhado em `crates/app/src/shell/pages/album_credits.rs:68-77` (`CreditsTab`), `tabs()` em `:299-321` (gap 40, ids `album-credits-tab-*`) e `tab_button` em `:323-353` (borda inferior 2px `accent` quando ativa). Alternativa em pílula: `home.rs:424-445` (`home-tabs`, fundo `fill_30`) — serve para filtro, não para seção de página; preferir o padrão `album_credits`.
- Mudança proposta: em `artist.rs` criar `enum ArtistTab { Overview, About }` + campo `tab` (reseta em `set_artist`/troca de rota como `album_credits.rs:141`); `fn tabs()` com ids `artist-tab-overview`/`artist-tab-about`; `Overview` = herói + top tracks + `artist_sections` sem `Related`; `About` = bio sem clamp + carrossel Related via `cards::shelf_section_with_route` com prefixo `artist-about` (ids de rolagem distintos).
- Teste que prova: `artist_about_tab_hides_bio_from_overview` (`artist.rs`: abre artista, bio ausente; clica `artist-tab-about`, `artist-bio` completa + carrossel Related visível).
- Tamanho: M   ·  Arquivos tocados: `shell/pages/artist.rs`, `messages.rs` (2 chaves: `artist.overview`, `artist.about`)
- Dúvida para o autor: "Visão geral / Sobre" como rótulos das abas? Recomendo sim, seguindo `Credits`/`Info` do padrão.

### D7 — Feed semanal: esta semana / passada / este mês / antes
- Pedido do autor: "Feed com separação granular: 1. Esta semana 2. Semana passada 3. Este mês 4. Antes."
- Estado atual: `crates/app/src/feed.rs:430-441` `month_group(date, today)` devolve 3 grupos por mês-calendário (0 este mês, 1 mês passado, 2 mais antigo/sem data); teste em `:447-454`. O consumo está em `crates/app/src/shell/pages/feed.rs:110-126` (`feed-group-{group}` + `FEED_THIS_MONTH`/`FEED_LAST_MONTH`/`FEED_OLDER`, chaves em `crates/app/src/messages.rs:727-729`). O `today` vem do fuso do sistema (`feed.rs:103-106`, `TimeZone::system()`).
- Causa raiz / lacuna: granularidade mensal — lançamentos da semana passada e de 3 semanas atrás caem no mesmo balde.
- Referência: sem equivalente no TidalFast/Talune; regra de data a definir aqui. `jiff::civil::Date` já é dependência em uso (`crates/app/src/activity.rs:11`) e `Weekday::to_monday_one_offset()` dá segunda como início (ISO), sem depender de locale — o app não usa locale de calendário em nenhum lugar (só `TimeZone::system()`).
- Mudança proposta: `feed.rs:430` `month_group` → `feed_group(date, today) -> usize`: parse `YYYY-MM-DD` via `str::parse::<jiff::civil::Date>`; 0 = mesma semana ISO de `today` (segunda–domingo); 1 = semana ISO anterior (mesmo que caia no mês anterior); 2 = mesmo mês-calendário (fora das semanas 0/1); 3 = resto/sem data. `feed.rs:94-131`: `feed-group-{group}` passa a 4 grupos; `messages.rs:727-729`: remove `FEED_LAST_MONTH`, adiciona `FEED_THIS_WEEK` (`feed.this-week`) e `FEED_LAST_WEEK` (`feed.last-week`) — 2 chaves novas, `this-month`/`older` reaproveitadas.
- Teste que prova: `weeks_group_as_this_last_month_and_older` (`feed.rs`, mesma `today=2026-10-14/quarta`: `10-13`→0, `10-11/dom`→1, `10-05`→1, `10-01`→2, `09-30`→3, `""`→3, virada de mês `2026-10-01/qui` com `today=2026-11-02/seg`: `10-26`→1).
- Tamanho: P   ·  Arquivos tocados: `feed.rs`, `shell/pages/feed.rs`, `messages.rs`
- Dúvida para o autor: semana começando segunda (ISO) ok? Recomendo sim — dispensa locale e bate com o fuso do sistema já usado.

### D8 — Thumbs de vídeo em 16:9
- Pedido do autor: "Clipes/vídeos com aspect ratio igual do TidalFast."
- Estado atual: todo thumb de vídeo passa por `video_card` (`crates/app/src/shell/pages/cards.rs:782-791`) → `card_element` (`:907-956`) → `cover_image` (`:876-900`), que pinta `w(px(size))` + `h(px(size))` — quadrado. Os 3 lugares que desenham thumb de vídeo caem nesse funil: shelves (`describe`, `:816`, cobre artista/videos da Home), `crates/app/src/shell/pages/search.rs:324` e a grade "Ver tudo" (`crates/app/src/shell/pages/artist_section.rs:194`, que também termina em `card_element` via `cards_row_elements`). A tela do vídeo (`video.rs:273`, `video-header`) é player, não thumb — fora do escopo.
- Causa raiz / lacuna: `CardView` não tem noção de proporção (`:704-714`: só `round: bool`); um único `cover_image` quadrado serve foto e vídeo.
- Referência: TidalFast `src/ui/videos.rs:162`: `let thumb_height = (width * 9.0 / 16.0).round();` (grade 16:9, `videos.rs:1` documenta "grid of 16:9").
- Mudança proposta: `CardView` ganha `wide: bool` (só `video_card` põe `true`); `card_element` repassa a `cover_image`, que com `wide` rende `w(px(width))` + `h(px(width * 9.0 / 16.0))`. Um ponto só cobre shelves, busca e grade.
- Teste que prova: `video_card_renders_16_by_9` (`cards.rs`: `video_card` → `card_element` largura 320, afirma altura 180 no thumb).
- Tamanho: P   ·  Arquivos tocados: `shell/pages/cards.rs`
- Dúvida para o autor: nenhuma.

### D9 — Backdrop da playlist com blur + trocar imagem + sob a barra superior
- Pedido do autor: "Fundo das playlists: capa COM BLUR do primeiro disco da playlist (blur forte)." "Opção de mudar imagem da playlist." "Capa da playlist na rolagem pega barra de pesquisa, botões de janela e foto do usuário (menos sidebar)."
- Estado atual: `crates/app/src/shell/pages/playlist.rs:416-418` chama `cover_backdrop(cover, Blurred, None, cx)` — o `None` é permanente: nenhum código da playlist chama `prepare_blurred` (`crates/app/src/shell/pages/cover_backdrop.rs:82`), logo o ramo `Blurred` em `cover_backdrop.rs:126` nunca executa e cai no fallback de capa direta + véu (`:129-133`). A capa usada é a da playlist (`square_image.or(image)`, `playlist.rs:362` e sticky `:327-331`), nunca a do 1.º disco. "Trocar imagem" NÃO existe: `Request::Edit` (`crates/app/src/shell/dialogs.rs:258-266`) abre `form()` só com título+descrição (`dialogs.rs:304-316`); não há endpoint de upload de capa nos crates `tidal`/`model` (busca por `upload.*cover|playlist.*image` vazia). O backdrop (`cover-backdrop`, altura 450, `cover_backdrop.rs:27,143`) mora dentro da coluna da página, abaixo da barra — subir atrás da topbar depende do overlay do shell (item C3, outro agente).
- Causa raiz / lacuna: `BlurredCover` foi infra sem nenhum produtor na playlist; fonte da capa errada; edição sem imagem; sobreposição é do shell.
- Referência: `cover_backdrop.rs:1-9` documenta o fluxo (desfocar fora da UI via `prepare_blurred`, raio 50 a 320 px); `prepare_blurred` já testado (`:291-296`). TidalFast `playlist_cover.rs:71` preserva aspecto na capa de playlist (útil ao trocar imagem).
- Mudança proposta: (a) `playlist.rs`: ao carregar, `spawn_blocking` + `prepare_blurred(url, bytes)` da capa do 1.º item da tabela (fallback: capa da playlist) e guardar `Option<BlurredCover>` no view, passando a `cover_backdrop`; (b) `dialogs.rs` `form()`/`form_body` ganha campo de imagem (arquivo local → upload) + `tidal` crate ganha `PUT` de capa; (c) backdrop sob a topbar: depende de C3 — só reposicionar o `cover-backdrop` para trás da barra quando o overlay existir.
- Teste que prova: `playlist_blur_uses_first_track_cover` (`playlist.rs`: playlist com capa própria X + 1.ª faixa capa Y, afirma `BlurredCover.url == Y`); `edit_playlist_shows_image_field` (`dialogs.rs`, própria: campo de imagem existe).
- Tamanho: G   ·  Arquivos tocados: `shell/pages/playlist.rs`, `shell/pages/cover_backdrop.rs`, `shell/dialogs.rs`, `tidal` (novo endpoint), `messages.rs` (chaves do campo)
- Dúvida para o autor: trocar imagem vale para playlist alheia salva (só própria)? Recomendo só própria (`owns`, como o Editar em `playlist.rs:277`).

### D10 — Busca recente sem capa
- Pedido do autor: "Busca recente não mostra capa."
- Estado atual: `render_recents` (`crates/app/src/shell/top_bar.rs:502-591`) desenha cada linha só com `recent_icon(item.kind, tidal)` (`:562`, `:945-953`, ícone por tipo) e nunca lê `item.cover`. O dado existe de ponta a ponta: `RecentSearch.cover` (`crates/library/src/recent_searches.rs:25-31`), persistido na coluna `cover` do sqlite (`remember`/`recent`, `:59-98`) e preenchido para os 5 tipos em `recent_of` (`top_bar.rs:871-912`). As sugestões (campo preenchido) já mostram capa: `render_suggestion` (`:748-775`) usa `cover_image(&cover, HIT_COVER=48, round se artista, tidal)` com id `{id}-cover` — as recentes usam o mesmo `cover_image` importado (`:51`) mas só nas sugestões.
- Causa raiz / lacuna: a linha da recente foi desenhada com ícone de tipo e ninguém a migrou para capa quando o `cover` passou a ser persistido.
- Referência: não há (TidalFast é egui, sem esse dropdown); o padrão interno são as sugestões logo acima.
- Mudança proposta: `top_bar.rs:562` `render_recents` espelha `render_suggestion`: `div().id(format!("recent-{index}-cover")).child(cover_image(&item.cover, 32.0, item.kind == RecentKind::Artist, tidal))` (32 dentro da linha de 40, `SUGGESTION_ROW_HEIGHT`, `:70`; `cover_image` já pinta placeholder sem capa). `recent_icon` (`:945`) sai de uso ou vira fallback — preferir remover e apagar a função.
- Teste que prova: `recent_searches_show_cover` (`top_bar/tests.rs`: semeia recente com cover, abre dropdown vazio, afirma `recent-{i}-cover` existe; e sem cover, placeholder sem ícone de tipo).
- Tamanho: P   ·  Arquivos tocados: `shell/top_bar.rs` (+ `shell/top_bar/tests.rs`)
- Dúvida para o autor: nenhuma.

## Mapa de arquivos
- `shell/pages/header.rs` — D5 (pastilha em `round_button`).
- `shell/pages/artist.rs` — D5 (compartilhar), D6 (abas + mover bio/Related).
- `shell/pages/cards.rs` — D5 (setas `shelf`/`paged_row`), D8 (`wide` em `CardView`/`cover_image`).
- `shell/pages/explore.rs` — D5 (setas dos pills).
- `shell/pages/artist_section.rs` — D8 (grade, via `card_element`; sem edição direta).
- `shell/pages/search.rs` — D8 (via `video_card`; sem edição direta).
- `feed.rs` — D7 (`month_group` → `feed_group` + teste).
- `shell/pages/feed.rs` — D7 (4 grupos).
- `messages.rs` — D6 (2 chaves de aba), D7 (2 chaves de semana), D9 (chaves do campo de imagem).
- `shell/pages/playlist.rs` — D9 (blur da capa do 1.º disco).
- `shell/pages/cover_backdrop.rs` — D9 (receber `BlurredCover` real).
- `shell/dialogs.rs` — D9 (campo de imagem no `form`).
- `tidal` (crate) — D9 (endpoint de upload de capa; arquivo novo).
- `shell/top_bar.rs` — D10 (capa nas recentes; `recent_icon` sai).
- Conflitos entre agentes: D5 × D8 tocam `cards.rs` (linhas distantes: setas ~1215/1735 vs `CardView` ~704/`cover_image` ~876) — coordenar ou sequenciar; D6 × D9 não se tocam; D7 e D10 são isolados.
