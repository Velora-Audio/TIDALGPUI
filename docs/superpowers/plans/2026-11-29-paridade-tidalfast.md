# Paridade com o TidalFast — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** Resolver os 18 itens do pedido do autor, deixando o TidalGPUI igual ao TidalFast.

**Architecture:** Primeiro correções independentes, depois peças compartilhadas (fundo de capa, herói, ações, tabela, carrossel) que álbum, artista, home e playlist reutilizam; por fim configurações, latência e vídeo. Uma tarefa por vez.

**Tech Stack:** Rust, `gpui-kit =0.11.0`, workspace existente; `openh264` (libloading) só na Onda 7.

**Spec:** `docs/superpowers/specs/2026-11-29-paridade-tidalfast-design.md`

Os levantamentos em `docs/recon/paridade-2026-11-29/` (r1…r7) trazem arquivo:linha, medidas e cores. Cada tarefa cita a seção que é parte dos seus requisitos.

## Global Constraints

- Referência visual e de comportamento: `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast`. Capturas do autor (`/home/gusmunix/Imagens/Capturas de tela/`) vencem o TidalFast quando divergem; decisões R1–R12 da spec vencem ambos.
- Todo texto novo entra em `crates/app/src/messages.rs` e em `en.po` + `pt-BR.po` traduzido.
- Nenhum controle sem efeito (R6).
- TDD: teste falhando, implementação, teste passando, commit. Testes de UI usam o harness de janela e o `TestServer` existentes.
- `scripts/check.sh` (fmt, clippy `-D warnings`, testes) verde ao fim de cada tarefa.
- Nunca usar a conta ou as credenciais reais do autor; nunca escrever em `~/.config/tidalgpui`, `~/.local/share` ou `~/.local/state`; testes usam diretórios temporários.
- Logs sem URL de stream nem token.
- Trabalhar só em `/home/gusmunix/Developer/TidalGPUI/wt-paridade` (branch `feat/paridade-tidalfast`); sem push, sem merge.
- Comentários em português, na densidade do código ao redor.

## Review Focus

1. Álbum sem capa, sem data, sem foto do artista ou com review 404: a página mostra o resto, sem buraco nem erro.
2. Janela estreita (≤600 px): ações, carrosséis, grade e tabela não se sobrepõem nem perdem o Play.
3. Offline ou falha de uma seção (shelves, créditos, recentes): só aquela seção some; a página e o player seguem.
4. Troca de conta ou de rota durante uma carga: resposta velha não aparece na tela nova.
5. Faixa explícita com o filtro desligado: cinza e fora da fila em toda tela nova (top 5, grade, créditos).

Cada um entra como teste na tarefa dona da tela.

---

## Onda 1 — correções visíveis

### Task 1: Barra do player opaca e sem clique através
**Files:** `crates/app/src/shell/player_bar.rs`, `theme/tokens.rs`, `shell/player_bar/tests.rs`. Recon r5 §13–14, R1.
**Interfaces:** fundo da barra = token opaco (alfa 1.0) próprio `player_bar_bg`; raiz da barra com `.occlude()`.
**Test:** clicar num vão da barra sobre uma linha de faixa não muda rota nem seleção; `player_bar_bg.a == 1.0`.

### Task 2: Busca das configurações por linha
**Files:** `shell/pages/settings.rs`, `settings/tests.rs`, `messages.rs`. Recon r1 §A, T1.
**Interfaces:** a busca casa título da seção, nome e ajuda de cada linha; nenhuma aba marcada durante a busca; estado vazio cita o termo.
**Test:** buscar "explicit" e "explícito" (pt-BR) mostra `settings-explicit`; "xyz" mostra o estado vazio.

### Task 3: Idioma da interface nos pedidos ao TIDAL
**Files:** `crates/tidal/src/{pages,feed,activity,api}.rs`, `crates/app/src/{i18n,session}.rs`. Recon r4 §B.
**Interfaces:** `TidalApi::set_locale(&self, tag: &str)`; parâmetro `locale` no formato `pt_BR` / `en_US`; trocar o idioma refaz as páginas em cache.
**Test:** com idioma pt-BR o pedido do feed leva `locale=pt_BR`; com en, `locale=en_US`.

### Task 4: Remover "Artistas mais ouvidos" da Home
**Files:** `shell/pages/home.rs`. Recon r4 §E, T6.
**Test:** com feed contendo "Your listen history", não existe `home-top-artists-section` e nenhum pedido de artistas favoritos é feito.

