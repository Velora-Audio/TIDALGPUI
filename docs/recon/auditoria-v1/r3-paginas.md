# Recon — Páginas (r3-paginas, auditoria v1)

Domínio: `crates/app/src/shell/pages/*`, `crates/app/src/pages/*`, mais `crates/app/src/feed.rs`,
`crates/app/src/shell/top_bar.rs` (D10) e `crates/app/src/shell/track_menu.rs` (ponto C7 de D5).

## D1 — Abas da Home: Para você / Seleções dos Editores / Uploads

- Pedido do autor: "Home não tem abas 'Para você' (a atual), 'Seleções dos Editores', 'Uploads'."
- Estado atual: `home.rs` tem só 2 abas condicionais — `HomeTab::{ForYou, StaffPicks}`
  (`crates/app/src/shell/pages/home.rs:87`), `tab_bar` (`home.rs:424`), `select_tab` (`home.rs:334`),
  mostradas só quando há sinal editorial (`has_editorial` em `home.rs:660`, `is_editorial` em `home.rs:680`).
  Não existe aba Uploads. `Route::Uploads` (`crates/app/src/router.rs:95`) é outra coisa:
  a fila de envio (`crates/app/src/shell/pages/uploads.rs:1`), não um feed.
- Causa raiz / lacuna: o cliente `crates/tidal` só conhece o feed `static` + fallback v1
  (`crates/tidal/src/pages.rs:26`, `home_feed_v2` em `pages.rs:40` com `"home/feed/static"` em `pages.rs:53`,
  `home_page_v1` com `"pages/home"` em `pages.rs:64`). Não há equivalente a `home_tab(feed)`.
- Referência: TidalFast tem 3 abas fixas `TABS = [None, Some("editorial"), Some("uploads")]`
  (`labs/TidalFast/src/ui/home_feeds.rs:22`), rótulos em `label` (`home_feeds.rs:50-56`),
  leitura via `home_tab(feed)` (`labs/TidalFast/src/api/tidal/mod.rs:2922`) sobre
  `home_v2(feed)` (`mod.rs:2927`, `home/feed/{feed}` em `mod.rs:2933`, até 4 páginas `HOME_FEED_PAGES`
  em `mod.rs:72`), com `ensure` por feed (`home_feeds.rs:60`) e estado em `home_tabs`
  (`labs/TidalFast/src/app.rs:480`). Ou seja: Para você = `home/feed/static`,
  Seleções = `home/feed/editorial`, Uploads = `home/feed/uploads`.
- Mudança proposta: `crates/tidal/src/pages.rs`: novo `pub async fn home_tab(&self, feed: &str)`
  (generalizar `home_feed_v2` com parâmetro, como o TidalFast fez em `home_v2`). `home.rs`:
  `HomeTab::{ForYou, StaffPicks, Uploads}`, barra sempre visível (TidalFast só esconde Uploads
  via `hide_uploads`, `home_feeds.rs:24-28`; já temos `HIDE_UPLOADS` em `messages.rs:170`),
  `feed()` filtra shelves por aba; `Uploads` lê `home_tab("uploads")` (não `Route::Uploads`).
- Teste que prova: `crates/tidal/src/pages.rs` (novo `home_tab_maps_editorial_and_uploads`,
  ao lado de `home_v2_maps_shelves` em `pages.rs:136`): servidor fake com
  `/v2/home/feed/editorial` e `/v2/home/feed/uploads`, afirma shelves mapeadas de cada feed;
  mais teste de UI em `home.rs`: `home_tabs_switch_feeds` (trocar de aba troca as shelves).
- Tamanho: G   ·   Arquivos tocados: `crates/tidal/src/pages.rs`, `crates/app/src/shell/pages/home.rs`,
  `crates/app/src/pages/store.rs` (guardar shelves por aba), `crates/app/src/messages.rs` + `.po`
  (rótulo Uploads na Home, se faltar)
- Dúvida para o autor: o patch salvaged removeu as abas em vez de completar (ver §patch).
  Confirmar direção: implementar as 3 abas como no TIDAL/TidalFast (recomendado) em vez de feed único?

## D2 — Fundo com a capa do disco: sobre a capa, não acima (center center)

- Pedido do autor: "Fundo com a capa do disco é sobre a capa do disco e não acima
  (posição da imagem de capa center center)."
