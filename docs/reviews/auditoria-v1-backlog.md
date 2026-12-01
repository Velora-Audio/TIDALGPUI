# Auditoria v1 — backlog (itens fora da onda de correção)

Itens das revisões finais da branch `feat/auditoria-v1` que NÃO entraram na onda de correção F1–F5: paridade visual com a referência (medidas, espaçamentos), melhorias não pedidas, desempenho sem defeito funcional e dívidas locais. Origem: r1 (motor/API), r2 (núcleo do app), r3 (cromo do shell), r4 (páginas), r5 (docs/ledger), r6 (paridade de interface e texto). As linhas citadas são do HEAD b6691ec e deslocaram com a limpeza de comentários: o símbolo é a referência estável.

"Ref." = o cliente de referência usado na comparação de paridade (r6).

## Reprodução e motor

- **H.264: PTS de saída e decodificador por segmento** (r1) — `crates/engine/src/h264.rs` `Decoder::decode`, `crates/engine/src/video.rs` `HlsReader::load_next`. O quadro recebe o PTS da amostra de entrada (`uiInBsTimeStamp`/`uiOutYuvTimeStamp` sem uso) e o decodificador é recriado por segmento sem flush. Proposta: passar o PTS pela lib, um decodificador por carga e `DecodeFrameNoDelay(NULL, 0)` no fim do segmento.
- **YUV→RGB por pixel na thread que alimenta o som** (r1) — `h264.rs` conversão para RGB. Proposta: converter por linha com fatias validadas uma vez por plano, ou reduzir para o tamanho da vista antes.
- **Conversão do quadro na thread da UI** (r4) — `crates/app/src/shell/pages/video.rs` `frame_image` (8 MB alocados por quadro a 1080p, 25×/s). Proposta: converter (já em BGRA) na thread do decoder e mandar o `RenderImage` pronto pelo canal.
- **Dedupe de resolução sem o filtro de conteúdo na chave** (r5) — `crates/app/src/player.rs` `ResolveInflight`. Proposta: incluir o `ContentFilter` na chave `(id, qualidade)`.
- **`decode` exige `Read + Seek`** (r5) — `crates/engine/src/decode.rs` `decode`. MP4 com `moov` no fim e servidor sem `Content-Length` não acha o `moov`. Proposta: documentar no doc da função (fora do TIDAL real).
- **Cliente HTTP avulso para capas** (r1, r3, r5) — `reqwest::get` em `player_bar.rs` `PlayerBar::sync_blur`, `pages/playlist.rs` (preparo do borrado), `now_playing.rs` (backdrop e `maybe_load_cover_loop`). Ignora o proxy dos Ajustes, o modo offline, sem timeout nem teto de bytes, e duplica o download da capa. Proposta: usar o cliente HTTP da sessão ou o cache de imagens do GPUI.
- **Loop da capa animada cortado em 2 s e ~98 MB** (r3, r5) — `crates/app/src/shell/now_playing/video_cover.rs` `MAX_LOOP_FRAMES` (60 quadros a 30 fps). Proposta: decodificar em fluxo com um anel pequeno ou guardar em 320 px; reavaliar depois que o demux (F2.1) funcionar.
- **`_tasks` do now playing nunca podado** (r3) — `crates/app/src/shell/now_playing.rs` `_tasks`. O F2.3 tira as tasks do loop; o resto (~7 por faixa) continua. Proposta: `Option<Task>` por finalidade ou limpar as concluídas na troca de faixa.
- **Testes instáveis sem causa identificada** (r5) — `crates/app/src/player/tests.rs` `video_refusal_stops_old_audio` (laço de até 5 s) e a falha "não identificada" da Task 27. Proposta: prazos condicionais em vez de teto de relógio; capturar o log na próxima ocorrência.

## Início (Home)