### Task 5: Curtidas sempre na lista da sidebar
**Files:** `crates/app/src/library.rs`, `shell/sidebar.rs`. Recon r6 §2.
**Interfaces:** `sidebar_entries` devolve `Entry::Liked` sempre (topo sem pin); subtítulo = contagem de faixas quando conhecida.
**Test:** sem nenhum pin, a primeira entrada é `Entry::Liked`; `playlist-row-liked` abre `Route::LikedSongs`.

### Task 6: Ordem da sidebar e menu de Coleção
**Files:** `shell/sidebar.rs`, `shell/playlist_menu.rs`, `settings.rs`, `pages/settings.rs`. Recon r6 §3, R2, captura `..._115812.png`.
**Interfaces:** nav = Música, Feed, Explorar, Coleção (painel e trilho); flyout = Mixes & Radio, Playlists, Álbuns, Músicas, Vídeos, Perfis, Salvar para mais tarde, cada um abrindo sua página; `Settings::hide_uploads_tab: bool` (padrão true); menus 232/192 de largura. Busca continua na barra superior.
**Test:** ids na ordem `nav-music, nav-feed, nav-explore, nav-collection`; flyout com 7 linhas; sem `nav-search`/`nav-liked-songs`.

### Task 7: Um único modo compacto
**Files:** `shell/player_bar.rs`, `assets/i18n/pt-BR.po`. Recon r5 §16.
**Interfaces:** remove o botão morto `picture-in-picture` da barra; o PiP continua só na tela de vídeo.
**Test:** `picture-in-picture` ausente na barra, presente em `Route::Video`.

### Task 8: Volume em popup vertical
**Files:** criar `shell/volume_popup.rs`; `shell/player_bar.rs`. Recon r5 §17, captura `..._120313.png`.
**Interfaces:** só o ícone na barra; popup 32×98, raio 8, `#242429`, trilho 75×4; abre por hover/foco, fecha 0,5 s após sair; arrasto, roda (±5%) e setas; clique no ícone alterna mudo.
**Test:** hover abre `volume-popup` 32×98 acima do botão; arrastar ao meio dá volume 0,5 ±0,05; roda muda 0,05.

### Task 9: Saída de áudio pela barra
**Files:** `shell/audio_output.rs`, `shell/quality_pill.rs`, `shell/player_bar.rs`. Recon r5 §15. Usar superpowers:systematic-debugging: o caminho existe, o defeito não foi reproduzido.
**Interfaces:** popover lista dispositivos + switch "Bit-perfect (modo exclusivo)"; a pílula de qualidade é botão que abre Configurações → Reprodução.
**Test:** abrir o popover e clicar num `output-hw:1,0` muda `Player::audio_device`; o switch grava `bit_perfect`. Se a causa não aparecer em teste, relatar como não reproduzida.

## Onda 2 — álbum e créditos (itens 2, 3, 5)

### Task 10: Campos que faltam no modelo
**Files:** `crates/model/src/catalog.rs`, `crates/tidal/src/dto/catalog.rs`. Recon r2 §4.
**Interfaces:** `ArtistRef.picture: Option<Image>`; `Album.quality_tags: Vec<String>`, `video_cover: Option<String>`, `copyrights: Vec<Copyright { kind: CopyrightKind /* P | C */, text: String }>`; todos `#[serde(default)]`; `fn quality_badge_of(tags: &[String], quality: Option<AudioQuality>) -> Option<AudioQuality>`.
**Test:** tags com `HIRES_LOSSLESS` → Max; foto do artista e `℗`/`©` lidos da fixture; JSON antigo ainda decodifica.

### Task 11: Fundo de capa
**Files:** criar `shell/pages/cover_backdrop.rs`; reutilizar `shell/now_playing/backdrop.rs`. Recon r2 §1, r6 §4.1.
**Interfaces:** `enum BackdropStyle { Sharp /* véu 0.6 */, Blurred /* blur 50, véu 0.4 */ }`; `fn cover_backdrop(cover: Option<&Image>, style: BackdropStyle, ...) -> Option<AnyElement>`; caixa de 450 px no topo, capa centralizada (`ObjectFit::Cover`), degradê até preto; só no tema escuro; rola com a página. Desfoque calculado fora da thread da UI, com cache.
**Test:** existe `cover-backdrop` com altura 450; ausente sem capa e no tema claro.