- Estado atual: `album.rs:479-486` empilha `backdrop` como irmão anterior do corpo no `v_flex`
  (`.children(backdrop).child(corpo)`): o fundo ocupa 450 px de layout ACIMA do herói e empurra
  a página para baixo, em vez de ficar atrás do herói. O recorte centrado já existe:
  `ObjectFit::Cover` em `cover_backdrop.rs:130` e `:135` ("center center"), altura
  `BACKDROP_HEIGHT = 450.0` (`cover_backdrop.rs:27`), com véu + degradê (`cover_backdrop.rs:140-150`).
- Causa raiz / lacuna: falta o empilhamento (contêiner relativo + fundo absoluto no topo +
  conteúdo relativo por cima). `playlist.rs:414-421` tem o mesmo defeito (fundo como filho
  da coluna), fora do pedido mas mesmo reparo — ver D9.
- Referência: n/a (detalhe de layout GPUI; `ObjectFit::Cover` = recorte centrado já é o
  "center center" pedido).
- Mudança proposta: `cover_backdrop.rs`: novo `pub fn over_backdrop(backdrop: Option<AnyElement>,
  content: AnyElement) -> AnyElement` (relativo + fundo `absolute().top_0()` + conteúdo relativo).
  `album.rs:479-486`: embrulhar `(backdrop, body)` com `over_backdrop`. `playlist.rs:414-421`: idem.
- Teste que prova: `cover_backdrop.rs` (novo `content_renders_over_backdrop`): monta `over_backdrop`
  com fundo + corpo, afirma ids `cover-backdrop` e corpo presentes e que o corpo é irmão posterior
  dentro do contêiner relativo; manter `backdrop_covers_the_top_with_450px_in_dark`
  (`cover_backdrop.rs:209`).
- Tamanho: P   ·   Arquivos tocados: `crates/app/src/shell/pages/cover_backdrop.rs`,
  `crates/app/src/shell/pages/album.rs` (+ `playlist.rs` se incluir o mesmo reparo)
- Dúvida para o autor: nenhuma.

## D3 — Imagem do artista não exibe na tela do álbum

- Pedido do autor: "Imagem do artista não exibindo na tela do álbum."
- Estado atual: `album.rs:265-269` tira o avatar só de `album.artists.first().picture`
  (`map(|picture| picture.url(80, 80))`); `hero.rs:309-333` (`byline_element`) só desenha a foto
  se `hero.avatar: Some` — com `None`, some sem placeholder. Sem fallback.
- Causa raiz / lacuna: quando o `v1/albums/{id}` (`crates/tidal/src/catalog.rs:34-39`) não traz
  `picture` no artista (o DTO lê quando vem — `dto/catalog.rs:52-57`, teste em `catalog.rs:810` —,
  mas a API omite em vários discos), o avatar fica `None` e nada renderiza. O app não tem
  loja de artistas conhecidos (grep por `known_artist` em `crates/app/src` vazio).
  Causa secundária de render: `hero.rs:194-209` (`cover_element`) e `hero.rs:309-333` usam
  `img().w_full().h_full()` sem `object_fit(Cover)` nem `overflow_hidden`/raio no contêiner,
  então mesmo com URL a foto pode sair distorcida/vazada.
- Referência: TidalFast `album_avatar` (`labs/TidalFast/src/ui/collection.rs:4176-4189`):
  usa a `picture` do primeiro artista E cai para `app.known_artist(id)` → `pick_image`
  ("an artist the app has read elsewhere stands in for an album held from before that");
  sem nada, `Avatar::Placeholder` (nunca some).
- Mudança proposta: `crates/app/src/pages/store.rs` (`load_page`, `Route::Album` em `store.rs:1187-1197`):
  se `album.artists` vier sem `picture`, completar com `api.artist(id)` (o cliente já tem
  `pages/artist`, `catalog.rs:1528`) ou criar loja `known_artists` mínima; `album.rs:265-269`
  usa o completo. `hero.rs`: `object_fit(ObjectFit::Cover)` no `img` + `overflow_hidden` +
  raio no contêiner da capa e do avatar (hunks do patch, ver §patch).
- Teste que prova: `album.rs`/`store.rs` (novo `album_byline_falls_back_to_artist_picture`):
  fixture de álbum sem `picture` + `artist` com `picture` → `Hero.avatar` é `Some`;
  `hero.rs` (novo `byline_avatar_is_cropped_circle`): avatar presente mede `HERO_AVATAR`
  (`hero.rs:44`) e é redondo (ao lado de `hero_avatar_is_font_plus_12`, `hero.rs:478`).