- **"Ver tudo" só com transbordo** (r6) — `pages/cards.rs` (`overflow.then_some(view_all)`). Uma shelf com `more` e poucos cards perde o link. Proposta: mostrar sempre que `view_all.is_some()`.
- **Cards das shelves sem play no hover** (r6) — `pages/cards.rs` `card_element`. Os da Coleção têm. Proposta: reaproveitar o overlay `ContextPlay`.
- **Tipografia dos cards** (r6) — `pages/cards.rs` (vão 4, subtítulo 12/18; Ref.: 11 px abaixo da capa, subtítulo 14). Proposta: 11 px e 14.
- **Retrato de artista nas shelves** (r6) — `pages/cards.rs` `card_element` (`card.round`). Proposta: teto de 200 px e nome centralizado.
- **Atalhos** (r6) — `pages/home.rs` `shortcuts` (14/22 e 12/18, sem play nem clique direito). Proposta: 12/12, play no hover e `item_menu::on_right_click`.
- **6.º atalho e tile "Minhas músicas"** (r6) — `pages/home.rs` `library_tiles` (`take(5)` + tile fixo). Proposta: confirmar com o autor se o tile fica.
- **Selo de upload nos cards** (r6) — `pages/cards.rs` (`shelf.marks` ignorado). Proposta: levar `marks` ao `CardView`.
- **Grade compacta** (r6) — `pages/cards.rs` (coluna 260, vão 24, sem hover, artista 12; Ref.: 200/16, véu com play, 14). Proposta: alinhar as medidas.
- **Subtítulo das shelves editoriais** (r6) — `pages/cards.rs` + `model::Shelf` (sem campo `subtitle`). Proposta: ler `subtitle` do módulo e mostrar sob o título.

## Álbum e créditos

- **Foto do artista buscada em série** (r2, r4, r5) — `crates/app/src/pages/store.rs` `fetch_page` (`Route::Album`, `api.artist()` depois do `join!`). Soma 1 RTT, ou até 30 s sob 429, à carga de todo álbum sem `picture`. Proposta: aplicar a página com o placeholder e completar o avatar num pedido à parte (por geração), ou entrar no `join!`. Falta o teste negativo (não busca quando `picture` já vem).
- **Botão Baixar no cabeçalho do álbum** (r6) — `pages/album.rs` (só no "…"). Proposta: `header::download_button(CollectionKind::Album)` depois do Adicionar.
- **Créditos agrupados por papel** (r6) — `pages/album_credits.rs` (um nome por linha, ordem da API). Proposta: nomes na mesma linha, por vírgula e em ordem alfabética, com divisória de 1 px entre papéis.
- **Aba Informação** (r6) — `pages/album_credits.rs` (sem largura máxima, títulos 14 bold, resenha sem links e sem fonte). Proposta: 752 px, títulos 16 semibold, links e a linha "(Resenha de {fonte})".
- **Créditos sem o fundo do álbum** (r6) — `pages/album_credits.rs`. Proposta: `over_backdrop` e recuo de 28 px.
- **Abas dos créditos e do artista** (r6) — `pages/album_credits.rs`, `pages/artist.rs` (14 regular, aba aberta branca, vãos de 16). Proposta: medium 16, aba aberta na cor de destaque, respiro 32/20.
- **Espaçamentos do bloco do álbum** (r6) — `pages/album.rs` (32 e 16; Ref.: 48 e 48), `pages/hero.rs` (vão único de 8; Ref.: 10/24/15).
- **Foto da byline** (r6) — `pages/hero.rs` `HERO_AVATAR` (26; Ref.: 20).
- **Byline e metas apagadas** (r6) — `pages/hero.rs` (`text_20` ~55 %; Ref.: branco 80 %).
- **Empilhamento no estreito** (r6) — `pages/hero.rs` (o álbum empilha abaixo de 600 px; Ref.: só a playlist), `pages/album.rs`, `header.rs` (o estreito perde Aleatório e Adicionar).
- **Rodapé "N músicas"** (r6) — `pages/album.rs`. Linha que a referência não tem.
- **Vão das shelves do rodapé** (r6) — `pages/album.rs` (8; Ref.: 40 antes e depois).
- **Capa animada no herói** (r6) — `pages/hero.rs` (ignora `album.video_cover`). Proposta: reaproveitar `now_playing/video_cover.rs` depois do F2.
- **Ícone do botão Créditos** (r6) — `pages/header.rs` `credits_button` (`music`; Ref.: info).
- **Capa do herói em HiDPI** (r6) — `pages/album.rs` (`url(320,320)` para 240 px). Proposta: 480–640 em tela 2×.
- **Barra fixa** (r6) — `pages/header.rs` (capa nítida a 0.4, byline 12 sem link, pílulas grandes; Ref.: capa desfocada, avatar e links, botões de 68).