### Task 12: Herói de coleção
**Files:** criar `shell/pages/hero.rs`; usar em `album.rs`. Recon r2 §1, R1; capturas `tidaloriginalcerto.png` e `tidalgpui errado.png`.
**Interfaces:** `struct Hero { cover, title, kind: Option<String>, description, byline: Vec<(String, Option<Route>)>, avatar: Option<Image>, meta: Vec<String>, badge: Option<AudioQuality> }`; `fn hero(hero: Hero, width: f32, ...) -> AnyElement`. Capa 240 (192 empilhada em ≤600), raio 2, sombra; ordem: título / foto redonda + artista (foto = fonte do nome + 12 px, centralizados) / `9 MÚSICAS (56:13)` / `1976` + selo. Título 32 encolhendo até 18; meta em maiúsculas.
**Test:** ordem vertical título < artista < faixas < ano; avatar = fonte + 12; selo MAX; sem foto mostra só o nome.

### Task 13: Linha de ações
**Files:** `shell/pages/header.rs`. Recon r2 §1, r3 §1.
**Interfaces:** pills 160×48 (Reproduzir branca, Aleatório translúcida) à esquerda; à direita botões 80×48 ícone sobre legenda; `fn captioned_button(id, icon, label) -> Button`; espaço entre os grupos; estreito: só Reproduzir + Mais.
**Test:** pills medem 160×48; grupo direito encosta na borda; a 500 px só play e more.

### Task 14: Montagem da página do álbum
**Files:** `shell/pages/album.rs`, `router.rs`, `item_menu.rs`.
**Interfaces:** fundo `Sharp` + herói + ações Adicionado/Adicionar, Créditos, Compartilhar, Mais (Download dentro de Mais, R4); `Route::AlbumCredits(AlbumId)` (página na Task 19, aqui um esqueleto); remove o filtro de faixas.
**Test:** sem o campo "Filtrar faixas"; `album-credits` abre `Route::AlbumCredits`; o item Créditos do menu do álbum abre a mesma rota.

### Task 15: Tabela de faixas
**Files:** `shell/pages/track_table.rs`. Recon r2 §1 Tabela; captura `tidaloriginalcerto.png`.
**Interfaces:** cabeçalho `# TÍTULO ARTISTA DUR.` 12 px semibold maiúsculas 60%; coluna final sem título com `+` e coração; todo texto das linhas na cor do título; hover: ícone de play no lugar do número e `…`; `+` abre o seletor de playlist.
**Test:** artista e duração com `text_10`; hover troca número por `row-play`; `+` abre o seletor; faixa explícita filtrada fica cinza.

### Task 16: Menu de contexto da faixa
**Files:** `shell/track_menu.rs`, `playlist_picker.rs`, `dialogs.rs`. Pedido item 3, R3; recon r2 §1 Menu.
**Interfaces:** cabeçalho capa 38 + título + artista; Tocar em seguida; Adicionar à playlist › (Criar nova playlist, Mostrar todas as playlists, RECENTE com 10); Remover da/Adicionar à coleção; Salvar para mais tarde; Ir para o rádio da música; Créditos; Ir para o artista; Compartilhar › (título "Compartilhe com quem quiser", aviso "Músicas compartilhadas do TIDAL podem ser abertas em outros serviços", Copiar, Código embed). Manter as demais entradas que o TidalFast tem.
**Test:** ordem das entradas; `RECENT == 10`; submenu Compartilhar copia link e embed.

### Task 17: Rodapé e seções do álbum
**Files:** `shell/pages/album.rs`, `pages/store.rs`. Recon r2 §1 Rodapé/Seções. Depende do cabeçalho de seção: usar `card_row` atual; a Task 20 o substitui.
**Interfaces:** data completa, `N músicas`, linhas `℗`/`©`; `AlbumData.shelves: Vec<Shelf>` de `album_page`, carregado depois das faixas: Mais álbuns do artista, Álbuns relacionados, Artistas semelhantes.
**Test:** rodapé com data por extenso; shelves com fixture `album_page.json`; erro em `album_page` mantém a página.

### Task 18: Barra fixa com capa
**Files:** `shell/pages/header.rs`, `shell/mod.rs`. Recon r2 §1 Barra fixa.
**Interfaces:** `Sticky` ganha `cover: Option<Image>`, `byline: String`; altura 88, capa 64, fundo opaco da capa desfocada a 0.4, fade de 10 px.
**Test:** após rolar, `sticky-cover` aparece no álbum; altura 88.