- Tamanho: M   ·   Arquivos tocados: `crates/app/src/pages/store.rs`,
  `crates/app/src/shell/pages/album.rs`, `crates/app/src/shell/pages/hero.rs`,
  `crates/tidal/src/catalog.rs` (só se faltar `artist()`)
- Dúvida para o autor: confirmar com resposta real se `v1/albums/{id}` omite `picture`
  nos discos afetados. Recomendo o fallback de qualquer forma (custo baixo, igual ao TidalFast).

## D4 — Créditos: 3 cards por linha, padding dos adicionais, aba Info → Informação

- Pedido do autor: "Créditos 3 cards por linha (max)." + "Tela de créditos na listagem de
  adicionais tem um padding ao lado do nome e crédito." + aba "Info" trocar para "Informação".
- Estado atual:
  (a) `album_credits.rs:383-386`: `columns = ((width + GAP) / (MIN + GAP)).floor().max(1)`,
  sem teto — em 1500 px (`PAGE_CAP`, `album_credits.rs:41`) dá 4 colunas. `CREDIT_CARD_MIN = 350.0`
  (`:46`), `CREDIT_CARD_GAP = 24.0` (`:48`).
  (b) A "listagem de adicionais" é `credit_roles` na aba Info (`album_credits.rs:694-711`,
  título `ALBUM_ADDITIONAL_CREDITS` em `:703`); o corpo usa o mesmo recuo dos cards
  (`pl(CREDIT_BODY_LEFT=57)` / `pr(CREDIT_BODY_RIGHT=24)` em `album_credits.rs:600-602`,
  consts em `:52-54`) — recuo que só faz sentido sob o número da faixa; na Info (sem números)
  vira padding estranho à esquerda do nome/papel.
  (c) Chave `ALBUM_INFO_TAB = "album.info-tab" => "Info"` (`messages.rs:534`);
  `en.po:2505-2507` e `pt-BR.po:2507-2509` com `msgstr "Info"`.
- Causa raiz / lacuna: sem `.min(3)`; `credit_roles` sem variante sem-recuo; tradução pt-BR
  igual ao inglês.
- Referência: n/a (regra visual do autor; TidalFast `role_label` de camelCase existe e o nosso
  `role_label` em `album_credits.rs:567-577` já replica).
- Mudança proposta: `album_credits.rs`: `let columns = (...).floor().max(1).min(CREDIT_MAX_COLUMNS)`
  (nova `pub const CREDIT_MAX_COLUMNS: usize = 3`); `credit_roles(..., indent: bool)` ou variante
  sem `pl/pr` usada na Info (`:694-711`); rótulo do papel em maiúsculas 11 px/600
  (`with_text_style` em `:611`, aplicar `to_uppercase()` no `role_label`). `pt-BR.po:2509`:
  `msgstr "Informação"` (en mantém "Info").
- Teste que prova: `album_credits.rs` (novo `credit_columns_capped_at_three`: largura 1500 →
  3 colunas, card width esperado); (novo `info_additional_credits_have_no_indent`: Info sem
  `pl(57)`); (novo `role_label_is_uppercase`).
- Tamanho: P   ·   Arquivos tocados: `crates/app/src/shell/pages/album_credits.rs`,
  `crates/app/assets/i18n/pt-BR.po`
- Dúvida para o autor: o "padding ao lado do nome e crédito" é o recuo esquerdo de 57 px
  na Info (diagnóstico acima)? Se for outro padding (ex. entre nome e papel), apontar o print.

## D5 — Artista: ícones, setas do carrossel, ponto do copiar (modal é C7)

- Pedido do autor: "ícones diferentes de como devem ser — ícones centralizados e pequenos sem
  formato redondo com semitransparência"; "carrosséis mostrar as duas setas < > só que disabled
  quando não der"; "copiar abrir um leve modal com texto (Compartilhe com quem quiser...)".
- Estado atual:
  (a) `header.rs:70` `ROUND_BUTTON = 48.0`; `round_button` (`header.rs:104-110`) 48×48
  `rounded_full`, sem fundo; usado em `artist.rs:239` (play, ícone 20), `:271` (follow),
  `:275` (share, ícone 20), `:295` (more). Centralizado sim, mas grande e redondo, sem véu.
  (b) `cards.rs:1215-1227` (`shelf`): setas só montadas `if overflow && visible`;
  `paged_row` (`cards.rs:1737-1741`) idem; `explore.rs:195-203` (`pill_module`) e `explore::arrow`
  (`explore.rs:233`) idem — seta some em vez de desabilitar. Não há `disabled` em seta alguma.
  (B
...[truncated 9113 chars]