## Artista

- **Retrato como fundo atrás da barra** (r6) — `pages/artist.rs` (faixa de 420 dentro da coluna, nome e seguidores depois dela). Proposta: `over_backdrop` com o nome sobreposto ao pé (Ref.: fundo de 480).
- **Subtítulo dos cards da discografia** (r6) — `pages/cards.rs` (`subtitle: artists_names` repete o nome do próprio artista). Proposta: "2011 • Álbum" nas seções do artista.
- **Bio** (r6) — `pages/artist.rs` (14 regular `text_20`, sem links). Proposta: 16 semibold, branco 80 %, com links. O título duplicado "Sobre" sai no F5.12h.
- **"Mostrar tudo" das top tracks** (r6) — `pages/artist.rs` (sempre; rótulo diferente do "Ver tudo"). Proposta: só com mais de 5 e o mesmo rótulo das shelves.
- **Seção "Créditos" do artista** (r6) — `pages/artist.rs` (não existe). Proposta: as faixas em que o artista é creditado.
- **Seguidores compactos** (r6) — `pages/artist.rs` `format_followers` ("1.951.000 seguidores"; Ref.: "1,9 mi fãs"). O separador por idioma entra no F4.20; o formato compacto fica aqui.
- **Subtítulo "Artista" nos relacionados** (r6) — `pages/cards.rs`. Proposta: tirar.
- **Setas desabilitadas pouco visíveis** (r6) — `pages/cards.rs` `header_arrow` (ghost sem disco). Proposta: disco de 24 a 10 % e ícone esmaecido quando desligada.
- **Vãos das seções** (r6) — `pages/cards.rs`, `pages/artist.rs` (12 e 24; Ref.: 16 e 40).
- **Linhas da tabela** (r6) — `pages/track_table.rs` (48 com capa 32; Ref.: 54 com capa 42).
- **Foto redonda na barra fixa** (r6) — `pages/artist.rs`, `header.rs` (`cover_image(…, false)`). Proposta: redonda, 64.
- **Aba Sobre vazia** (r4) — `pages/artist.rs`. Artista sem bio e sem similares mostra a aba vazia. Proposta: estado vazio curto ou esconder a aba.
- **Abas do artista em outros idiomas** (r5) — catálogos fora de en/pt-BR/pt-PT sem `artist.overview`/`artist.about-tab`; o pt-PT entra no F5.13k. Há também o mock de similar duplicado entre `artist.rs` e `header/tests.rs`.

## Playlist

- **Rótulo "PLAYLIST PÚBLICA"** (r6) — `pages/playlist.rs`. Rótulo acima do título que o TIDAL não imprime.
- **Metas** (r6) — `pages/playlist.rs` (duas linhas, "seguidores"). Proposta: uma linha, "N FAIXAS (tempo) • N SALVAMENTOS".
- **Pública/Privada e colaborador** (r6) — `pages/playlist.rs`. Proposta: os dois botões na playlist própria.
- **Coluna # e capa 42** (r6) — `pages/playlist.rs`, `track_table.rs`.
- **Descrição** (r6) — `pages/hero.rs` (sem limite). Proposta: até 680 px e 2 linhas.
- **Recomendadas** (r6) — `pages/playlist.rs` (em qualquer playlist). Proposta: só na editável.
- **Salto do esqueleto** (r6) — `pages/playlist.rs` (esqueleto com capa de 320, herói com 240).
- **Estreito sem Aleatório** (r6) — `pages/playlist.rs`.
- **Cache do borrado** (r4) — `pages/playlist.rs` (guarda uma capa só). Proposta: LRU pequeno de `BlurredCover` por URL.

## Coleção