### Task 19: Página de créditos
**Files:** criar `shell/pages/album_credits.rs`; `pages/store.rs`. Recon r2 §2 e §6; captura `..._112508.png`.
**Interfaces:** `AlbumCreditsData { review: Option<..>, credits: Vec<Credit>, tracks: Vec<TrackCredits> }` usando `album_review`, `album_credits`, `album_track_credits` (até 1000); mesmo herói com data por extenso, sem botão Créditos; abas Créditos / Info; um card por faixa (mín. 350, vão 24, faixa de 72 com número, título, artistas e `…`); Info: resenha + créditos gerais.
**Test:** 3 cards da fixture; review 404 → Info só com créditos gerais; o menu da faixa abre em Créditos.

## Onda 3 — artista (item 6)

### Task 20: Carrossel que cabe na largura
**Files:** `shell/pages/{cards,grid,explore}.rs`. Recon r3 §1 e §3.3.
**Interfaces:** `fn card_columns(width: f32) -> (usize, f32)` (mín. 170, vão 16); `fn shelf(id, title, header_cover: Option<..>, cards, view_all: Option<Route>) -> AnyElement` com cabeçalho `título … (‹)(›) Ver tudo`; setas e "Ver tudo" só quando não cabe numa fileira.
**Test:** colunas para 5 larguras; 3 cards numa janela larga não têm setas nem "Ver tudo".

### Task 21: Cabeçalho do artista
**Files:** `shell/pages/artist.rs`, `header.rs`. Recon r3 §1; captura `..._113256-1.png`; R9.
**Interfaces:** retrato centralizado com laterais desfocadas e degradê; nome e "N fãs" no pé; botões redondos sem rótulo, com tooltip: Reproduzir, Seguir, Compartilhar, Mais (Aleatório e Rádio dentro de Mais); bio continua abaixo; barra fixa com foto.
**Test:** quatro botões sem texto e com tooltip; sem foto, herói sem retrato não quebra.

### Task 22: Músicas mais populares
**Files:** `shell/pages/{artist,track_table}.rs`. Captura `..._113450-1.png`, `..._113740.png`.
**Interfaces:** 5 linhas com capa, colunas TÍTULO ARTISTA ÁLBUM DUR. + `+`♥; "Ver todos" → `Route::ArtistTopTracks` com capa, numeração, Reproduzir e Aleatório, até 300 faixas carregadas por janelas.
**Test:** exatamente 5 linhas com capa; página completa tem play e shuffle e para em 300.

### Task 23: Carrosséis da discografia e demais seções
**Files:** `shell/pages/artist.rs`, `pages/store.rs`, `crates/tidal/src/catalog.rs`. Recon r3 §1 e §3.5, §3.7.
**Interfaces:** Álbuns, Singles e EPs, Coletâneas, Ao vivo, Aparece em, Playlists, Vídeos, Os fãs também curtem; `ArtistData.playlists` via `artist_page()`; seção vazia some.
**Test:** separação por tipo de álbum; seção vazia ausente; erro nos módulos mantém o resto.

### Task 24: Páginas "Ver tudo" do artista
**Files:** `router.rs`, criar `shell/pages/artist_section.rs`. Recon r3 §3.6.
**Interfaces:** `Route::ArtistSection(ArtistId, ArtistSection)` com grade virtualizada paginada.
**Test:** cada variante renderiza; rolar ao fim pede a página seguinte.

## Onda 4 — aba Música e playlists (itens 7, 9, 18)

### Task 25: Grade 3×3 para listas compactas
**Files:** `shell/pages/{cards,home}.rs`. Recon r4 §C; captura `..._114408.png`; TidalFast `ui/home_feeds.rs`.
**Interfaces:** linha 72, capa 56, 3 fileiras, 3→2→1 colunas, preenchimento por coluna, `…` por item, "Ver todos". Vale para Tocadas recentemente e Novas e recomendadas.
**Test:** 9 itens a 1085 px dão 3 colunas em ordem por coluna; a 500 px, 1 coluna.

### Task 26: "Porque você ouviu/gostou" com capa
**Files:** `crates/model/src/shelf.rs`, `crates/tidal/src/dto/pages.rs`, `cards.rs`. Recon r4 §D; captura `..._114539.png`.
**Interfaces:** `Shelf.header_title: Option<String>`, `header_cover: Option<Image>`; cabeçalho em duas linhas com a capa, usando `shelf()` da Task 20.
**Test:** fixture com header mostra kicker, título do disco e capa; sem capa, só o texto.