- **"Baixados" no submenu da Coleção** (r6) — `shell/sidebar.rs` `Sidebar::flyout`. A página de downloads só abre por Configurações › Armazenamento. Já era assim na main e o código diz que é de propósito. Proposta: confirmar com o autor e acrescentar `Route::Downloads` depois de Salvar para mais tarde.
- **"Coleção na barra lateral" desligado esconde a Coleção** (r6) — `crates/app/src/settings.rs` (`show_collection`) + `shell/sidebar.rs`. Proposta (Ref.): desligado mostra o submenu; ligado lista as páginas como linhas.
- **Músicas sem Tocar e Aleatório** (r6) — `pages/collection.rs`, seção Músicas. Proposta: `header::play_button`/`shuffle_button` acima da tabela.
- **Curtidas × Coleção › Músicas com cabeçalhos diferentes** (r6) — `pages/collection.rs` (título 32 × 27, pílulas, chip). Proposta: um cabeçalho só para as duas rotas.
- **Chip Offline em Vídeos e Perfis** (r6) — `pages/collection.rs` (sempre "0 offline"; ligado, esvazia o grid). Conflita com a spec E7 ("cada seção"). Proposta: decidir com o autor; esconder onde não há cópia possível.
- **Salvar para mais tarde e Curtidas sem chip Offline** (r6) — `pages/save_later.rs`, `pages/collection.rs`.
- **Posição do chip Offline** (r6) — `pages/collection.rs` (encosta no grid; em Músicas, cola na contagem e no filtro). Proposta: na linha do filtro ou 16 px abaixo.
- **Fileira de 6 pílulas acima do título** (r6) — `pages/collection.rs`. Repete o submenu e omite Salvar para mais tarde e Downloads. Proposta: remover.
- **Coluna #** (r6) — `shell/mod.rs` (`number_with_cover: false` na tabela de Músicas e Curtidas).
- **Aba Vídeos** (r6) — `pages/collection.rs` (filtro, "…" e vazio genérico). Proposta (Ref.): vazio com "Ver os vídeos em alta".
- **Card de vídeo da Coleção** (r6) — `pages/collection.rs` `video_card`. Mostra o ano em vez da duração; o clique entra no F4.4.
- **Linha Coleção ativa** (r6) — `shell/sidebar.rs`. Só fica ativa em `Route::Collection`, não em Curtidas, Salvar ou Downloads.
- **Submenu sem a página aberta marcada** (r6) — `shell/sidebar.rs` `flyout_row`.
- **Título das páginas da Coleção** (r6) — `pages/save_later.rs`, `pages/downloads.rs`, `pages/collection.rs` (32/40 com `pt` 24; Ref.: 27 a 14 do topo).
- **Página de downloads** (r6) — `pages/downloads.rs` (grid, "N faixas", sem aviso, sem Artistas). Proposta (Ref.): prateleiras, subtítulo e "Músicas indisponíveis: N".
- **Ícones do submenu** (r6) — `shell/sidebar.rs` `flyout`: Perfis usa `User` (Ref.: microfone) e Vídeos usa "videos" (Ref.: círculo-play). No rail recolhido o submenu cobre 4 px do botão.
- **Contagem "N offline" com o chip desligado** (r4) — `pages/collection.rs`. Nos Álbuns só conta os espelhados, e ligar o chip muda o número. Proposta: contar pela fila de downloads ou rotular como parcial.
- **Dívidas locais** (r5) — `pages/cards.rs`: `cover_image` × `wide_cover_image` e doc "URL em 16:9" impreciso; fiação `card_element` → `wide_cover_image` sem teste; `PlayContext::List` morto no card de vídeo (`collection.rs`); estilo do play duplicado; `CollectionView::new` com 8 argumentos; pílula `collection-section-tracks` sem `aria-label`; `indented: bool` em `album_credits.rs`; nome `ROUND_BUTTON` (`header.rs`) para botão que não é mais redondo.

## Busca

- **Faixa ou vídeo recente faz uma busca** (r6) — `shell/top_bar.rs` `recent_route`. Proposta: faixa toca (`play_ids`); vídeo toca e abre `Route::Video` (a tela agora existe).
- **Dropdown com texto** (r6) — `shell/top_bar.rs` (só os hits; as recentes somem). Proposta (Ref.): até 3 recentes que casam e 3 sugestões de consulta.
- **Estrutura dos resultados** (r6) — `pages/search.rs` (card herói e seções por tipo). Proposta (Ref.): "Top results" como lista ranqueada de linhas de 80.
- **Filtro ativo** (r6) — `pages/search.rs` (o filtro só esconde seções, que seguem em carrossel). Proposta: grade completa, com vídeos em 16:9.
- **Uploads nos resultados** (r6) — `pages/search.rs` (texto puro, sem capa e sem clique). Proposta: `TrackTable`.
- **Pílulas** (r6) — `pages/search.rs`. As 7 aparecem sempre, inclusive mortas, e os nomes são "Tudo"/"Artistas" (Ref.: "Melhores resultados"/"Perfis"). A inativa não tem fundo de 8 % nem divisória.
- **Vazio e página de recentes** (r6) — `pages/search.rs`.
- **Medidas do dropdown** (r6) — `shell/top_bar.rs` (4 px do campo; Ref.: 17), tipografia do título e do tipo, cabeçalho "Buscas recentes" (40 px, texto cinza, X sem disco).
- **Teclado nas recentes** (r6) — `shell/top_bar.rs`. As setas não percorrem as recentes.
- **"Você quis dizer"** (r6) — `pages/search.rs`. Sai sem "?" e com a consulta num botão à parte, em 14.
- **Miniaturas de vídeo 320×320** (r4) — `pages/cards.rs` `cover_url`. Confirmar que o CDN serve 320×320 para `imageId` de vídeo; se não servir, usar 480x320 ou 750x500.