### Task 27: Atalho "Minhas músicas"
**Files:** `shell/pages/home.rs`. Pedido item 7.
**Interfaces:** os 5 primeiros atalhos + tile "Minhas músicas" (capa em degradê com coração) → `Route::LikedSongs`.
**Test:** 6 tiles, o último abre as curtidas.

### Task 28: Destaques na proporção certa
**Files:** `crates/model/src/shelf.rs`, `cards.rs`. Recon r4 §G T7; TidalFast `ui/home_feeds.rs`.
**Interfaces:** `promo_element` com imagem 550:400, kicker, título (≤2) e texto (≤2), colunas fluidas de ~300.
**Test:** proporção 550:400 em 3 larguras.

### Task 29: Herói da playlist
**Files:** `shell/pages/playlist.rs`. Recon r6 §4.1–4.2.
**Interfaces:** fundo `Blurred` + `hero()` com tipo (Playlist/Pública/Colaborativa), descrição, criador clicável, contagem, duração e seguidores.
**Test:** tipo e criador na tela; criador abre o perfil.

### Task 30: Ações e tabela da playlist
**Files:** `shell/pages/{playlist,header,track_table}.rs`. Recon r6 §4.3.
**Interfaces:** Reproduzir, Aleatório; Adicionar (alheia) ou Editar (própria), Baixar, Compartilhar, Mais; filtro 40 de altura com vãos 40; colunas capa, álbum, adicionada em, adicionada por (colaborativa).
**Test:** playlist própria tem Editar e não coração; data 1970 escondida.

### Task 31: Mix e rádio
**Files:** `shell/pages/{mix,radio}.rs`. Recon r6 §4.4.
**Interfaces:** fundo `Blurred` + `hero()`; mix: título na cor do mix, "Com A, B…", sem contagem, ação recarregar; rádio: "Com…", "Baseado em…", Salvar como playlist.
**Test:** `featuring` limita a 4 nomes; mix sem meta de contagem.

### Task 32: Menu completo da playlist na sidebar
**Files:** `shell/sidebar.rs`, `playlist_menu.rs`. Recon r6 §4.5.
**Test:** clique direito tem Tocar, Aleatório, Tocar em seguida, Adicionar à playlist e Compartilhar, além de pasta e fixar.

## Onda 5 — clone das Configurações (item 1)

Inventário completo em r1 §B (textos EN e pt-BR, controles, medidas) e diferenças em r1 §C. Ordem e nomes das seções conforme o TidalFast. R5, R6, R7 valem em todas.

### Task 33: Moldura e linhas
**Files:** `shell/pages/settings.rs` (dividir em `pages/settings/` por seção).
**Interfaces:** coluna 816; heading 16/24 semibold recuo 16; cartão raio 16 borda `#18181b`; linha 14/20 + 12/18; controle em faixa de 260 (desce abaixo de 140 de texto); switch 42×26; 48 entre seções.
**Test:** medidas do cartão, da linha e do switch.

### Task 34: Qualidade de áudio e de vídeo
**Interfaces:** quatro opções com detalhe; Streaming adaptável e Bit-perfect ligados ao motor (`engine/src/adaptive.rs`, `bit_perfect`); qualidade de vídeo selecionável e gravada.
**Test:** cada controle grava e chega ao player.

### Task 35: Reprodução neste computador e Bloqueados
**Interfaces:** status com Reconectar; Normalizar volume, Autoplay, Gapless (novos campos, efeito no motor), Crossfade em controle deslizante de 0,5 s, saída, informar reproduções, explícito, IA; "Aplicar e reiniciar reprodução" quando preciso.
**Test:** `autoplay=false` não estende a fila; `gapless=false` não pré-carrega; explícito continua persistindo.

### Task 36: Aparência e Janela e bandeja
**Interfaces:** tema, fundo do player, idioma, zoom, barra de título própria, capas animadas, metadados de áudio, ocultar Uploads, coleção na sidebar; continuar tocando ao fechar, iniciar com o sistema (sai de Reprodução), iniciar minimizado.
**Test:** persistência e efeito de cada linha implementada.