## Barra de reprodução e fila

- **Grid da barra** (r6) — `shell/player_bar.rs` (bloco da faixa na largura do conteúdo: o transporte muda de lugar a cada faixa). Proposta: lados iguais e centro em 1,5 fr.
- **Tamanho dos controles** (r6) — `shell/player_bar.rs` (ícones 24, play 32; Ref.: 16 e 22, vãos 12/8).
- **Estado ativo** (r6) — `shell/player_bar.rs`. Shuffle, repetir e fila ativos ficam em teal; Ref.: branco sobre disco translúcido.
- **Título e artista sem link, sem "tocando de"** (r6) — `shell/player_bar.rs`.
- **Popup de volume** (r6) — `shell/player_bar.rs` (sem sombra, ponta nem alça).
- **Volume desabilitado parado** (r6) — `shell/player_bar.rs` (`enabled = quality.is_some()`).
- **Modal de qualidade sem padding** (r6) — `shell/player_bar.rs` `quality_modal`. O título encosta na borda.
- **Medidas** (r6) — `shell/player_bar.rs` (raio 2, vão 12, coração e "…" de 20 em botões de 32).
- **Barra com o Tocando agora aberto** (r6) — `shell/player_bar.rs`. Proposta (Ref.): transparente e sem capa.
- **Gravação da qualidade em três lugares** (r5) — `player_bar.rs` `apply_quality`, `settings/playback.rs`, `shell/mod.rs`. `AudioQuality::label()/settings_key()` (`model/src/quality.rs`) não têm chamador fora de testes. Proposta: extrair um helper e cortar a API especulativa.
- **Fila: linha tocando** (r6) — `shell/queue_panel.rs` (sem véu e sem alto-falante).
- **Fila: botões das linhas futuras** (r6) — `shell/queue_panel.rs` ("…" e X; Ref.: só X).
- **Fila: drop** (r6) — `shell/queue_panel.rs`. Sem linha de inserção e sem arraste de faixa ou álbum vindo de fora.
- **Fila: nome do contexto sem link** (r6) — `shell/queue_panel.rs`.
- **Testes de UI do arraste e do blur** (r3) — `shell/queue_panel` e `player_bar` tests. O F3.9 cobre o `sync_blur`; falta um drag/drop simulado na janela entre `queue-next-up-1` e `queue-next-up-0`.

## Tocando agora e modo compacto

- **Abas do Tocando agora** (r6) — `shell/now_playing.rs` (`effective_tab` sempre cai em Semelhantes). Proposta (Ref.): `Option<Tab>` sem aba por padrão (a capa grande sozinha); clicar na aba ativa fecha.
- **Tamanho da letra** (r6) — `shell/now_playing.rs` (20 px w500; Ref.: 28–42 bold, proporcional à largura).
- **X do compacto** (r6) — `shell/compact.rs` (`compact-close` fecha ou esconde a janela). Proposta (Ref.): X à esquerda sai do compacto; à direita, o botão Letras.
- **Compacto sem letras** (r6) — `shell/compact.rs`.
- **Compacto: layout** (r6) — `shell/compact.rs`. Texto à esquerda, botões em círculos de 32, progresso sem clique, sem coração.
- **Compacto: comportamento** (r6) — `shell/compact.rs`, `window.rs`. Proposta (Ref.): controles só no hover, sempre no topo, posição guardada.
- **Cabeçalho do Tocando agora** (r6) — `shell/now_playing.rs`. O fechar fica à esquerda com outro ícone; sobram a pílula Blur/Cor (já está nos Ajustes) e o botão "Painel de letras".
- **Fila sobre a coluna da aba** (r6) — `shell/now_playing.rs`, `shell/mod.rs`.
- **Medidas** (r6) — `shell/now_playing.rs` (padding, vão e topo das pílulas).
- **Capa da compacta sempre 320** (r3) — `shell/compact.rs`. A janela compacta vai até 900 px e a capa fica ampliada e borrada. Proposta: escolher 320/640/1280 pelo lado da janela.