### Task 37: Avançado e Proxy
**Interfaces:** bloco recolhível; client id, secret (oculto) e id PKCE editáveis; proxy Desligado/Sistema/HTTP/SOCKS5 com host, porta, usuário, Aplicar. Segredo no cofre (`SecretStore`), nunca em log.
**Test:** valores persistem; secret ausente do JSON e do `Debug`.

### Task 38: Downloads e Armazenamento
**Interfaces:** modo offline (muda para cá), qualidade, rede limitada, simultâneos 1–6, remover tudo (com confirmação); cache de capas, histórico, baixados, com tamanhos calculados fora da thread da UI. A linha de cache de áudio entra na Task 46.
**Test:** remover tudo pede confirmação; tamanhos aparecem.

### Task 39: Atualizações, Sobre e Conta
**Interfaces:** verificar automaticamente, baixar automaticamente e canal (só o que o módulo `updates` faz de fato, R6); Sobre com logo, versão, créditos/licenças e botões; Conta com avatar 56, nome, plano, Sair.
**Test:** seções presentes na ordem do TidalFast.

### Task 40: Equalizador na própria página
**Interfaces:** switch + conteúdo de `pages/equalizer` embutido; a rota continua.
**Test:** mexer numa banda na página muda o EQ do player.

## Onda 6 — demora para tocar (item 4)

Recon r7 inteiro.

### Task 41: Medição
**Interfaces:** `TIDALGPUI_LAT=1` imprime um span por etapa de r7 §4, sem URL nem token; bancada com `TestServer` com atraso.
**Test:** spans em ordem numa reprodução de teste; registrar no relatório os tempos antes das otimizações.

### Task 42: Um manifesto só
**Interfaces:** o manifesto da fase 1 segue para o motor; catálogo e manifesto em paralelo quando o filtro permite.
**Test:** exatamente 1 `playbackinfo` por faixa nova; manifesto expirado é buscado de novo.

### Task 43: Resolver fora da thread do motor
**Test:** com resolução lenta, Próxima e Parar respondem antes de ela terminar.

### Task 44: Resto do contexto com concorrência limitada
**Interfaces:** no máximo 4 resoluções de fundo, ordem da fila preservada.
**Test:** ordem preservada com respostas fora de ordem.

### Task 45: Cache de áudio
**Files:** criar `crates/engine/src/cache.rs`.
**Interfaces:** chave (faixa, qualidade), teto LRU, gravação atômica, só arquivo completo; filtro de conteúdo continua valendo.
**Test:** segunda reprodução sem rede; arquivo parcial nunca é usado; teto respeitado.

### Task 46: Cache nas Configurações e documento do Talune
**Files:** `pages/settings/`, criar `docs/reference/talune-lacunas.md`.
**Interfaces:** liga/desliga, 4 GB / 1 GB / 512 MB, limpar; documento a partir de r7 §6, conferindo os itens marcados como "verificar", com espaço para os itens do autor.
**Test:** mudar o teto apaga o excedente. BTS progressivo: só registrar a decisão com os números (R10).

## Onda 7 — vídeo (itens 10 e capa animada)

TidalFast: `src/tidal_engine/{hls,ts,video}.rs`, `src/video_player.rs`, `src/video_cover.rs`. Recon r5 §10, R8.

### Task 47: HLS e MPEG-TS
**Files:** `crates/engine/src/video.rs` e módulos novos.
**Interfaces:** demux para amostras H.264 com tempo e áudio AAC tocável pelo motor; recusa de DRM mantida.
**Test:** fixtures TS: contagem de amostras, PTS crescente, DRM recusado.

### Task 48: Decodificação H.264
**Files:** criar `crates/engine/src/h264.rs`; `flake.nix`.
**Interfaces:** `openh264` por `libloading` com a biblioteca do nixpkgs; sem ela, capa + aviso traduzido.
**Test:** decodifica um quadro de fixture; biblioteca ausente não quebra.

### Task 49: Quadros na tela de vídeo e no PiP
**Interfaces:** quadro sincronizado ao relógio do áudio, atrasado é descartado, decodificação parada com a vista fechada.
**Test:** escolha do quadro devido por relógio injetado.

### Task 50: Capa animada
**Interfaces:** `Album.video_cover` em loop mudo sobre a capa, se "Capas animadas" ligada.
**Test:** desligada ou sem decodificador, só a capa fixa.

## Encerramento

Revisão final do branch inteiro, `scripts/check.sh`, build, e roteiro de fumaça para o autor (itens 1–18). Merge só com o OK do autor (R12).