## Vídeo

- **PiP sem o vídeo** (r6) — `pages/video.rs` `PipView` (capa fixa). Proposta: ligar o PiP ao mesmo fluxo de quadros.
- **Abas Créditos e Vídeos similares** (r6) — `pages/video.rs` (créditos empilhados sob o quadro, sem similares).
- **Fechar à esquerda com outro ícone** (r6) — `pages/video.rs` `header`.
- **Título e duração repetidos** (r6) — `pages/video.rs` `titles`. Título de 27 e duração sob o quadro, repetidos na barra; artistas dos créditos sem link.
- **Cards 16:9 sem selo de duração e sem play no hover** (r6) — `pages/cards.rs`.
- **Shelf só de vídeos** (r6) — `pages/cards.rs` (170/16, ~8 miniaturas de 173×97 a 1500 px; Ref.: mín. 300, vão 24).

## Menus de contexto e compartilhar

- **"Salvar para mais tarde" só em playlist própria** (r6) — `shell/item_menu.rs`.
- **"Mover para pasta" e "Colaboradores"** (r6) — `shell/item_menu.rs`. Faltam na playlist seguida.
- **"Adicionar à fila" na faixa que está tocando** (r6) — `shell/track_menu.rs`.
- **Cabeçalho do menu** (r6) — `shell/track_menu.rs`, `item_menu.rs` (54 px; Ref.: 74, com separadores entre grupos).
- **"[ícone] Copiar" como um link único** (r6) — `shell/share_sheet.rs`. Hoje o ícone fica solto ao lado de um botão primário cheio.
- **Copiar fecha o modal; superfície com a paleta TIDAL** (r3, r5) — `shell/share_sheet.rs` (`window.close_dialog` no Copiar; `.bg(tidal.floating_surface)`).

## Configurações e texto

- **Botão "Licenças"** (r6) — `pages/settings/about.rs`. Proposta: um botão que abre `THIRD-PARTY.md`, o lugar certo para o crédito MIT (A2).
- **Armazenamento por item** (r6) — `pages/settings/storage.rs` (três pastas e um "Limpar cache"). Proposta (Ref.): cache de áudio, capas, histórico e baixados, cada um com pasta e Limpar.
- **Ordem em Aparência** (r6) — `pages/settings/appearance.rs` (Tema, Fundo, Zoom, Idioma; Ref.: Idioma antes de Zoom).
- **Ajudas que repetem o rótulo** (r6) — `messages.rs` `SHOW_COLLECTION_HELP`, `START_MINIMIZED_HELP`, `THEME_HELP`, `ZOOM_HELP`, `LANGUAGE_HELP`. Proposta: remover as três primeiras; em Idioma, só a parte útil.
- **Chaves duplicadas** (r6) — `messages.rs`: `BLOCKED_LOADING` = `LOADING`; `BLOCKED_RETRY`/`UPDATE_RETRY`/`UPLOAD_RETRY`; `SIDEBAR_EMPTY` × `NOTHING_HERE` (pontuação diferente); `NO_PLAYABLE_TRACKS` × `NO_PLAYABLE_SONGS`. Proposta: fundir.

## Testes

- **Teste textual do cabeçalho do artista** (r4) — `pages/header/tests.rs` `artist_action_buttons_are_small_translucent` (lê `header.rs` como texto). Proposta: afirmar `tidal.fill_30.a < 1.0` e medir o elemento.
- **Registrador de teste centralizado** (r2, r5) — `pages/store/tests.rs`. Chama `set_max_level` global, e um segundo `set_boxed_logger` entraria em pânico. O F4.18 troca o `expect` por `let _`; falta o helper único compartilhado.
