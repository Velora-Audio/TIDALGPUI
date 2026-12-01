# Auditoria v1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fechar os 45 itens da auditoria v1 (reprodução, shell, páginas, coleção, configurações, texto).

**Architecture:** Três ondas. Onda 1: 8 lotes paralelos, cada um numa worktree isolada
(`.muse/worktrees/auditoria-v1-<lote>`, branch `auditoria/<lote>`) com arquivos disjuntos; tarefas
de um lote são sequenciais. Onda 2: tarefas que dependem de merges da onda 1. Onda 3: limpeza
global de texto/estilo (toca quase todo arquivo, por isso por último), partida por crate.
Cada lote é mesclado em `feat/auditoria-v1` pelo controlador.

**Tech Stack:** Rust 1.98, GPUI (`gpui-kit 0.11`), tokio, reqwest, symphonia, jiff; testes `cargo test -p <crate>`.

**Spec:** `docs/superpowers/specs/2026-11-30-auditoria-v1-design.md` (IDs A1–E7). Causas raiz com
`arquivo:linha`: `docs/recon/auditoria-v1/r1-reproducao.md` (B1–B6), `r2-shell.md` (C1–C9, A6),
`r3-paginas.md` (D1–D4; D5+ truncado), `r3b-paginas.md` (D5–D10), `r4-colecao-config.md`
(E1–E7, C10, B7), `r5-texto.md` (A1–A5).

## Global Constraints

- Faça só o que a tarefa pede; outros lotes editam outros arquivos em paralelo.
- Comentários novos em pt-BR, sem refs de ticket `(Tnn)`, sem "Onda/Fase/FIX", sem citar TidalFast.
- Texto de tela novo: constante em `crates/app/src/messages.rs` + entradas em `crates/app/assets/i18n/en.po` e `pt-BR.po` (os testes de `i18n` recusam texto literal e catálogo incompleto). Insira chaves novas ao lado de chaves relacionadas, nunca no fim do arquivo.
- Cores só por tokens do tema (`theme::tests::light_theme_uses_tokens_not_literals`).
- Sem dependência nova no `Cargo.toml` salvo quando a tarefa disser.
- Pacotes: `tidalgpui` (app), `tidalgpui-engine`, `tidalgpui-tidal`, `tidalgpui-model`, `tidalgpui-library`, `audio-out`, `desktop-platform`.
- Antes de commitar: `cargo fmt --all`, `cargo clippy -p <pacote> --all-targets -- -D warnings`, `cargo test -p <pacote>` verdes.
- Commits pt-BR `auditoria(<IDs>): <resumo>`.

## Review Focus

- Faixa hi-res longa (> 256 MiB) com rede lenta: 1.º som sem baixar tudo e sem estourar memória (Task 3/4).
- 429 em rajada com várias faixas na fila: nenhuma enxurrada de logs nem requisições durante o `Retry-After` (Task 2).
- Página rolada até o fim com o overlay da barra superior: cliques na busca/voltar/avatar continuam funcionando e não atravessam para o conteúdo (Task 8).
- Coleção vazia / offline com o chip "Offline" ligado: mostra vazio coerente, não some a página (Task 27).
- Troca rápida de aba (Home, artista) durante carregamento: a resposta da aba anterior não sobrescreve a atual (Tasks 20, 21).

---

## Onda 1

### Lote L1 — reprodução (`auditoria/l1-reproducao`)

### Task 1: B3 — parâmetros de playbackinfo em minúsculas

**Files:** Modify `crates/tidal/src/playback.rs` (query em ~36-40 e ~94-98; asserts ~187-189 e ~467).
**Interfaces:** nenhuma assinatura muda.

- [ ] Step 1: teste `playbackinfo_usa_parametros_minusculos` em `crates/tidal/src/playback.rs`: o TestServer captura o path da requisição de faixa e afirma `audioquality=`, `playbackmode=STREAM`, `assetpresentation=FULL` presentes e `audioQuality`/`playbackMode`/`assetPresentation` ausentes; idem vídeo com `videoquality=`.
- [ ] Step 2: `cargo test -p tidalgpui-tidal playbackinfo_usa` → FAIL.
- [ ] Step 3: trocar as chaves para minúsculas; atualizar os asserts antigos que travavam a caixa camel.
- [ ] Step 4: `cargo test -p tidalgpui-tidal` → PASS.
- [ ] Step 5: commit.

### Task 2: B6 — 429 sem enxurrada

**Files:** Modify `crates/app/src/downloads/job.rs`, `crates/app/src/downloads.rs`, `crates/tidal/src/api.rs` (se precisar expor o `Retry-After` no erro), `crates/engine/src/player.rs` (hold), `crates/app/src/player.rs` (dedupe de `resolve_one`); Test `crates/app/src/downloads/tests.rs`, `crates/engine/src/player_tests.rs`.
**Interfaces:** Produces: o erro de rate-limit carrega `retry_after: Option<Duration>` até `failed()` da fila.

- [ ] Step 1: testes: `rate_limit_obedece_retry_after_sem_enxurrada` (downloads/tests.rs: TestServer responde 429 com `Retry-After: 2` a 3 jobs; afirma que nenhum job reenvia antes de ~2 s e que a fila esperou o `Retry-After`, não a escada fixa 20 s); `resolve_concorrente_da_mesma_faixa_dedup` (app player tests: duas resoluções simultâneas do mesmo id geram 1 requisição de playbackinfo); `hold_desiste_apos_teto_de_tentativas` (engine: `Expired`/`RateLimited` repetidos param após 5 tentativas e pulam a faixa com aviso).
- [ ] Step 2: rodar → FAIL.
- [ ] Step 3: propagar `Retry-After` (job.rs ~186, downloads.rs ~1368) usando-o no lugar de `COOL_FIRST` quando presente; dedupe por id em `resolve_one` (mapa de futuros compartilhados ou `Shared`); teto `MAX_HOLD_RETRIES = 5` no hold (engine/player.rs ~2555); logs de 429 em `job.rs` viram `log::debug!` (um `warn!` por episódio de cooldown).
- [ ] Step 4: `cargo test -p tidalgpui -p tidalgpui-engine -p tidalgpui-tidal` → PASS.
- [ ] Step 5: commit.

### Task 3: B2 — MP4 em fluxo, sem teto por faixa

**Files:** Modify `crates/engine/src/decode.rs` (`MAX_MP4_BYTES`, `Mp4TooLarge`, leitura ~227-236), `crates/engine/src/source.rs` (`open_source` ~476, `Opened.reader` para HttpFile); Test `crates/engine/tests/decode.rs`.
**Interfaces:** Produces: `Fetch::get_range(&self, url: &str, range: std::ops::Range<u64>) -> Result<Vec<u8>, FetchError>` (implementado no fetcher real com header `Range`) e um leitor `RangeReader` (`Read + Seek`) sobre janelas de `get_range` em `crates/engine/src/source.rs`, usado pelo HttpFile; o `decode` de MP4 aceita `Read + Seek` sem `read_to_end`.

- [ ] Step 1: teste `mp4_grande_decodifica_em_fluxo` (tests/decode.rs): `Fetch` falso que conta bytes servidos sobre a fixture `tests/fixtures/long.mp4`; afirma 1.º PCM com menos de 25% dos bytes buscados e PCM final idêntico ao decode integral; e `mp4_acima_de_256mib_nao_e_recusado` (tamanho anunciado > 256 MiB via `Content-Length` falso, afirma que não retorna `Mp4TooLarge`).
- [ ] Step 2: rodar → FAIL.
- [ ] Step 3: implementar `get_range` + `RangeReader` (janela de 1 MiB, cache da última janela); `decode` MP4 sobre o leitor; remover `MAX_MP4_BYTES`/`Mp4TooLarge` por faixa (o teto de moov `MAX_MOOV_BYTES` fica); trim gapless lido do prefixo como hoje. `LocalFile` inalterado.
- [ ] Step 4: `cargo test -p tidalgpui-engine` → PASS.
- [ ] Step 5: commit.

### Task 4: B1 — clique→som rápido

**Files:** Modify `crates/app/src/player.rs` (fase 1 com filtro ~4684; resolver ~5002-5020), `crates/engine/src/source.rs` (BTS progressivo: tocar ao 1.º PCM usando o `RangeReader` da Task 3), `docs/recon/t41-medicao-latencia.md` (nota "estado após auditoria v1"); Test `crates/app/src/player/tests.rs`, `crates/engine/tests/decode.rs`.
**Interfaces:** Consumes: `RangeReader`/`get_range` da Task 3.

- [ ] Step 1: testes `primeiro_pcm_antes_do_arquivo_inteiro` (engine: `Fetch` libera o 1.º MiB e trava o resto; afirma que `load_first_pcm` retorna sem o resto chegar) e `filtro_ligado_sem_serializar_rtts` (app: TestServer com atraso de 200 ms por rota em catálogo e playbackinfo, filtro de conteúdo ligado; afirma resolução total < 350 ms, i.e. em paralelo) e `resolver_nao_reconfere_catalogo_com_manifesto_valido` (1 chamada de catálogo só).
- [ ] Step 2: rodar → FAIL.
- [ ] Step 3: BTS abre por `RangeReader` (sem `get_bytes` inteiro); fase 1 com filtro faz `tokio::join!` de catálogo+playbackinfo e aplica o filtro depois (descarta o manifesto se o filtro recusar); resolver pula a reconferência quando o manifesto da fase 1 está no `ManifestCache`.
- [ ] Step 4: `cargo test -p tidalgpui -p tidalgpui-engine` → PASS.
- [ ] Step 5: commit.

### Lote L2 — decoder H.264 e capa animada (`auditoria/l2-video`)

### Task 5: B4a — decoder H.264 real (openh264 via dlopen)

**Files:** Modify `crates/engine/src/h264.rs` (símbolos `Wels*` ~17-32, `decode` ~158-174); Test no mesmo arquivo (+ fixture `crates/engine/tests/fixtures/` pequena se não houver H.264, gerada por script e documentada no `NOTICE.md`).
**Interfaces:** Produces: `Decoder::load() -> Option<Decoder>` (lib carregada uma vez) e `Decoder::decode(&mut self, nal: &[u8]) -> Result<Option<Frame>, H264Error>` com `Frame { width: u32, height: u32, rgb: Vec<u8> }` preenchido.

- [ ] Step 1: teste `decodifica_quadro_h264_real` (com a lib presente no devShell `nix develop`: decodifica um access unit IDR conhecido e afirma `width/height` e `rgb.len() == w*h*3`); sem a lib, o teste pula com mensagem (não falha).
- [ ] Step 2: rodar → FAIL (`Unsupported`).
- [ ] Step 3: ligar `WelsCreateDecoder`, `DecodeFrameNoDelay`, `WelsDestroyDecoder` via `libloading`; converter YUV420 → RGB; conferir o soname do openh264 do nixpkgs (`ls $(nix eval --raw nixpkgs#openh264)/lib`) e ajustar `LIBRARY_NAMES`.
- [ ] Step 4: `cargo test -p tidalgpui-engine h264` → PASS.
- [ ] Step 5: commit.

### Task 6: B5 — capa animada pinta quadros

**Files:** Modify `crates/app/src/shell/now_playing.rs` (~1174-1222, `_overlay`), `crates/app/src/shell/now_playing/video_cover.rs` (cache do `Decoder::load`); Test em `crates/app/src/shell/now_playing/` (tests existentes do módulo).
**Interfaces:** Consumes: `Decoder`/`Frame` da Task 5.

- [ ] Step 1: teste `capa_animada_pinta_quadros`: gate ligado + uuid + decoder falso injetado que devolve 3 quadros → elemento `now-playing-cover-loop` presente e quadro avança; sem decoder → só a capa fixa.
- [ ] Step 2: FAIL.
- [ ] Step 3: baixar o mp4 do `loop_url` fora da UI, `split_annex_b`, decodificar para `RenderImage`s (640 px), pintar em loop sobre a fixa num timer de 1/fps; `decoder_present` usa um `OnceLock`.
- [ ] Step 4: `cargo test -p tidalgpui now_playing` → PASS.
- [ ] Step 5: commit.

### Lote L3 — shell: sidebar e topo (`auditoria/l3-topo`)

### Task 7: C1 + E1 — flyout da Coleção opaco e clique que não navega

**Files:** Modify `crates/app/src/shell/sidebar.rs` (~421-429, ~868-951, rail ~1495-1535); Test `crates/app/src/shell/sidebar/tests.rs`.

- [ ] Step 1: testes `collection_flyout_is_opaque_and_matches_player_bar` (fundo do `collection-flyout` == `player_bar_bg`) e `collection_label_click_opens_no_route` (clicar `nav-collection` e o item do rail não muda a rota e abre o flyout; Enter na linha abre o flyout; clicar `collection-flyout-{slug}` abre `Route::Collection` na seção).
- [ ] Step 2: FAIL.
- [ ] Step 3: `.bg(tidal.player_bar_bg)` no flyout; a âncora "Coleção" deixa de ter rota (`Option<Route>` em `nav_row`/`rail_row`), clique/Enter alternam o flyout.
- [ ] Step 4: `cargo test -p tidalgpui sidebar` → PASS.
- [ ] Step 5: commit.

### Task 8: C3 — barra superior em overlay

**Files:** Modify `crates/app/src/shell/mod.rs` (`Shell::render` ~1245-1270), `crates/app/src/shell/top_bar.rs` (só doc); Test `crates/app/src/shell/top_bar/tests.rs`.
**Interfaces:** Produces: `layout::HEADER_HEIGHT` continua a altura do overlay; a coluna de página recebe `pt(HEADER_HEIGHT)` e o elemento `top-bar-overlay` é `absolute top_0 left_0 right_0` dentro da coluna principal (não cobre o sidebar). Páginas que quiserem fundo sob a barra usam `-HEADER_HEIGHT` de margem (Task 30).

- [ ] Step 1: teste `top_bar_overlays_content_column`: `top-bar-overlay` existe, está sobre a coluna (mesmos bounds de topo), a página rolada tem conteúdo sob o retângulo do header, e clicar `top-bar-back` com conteúdo por baixo navega (o overlay ocupa o clique).
- [ ] Step 2: FAIL.
- [ ] Step 3: coluna `relative`; `TitleBar`+`TopBar`+banner offline num `v_flex().absolute()` com `.occlude()`; página com `pt(HEADER_HEIGHT)` dentro do scroll (o conteúdo rola por baixo).
- [ ] Step 4: `cargo test -p tidalgpui` → PASS.
- [ ] Step 5: commit.

### Task 9: D10 — capas nas buscas recentes

**Files:** Modify `crates/app/src/shell/top_bar.rs` (`render_recents` ~502-591, `recent_icon` ~945); Test `crates/app/src/shell/top_bar/tests.rs`.

- [ ] Step 1: teste `recent_searches_show_cover` (recente com cover → `recent-{i}-cover` com a URL; sem cover → placeholder).
- [ ] Step 2: FAIL. Step 3: espelhar `render_suggestion` com `cover_image(&item.cover, 32.0, item.kind == RecentKind::Artist, tidal)`; remover `recent_icon` se ficar sem uso.
- [ ] Step 4: PASS. Step 5: commit.

### Task 10: C8 + C9 — medir lentidão e mostrar a GPU

**Files:** Modify `crates/app/src/main.rs` (filtro de log padrão ~62), `crates/app/src/pages/store.rs` (só o ponto de entrada de `load_page`: temporizador), `crates/app/src/feed.rs` (temporizador da carga); Create `docs/gpu.md`; Test `crates/app/src/pages/store/tests.rs`.

- [ ] Step 1: teste `load_page_logs_elapsed_under_perf_target` (logger de teste captura uma linha `target: "tidalgpui::perf"` com rota e ms após `load_page`).
- [ ] Step 2: FAIL. Step 3: `log::info!(target: "tidalgpui::perf", "{rota} {ms} ms")` em `load_page` e na carga do feed; filtro padrão do env_logger = `warn,tidalgpui::perf=info,<módulo do gpui que loga "Selected GPU">=info` (descubra o caminho do módulo em `~/.cargo/registry/src/*/gpui-fast-wgpu-0.1.19/src/wgpu_context.rs`). `docs/gpu.md`: como ver a GPU no log, `ZED_DEVICE_ID=<hex>`, `DRI_PRIME=1`, `prime-run`, `VK_ICD_FILENAMES`, e por que a discreta pode cair em Wayland híbrido.
- [ ] Step 4: PASS. Step 5: commit.

### Lote L4 — shell: barra de reprodução (`auditoria/l4-barra`)

### Task 11: C2 — barra com fundo desfocado

**Files:** Modify `crates/app/src/shell/player_bar.rs` (~322-373), reutilizar `crates/app/src/shell/now_playing/backdrop.rs` (só torná-lo `pub(crate)` se preciso); Test `crates/app/src/shell/player_bar/tests.rs`.
**Interfaces:** Produces: `pub(crate) fn bar_background(preference: PlayerBackground, blurred: Option<&BlurredImage>) -> BarBackground` (Blur com imagem → imagem desfocada + véu `media::scrim`; sem imagem ou `Color` → `player_bar_bg`).

- [ ] Step 1: testes `bar_background_follows_preference` (unitário) e `player_bar_paints_blurred_cover` (UI: com Blur e capa preparada, existe `player-bar-blur`; com Color, não).
- [ ] Step 2: FAIL. Step 3: preparar o desfoque da capa atual fora da UI (mesmo pipeline/raio do now playing) quando a faixa muda; pintar atrás do conteúdo da barra; manter `.occlude()`.
- [ ] Step 4: PASS. Step 5: commit.

### Task 12: C4 — modal de qualidade na pílula

**Files:** Modify `crates/app/src/shell/quality_pill.rs`, `crates/app/src/shell/player_bar.rs`; Test `crates/app/src/shell/player_bar/tests.rs`.
**Interfaces:** Produces: `quality_options() -> [AudioQuality; 4]` (Low, High, Lossless, HiResLossless) e `quality_pill_button(id, quality, tidal)`; `quality_pill` original intacto.

- [ ] Step 1: testes `options_cover_every_tier_in_order` e `quality_modal_applies_choice` (clica `quality-pill-hit`, clica `quality-option-lossless` → `settings.tidal_quality == Lossless`, `Player::set_quality` chamado, modal fecha; `quality-modal-settings` abre `Route::Settings` na aba Reprodução se houver API de aba, senão só a rota — dizer no relatório).
- [ ] Step 2: FAIL. Step 3: modal ancorado `absolute` acima da pílula, fecha ao clicar fora/Esc; marca a qualidade pedida; título mostra a real.
- [ ] Step 4: PASS. Step 5: commit.

### Task 13: C5 — fila com capas e arraste nas duas listas

**Files:** Modify `crates/app/src/shell/queue_panel.rs`, `crates/app/src/player.rs` (só se faltar API para mover item de "Próximas"), `crates/engine/src/queue.rs` (idem); Test `crates/app/src/shell/queue_panel/tests.rs`, `crates/engine/src/queue.rs` tests.
**Interfaces:** Produces (se faltar): `Queue::reorder_upcoming(from: usize, to: usize) -> bool` no motor e `Player::reorder_upcoming` no app, respeitando a ordem embaralhada quando shuffle está ligado.

- [ ] Step 1: testes `queue_row_shows_album_cover` (linha e fantasma do arraste com `img` de `album.cover.url(160,160)`), `drag_reorders_next_up` (arrastar item 3 de "Próximas" para a posição 1 muda a ordem tocada) e unitário do motor para `reorder_upcoming` (com e sem shuffle).
- [ ] Step 2: FAIL. Step 3: capas via `queue_row_track`; `on_drag`/`on_drop` também em "Próximas"; indicador de alvo de drop.
- [ ] Step 4: `cargo test -p tidalgpui -p tidalgpui-engine` → PASS. Step 5: commit.

### Task 14: C6 — modo compacto com capa

**Files:** Modify `crates/app/src/shell/compact.rs` (~172-224); Create `crates/app/src/shell/compact/tests.rs` (declarar `#[cfg(test)] mod tests;`).

- [ ] Step 1: teste `compact_shows_current_cover` (faixa com capa → `compact-cover` com URL 320; sem faixa → placeholder).
- [ ] Step 2: FAIL. Step 3: `current_catalog_track()` → `cover.url(320,320)`, `img` `size_full` `ObjectFit::Cover` atrás do véu existente.
- [ ] Step 4: PASS. Step 5: commit.

### Lote L5 — álbum e playlist (`auditoria/l5-album`)

### Task 15: D2 + D3 — fundo atrás do herói e avatar do artista

**Files:** Modify `crates/app/src/shell/pages/cover_backdrop.rs`, `crates/app/src/shell/pages/album.rs` (~265-269, ~479-486), `crates/app/src/shell/pages/hero.rs` (~194-209, ~309-333), `crates/app/src/pages/store.rs` (rota Album ~1187-1197); Test nos módulos.
**Interfaces:** Produces: `pub fn over_backdrop(backdrop: Option<AnyElement>, content: AnyElement) -> AnyElement` em `cover_backdrop.rs` (contêiner relativo, fundo `absolute top_0`, conteúdo por cima).

- [ ] Step 1: testes `content_renders_over_backdrop` (o corpo começa no topo do fundo, não 450 px abaixo), `album_byline_falls_back_to_artist_picture` (álbum sem `picture` + artista com `picture` → `Hero.avatar` Some) e `byline_avatar_is_cropped_circle`.
- [ ] Step 2: FAIL. Step 3: `over_backdrop` no álbum (a playlist fica para a Task 17); store completa o artista sem `picture` com a chamada de artista já existente no cliente; `img` com `object_fit(Cover)`, contêiner `overflow_hidden` redondo; placeholder quando não houver foto.
- [ ] Step 4: PASS. Step 5: commit.

### Task 16: D4 + A5 — créditos

**Files:** Modify `crates/app/src/shell/pages/album_credits.rs` (~383-386, ~600-711), `crates/app/assets/i18n/pt-BR.po` e `pt-PT.po` (msgstr de `album.info-tab`); Test `album_credits.rs`, `crates/app/src/i18n/tests.rs`.

- [ ] Step 1: testes `credit_columns_capped_at_three` (largura 1500 → 3 colunas), `info_additional_credits_have_no_indent` e `album_info_tab_is_informacao_em_pt_br` (pt-BR "Informação", en "Info").
- [ ] Step 2: FAIL. Step 3: `pub const CREDIT_MAX_COLUMNS: usize = 3` + `.min(...)`; `credit_roles` sem `pl/pr` na aba Informação; msgstr "Informação" em pt-BR e pt-PT.
- [ ] Step 4: PASS. Step 5: commit.

### Task 17: D9 — playlist: fundo com blur do 1.º disco e trocar imagem

**Files:** Modify `crates/app/src/shell/pages/playlist.rs` (~327-421), `crates/app/src/shell/pages/cover_backdrop.rs` (só consumo), `crates/app/src/shell/dialogs.rs` (form de edição ~258-316), `crates/tidal/src/` (endpoint de capa, arquivo novo `playlist_cover.rs` se existir endpoint); Test nos módulos.

- [ ] Step 1: testes `playlist_blur_uses_first_track_cover` (capa própria X + 1.ª faixa com álbum Y → `BlurredCover` de Y, raio forte = o máximo já usado em `cover_backdrop`) e, se houver endpoint, `edit_playlist_uploads_image` (TestServer recebe o upload) + `edit_playlist_shows_image_field` (só em playlist própria).
- [ ] Step 2: FAIL. Step 3: `prepare_blurred` fora da UI ao carregar; `over_backdrop` da Task 15 também na playlist; ENDPOINT: procure em `labs/TidalFast/src/api` e na API do TIDAL (v2 `playlists/{id}` relationships/coverArt ou equivalente). Se não houver endpoint documentado, NÃO invente: implemente só o blur e reporte DONE_WITH_CONCERNS com a evidência da busca.
- [ ] Step 4: PASS. Step 5: commit.

### Lote L6 — artista, home, feed, compartilhar (`auditoria/l6-artista`)

### Task 18: C7 — modal de compartilhar e cabeçalho dos menus

**Files:** Create `crates/app/src/shell/share_sheet.rs`; Modify `crates/app/src/shell/mod.rs` (só `mod share_sheet;`), `crates/app/src/shell/track_menu.rs` (~58-59, ~308-320, ~774-814), `crates/app/src/shell/item_menu.rs` (~68, ~619-631, ~835-839), `messages.rs`/`.po` (chaves novas se faltarem: título "Share with anyone"/"Compartilhe com quem quiser", nota, "Copy"/"Copiar"); Test `crates/app/src/shell/track_menu/tests.rs` (+ testes do novo módulo).
**Interfaces:** Produces: `pub(crate) fn open_share_sheet(link: String, window: &mut Window, cx: &mut App)` — modal leve (largura 345) com título, nota que quebra linha, linha [ícone `link`] + botão Copiar (copia e mostra `LINK_COPIED`).

- [ ] Step 1: testes `share_sheet_text_wraps_inside` (nenhum filho de `share-sheet` mais largo que 345), `share_sheet_copy_writes_clipboard`, `item_menu_head_shows_cover` (álbum com capa → `img` 38 em `item-menu-head`; artista mantém glifo redondo).
- [ ] Step 2: FAIL. Step 3: implementar; track menu e item menu (Share/CopyLink) chamam `open_share_sheet`.
- [ ] Step 4: PASS. Step 5: commit.

### Task 19: D5 + A6 — botões do artista, setas dos carrosséis, ícone de editar

**Files:** Modify `crates/app/src/shell/pages/header.rs` (`round_button` ~70-114, `edit_button` ~265-270), `crates/app/src/shell/pages/artist.rs` (~239-315), `crates/app/src/shell/pages/cards.rs` (setas ~1215-1227 e `paged_row` ~1735-1741), `crates/app/src/shell/pages/explore.rs` (~193-277); Create `crates/app/assets/icons/pencil.svg` (glifo de lápis 24×24 no mesmo estilo de traço dos ícones vizinhos); Test nos módulos.
**Interfaces:** Consumes: `open_share_sheet` (Task 18).

- [ ] Step 1: testes `artist_action_buttons_are_small_translucent` (ícone 16–20 centralizado, sem `rounded_full` de 48, fundo token semitransparente), `shelf_arrows_disabled_without_overflow` (as duas setas existem; desabilitadas quando não há para onde rolar), `artist_share_opens_share_sheet`, `edit_button_resolves_existing_icon` (caminho resolve em `AppAssets`).
- [ ] Step 2: FAIL. Step 3: `round_button` vira botão compacto sem círculo com fundo semitransparente (token existente de superfície com alfa, ex. `surface_10`); setas sempre renderizadas com `.disabled(..)`; compartilhar → `open_share_sheet`; `edit_button` usa `icon("pencil", ..)`.
- [ ] Step 4: PASS. Step 5: commit.

### Task 20: D6 — abas Visão geral / Sobre no artista

**Files:** Modify `crates/app/src/shell/pages/artist.rs` (~126-131, ~402-495, ~757-759), `messages.rs`/`.po` (`artist.overview` "Overview"/"Visão geral", `artist.about-tab` "About"/"Sobre"); Test `artist.rs`.

- [ ] Step 1: teste `artist_about_tab_hides_bio_from_overview` (visão geral sem bio e sem Related; aba Sobre com bio completa + carrossel `artist-about-related`); `artist_tab_resets_on_artist_change`.
- [ ] Step 2: FAIL. Step 3: `enum ArtistTab { Overview, About }` no padrão de abas de `album_credits.rs` (sublinhado accent).
- [ ] Step 4: PASS. Step 5: commit.

### Task 21: D1 — Home com 3 abas

**Files:** Modify `crates/tidal/src/pages.rs` (~26-64), `crates/app/src/shell/pages/home.rs` (~87, ~334, ~424, ~660-680), `crates/app/src/pages/store.rs` (shelves por aba), `messages.rs`/`.po` (rótulo Uploads da home se faltar); Test `crates/tidal/src/pages.rs`, `home.rs`.
**Interfaces:** Produces: `TidalApi::home_tab(&self, feed: HomeFeed) -> Result<Vec<Shelf>, ApiError>` com `enum HomeFeed { Static, Editorial, Uploads }` → `home/feed/static|editorial|uploads`.

- [ ] Step 1: testes `home_tab_maps_editorial_and_uploads` (fake server com as 3 rotas) e `home_tabs_switch_feeds` (barra sempre visível com 3 abas; Uploads some com "Ocultar Uploads"; resposta atrasada da aba anterior não sobrescreve a atual).
- [ ] Step 2: FAIL. Step 3: implementar; carrega cada aba sob demanda e guarda no store.
- [ ] Step 4: PASS. Step 5: commit.

### Task 22: D7 — feed por semana

**Files:** Modify `crates/app/src/feed.rs` (~430-454), `crates/app/src/shell/pages/feed.rs` (~94-131), `messages.rs`/`.po` (`feed.this-week` "This week"/"Esta semana", `feed.last-week` "Last week"/"Semana passada"; remover `FEED_LAST_MONTH`); Test `feed.rs`.
**Interfaces:** Produces: `feed_group(date: &str, today: jiff::civil::Date) -> usize` (0 semana ISO atual, 1 anterior, 2 mesmo mês fora delas, 3 resto/sem data).

- [ ] Step 1: teste `weeks_group_as_this_last_month_and_older` com `today=2026-10-14`: `2026-10-13`→0, `2026-10-11`→1, `2026-10-05`→1, `2026-10-01`→2, `2026-09-30`→3, `""`→3; e `today=2026-11-02`: `2026-10-26`→1.
- [ ] Step 2: FAIL. Step 3: implementar; 4 grupos na página.
- [ ] Step 4: PASS. Step 5: commit.

### Task 23: D8 — cards de vídeo 16:9

**Files:** Modify `crates/app/src/shell/pages/cards.rs` (`CardView` ~704-714, `video_card` ~782-791, `cover_image` ~876-900, `card_element` ~907-956); Test `cards.rs`.

- [ ] Step 1: teste `video_card_renders_16_by_9` (largura 320 → thumb 320×180).
- [ ] Step 2: FAIL. Step 3: `CardView.wide: bool` (só `video_card` liga); altura `width * 9 / 16`.
- [ ] Step 4: PASS. Step 5: commit.

### Lote L7 — coleção (`auditoria/l7-colecao`)

### Task 24: E2 + E6 — "Músicas" única com filtro

**Files:** Modify `crates/app/src/shell/pages/collection.rs` (~123, ~315-382, ~965-1035), `crates/app/src/shell/mod.rs` (só onde as views são criadas, se a tabela única for injetada lá), `messages.rs` (`TRACKS_TITLE` en "Songs") + `.po` pt-BR "Músicas"; Test `crates/app/src/shell/sidebar/tests.rs` ou `library_tests.rs`.

- [ ] Step 1: testes `liked_songs_and_collection_tracks_share_one_table` (mesma entidade; filtro digitado num lado reflete no outro) e `collection_songs_section_filters_by_title_artist_album` (pill "Músicas"/"Songs").
- [ ] Step 2: FAIL. Step 3: uma `Entity<TrackTable>` com `enable_filter(FILTER_TRACKS)` + `enable_sorting`, passada às duas views; só o cabeçalho difere. Aproveite `library::track_view` do patch `.superpowers/sdd/2026-11-30-auditoria-v1/salvage/muse-prev-313bda780291.patch` se servir.
- [ ] Step 4: PASS. Step 5: commit.

### Task 25: E3 — vídeos favoritos na coleção

**Files:** Modify `crates/tidal/src/collection.rs` (novo `favorite_videos`), `crates/app/src/library.rs` (`video_view`), `crates/app/src/shell/pages/collection.rs` (`fetch_grids` ~458-500, seção Videos ~554, `videos_blank`), fixture `crates/tidal/tests/fixtures/favorite_videos.json` (nova, captura sintética no formato da API); Test `crates/tidal`, coleção.
**Interfaces:** Produces: `TidalApi::favorite_videos(&self, offset: u32, limit: u32) -> Result<Page<model::Video>, ApiError>`.

- [ ] Step 1: testes `favorite_videos_page` e `collection_videos_grid_shows_favorites` (cards `video_card` abrem `Route::Video`).
- [ ] Step 2: FAIL. Step 3: implementar no padrão dos outros favoritos.
- [ ] Step 4: PASS. Step 5: commit.

### Task 26: E4 — grid de perfis

**Files:** Modify `crates/app/src/shell/pages/cards.rs` (`collection_grid` ~616-651), `crates/app/src/shell/pages/collection.rs` (`artist_card` ~888-903); Test coleção.
**Interfaces:** Produces: `collection_grid` aceita largura mínima de card; perfis usam `PROFILE_CARD_MIN: f32 = 212.0` com colunas = `floor((largura + gap) / (212 + gap))`, cards redondos esticados à largura da coluna.

- [ ] Step 1: teste `collection_artists_grid_uses_responsive_round_cards` (largura 1000 → 4 colunas; capa redonda; nome centralizado).
- [ ] Step 2: FAIL. Step 3: implementar. Step 4: PASS. Step 5: commit.

### Task 27: E5 + E7 — Salvar para mais tarde com vídeos e chip Offline

**Files:** Modify `crates/app/src/shell/pages/save_later.rs` (~5-84, ~216-222), `crates/app/src/library.rs` (`offline_view`), `crates/app/src/shell/pages/collection.rs` (chip por seção), `messages.rs`/`.po` (`collection.offline` "Offline", `collection.offline-count` "{count} offline"/"{count} offline"); Test `library/tests.rs`, coleção, save_later.
**Interfaces:** Produces: `library::offline_view<'a, T>(items: &'a [T], downloaded: impl Fn(&T) -> bool) -> Vec<&'a T>`; predicado de baixado via `DownloadStore` (faixa baixada / álbum com todas as faixas baixadas / playlist espelhada).

- [ ] Step 1: testes `save_for_later_shows_videos_tab`, `offline_view_keeps_only_downloaded_items`, `collection_offline_chip_filters_each_section` (liga chip → só o baixado + "1 offline"; desliga → tudo; seção sem baixados → vazio explicativo, não a página offline).
- [ ] Step 2: FAIL. Step 3: implementar; estado do chip por seção na view (não persistido).
- [ ] Step 4: PASS. Step 5: commit.

### Lote L8 — configurações (`auditoria/l8-config`)

### Task 28: C10 + B7 — configurações reorganizadas

**Files:** Modify `crates/app/src/shell/pages/settings/mod.rs` (`sections_of` ~289-330, `section_rows` ~387-571), `settings/playback.rs` (extrair `quality()` e o bloco de conteúdo), `settings/appearance.rs` + `settings/language.rs` (fundir idioma em Aparência), `crates/model/src/quality.rs` (opcional: `AudioQuality::ALL` do patch `salvage/muse-prev-74c04df8b951.patch`, sem o reordenamento de campos do `settings.rs`); Test `settings/tests.rs`.
**Interfaces:** Produces: ordem final — Reprodução: `quality` (Qualidade de áudio), `content` (Permitir explícito, IA, Bloqueados), `video`, `playback` (neste computador), `audio` (dispositivo); Geral: `appearance` (com idioma/zoom), `window`, `advanced`; Downloads e Conta/Sobre inalterados. Se existir `set_tab`, expor `pub(crate) fn open_settings_tab(tab: SettingsTab, cx)` para a pílula de qualidade.

- [ ] Step 1: testes `playback_quality_is_first_section`, `explicit_toggle_visible_on_playback_tab_without_search`, `language_lives_inside_appearance`, e a busca existente (`…/tests.rs:667-734`) segue verde.
- [ ] Step 2: FAIL. Step 3: reordenar e quebrar seções sem reescrever o conteúdo das linhas.
- [ ] Step 4: `cargo test -p tidalgpui settings` → PASS. Step 5: commit.

---

## Onda 2 (base = `feat/auditoria-v1` após merge da onda 1)

### Lote L9 — vídeo HLS (`auditoria/l9-hls`)

### Task 29: B4b — clipe HLS toca com som e imagem

**Files:** Modify `crates/model/src/video.rs` (~21), `crates/tidal/src/dto/playback.rs` (~90-123), `crates/engine/src/source.rs` (`ManifestSpec::Video` ~46, braço vídeo ~499-557), `crates/engine/src/video.rs` (~47, ~344-401), `crates/engine/src/ts.rs`, `crates/engine/src/player.rs` (canal de quadros), `crates/app/src/player.rs` (`video_manifest_spec` ~4795), `crates/app/src/shell/pages/video.rs` (`VideoView` ~139, `VideoPip` ~52); Test `crates/engine/src/video.rs`, `video.rs` da página.
**Interfaces:** Consumes: `Decoder`/`Frame` (Task 5). Produces: `ManifestSpec::Video { mpd: Option<String>, hls_master: Option<String>, .. }`; `Player::video_frames() -> Option<Receiver<Frame>>` (quadros com PTS) consumido pela página.

- [ ] Step 1: teste `hls_toca_som_e_entrega_quadro` (mestre + mídia sintéticos com 2 segmentos TS, `Fetch` falso; afirma PCM + ≥ 1 `Frame` com a altura da variante e relógio de vídeo nunca à frente do áudio) e `video_view_paints_frames` (página com receptor falso pinta `video-frame`); DRM (EXT-X-KEY) continua recusado antes de baixar segmentos.
- [ ] Step 2: FAIL. Step 3: mestre → variante por `VideoQuality::max_height` → mídia → segmentos; demux TS: áudio para o anel, PES de vídeo para o `Decoder`; quadros no relógio do áudio (`AvClock`).
- [ ] Step 4: `cargo test -p tidalgpui -p tidalgpui-engine` → PASS. Step 5: commit.

### Lote L10 — fundo sob a barra (`auditoria/l10-fundo`)

### Task 30: D9c — fundo do álbum e da playlist sob a barra superior

**Files:** Modify `crates/app/src/shell/pages/cover_backdrop.rs` (`over_backdrop`); Test `cover_backdrop.rs`.
**Interfaces:** Consumes: overlay da Task 8 (`HEADER_HEIGHT`, coluna com `pt`), `over_backdrop` (Task 15).

- [ ] Step 1: teste `backdrop_extends_under_top_bar` (no álbum e na playlist, o topo de `cover-backdrop` coincide com o topo da coluna — atrás do `top-bar-overlay` — e não invade o sidebar).
- [ ] Step 2: FAIL. Step 3: fundo com `top(-HEADER_HEIGHT)` e altura somada. Step 4: PASS. Step 5: commit.

---

## Onda 3 — texto e estilo (base = após onda 2)

Regra de corte de comentários (A1), igual nas três tarefas: remover `(Tnn)`, `Onda/Fase/FIX-GAP`,
`r7 §n`, `etapa n`, "ruling", "paridade", narração do que se fazia antes, doc de constante que só
repete nome+valor, aberturas genéricas. Manter invariantes não óbvios, porquês de API (códigos HTTP,
campos), segurança. Reescrever "como o TidalFast faz X" como fato da API do TIDAL. Nenhuma mudança
de comportamento: a suíte deve passar sem alterar asserts (exceto os nomeados).

### Task 31: A1 + A2 — crates sem UI

**Files:** `crates/{tidal,model,engine,library,audio-out,desktop-platform}/**`, `THIRD-PARTY.md`. Partida: aplicar `.superpowers/sdd/2026-11-30-auditoria-v1/salvage/muse-prev-cded6512cb01.patch` só nos arquivos destes crates + `THIRD-PARTY.md` (descartar os `docs/superpowers/plans/2026-12-01-*`).

- [ ] Step 1: `rg -ni 'tidalfast' crates/{tidal,model,engine,library,audio-out,desktop-platform}` e `rg -n '\(T[0-9]+\)' ...` como linha de base no relatório.
- [ ] Step 2: limpar. `THIRD-PARTY.md` lista os arquivos portados (de todos os crates, inclusive app e `.po`) sob o crédito MIT, e fixtures da API como capturas do TIDAL. `crates/engine/tests/fixtures/NOTICE.md` fica.
- [ ] Step 3: greps zerados (exceto NOTICE.md); `cargo test -p tidalgpui-tidal -p tidalgpui-model -p tidalgpui-engine -p tidalgpui-library -p audio-out -p desktop-platform` → PASS; clippy.
- [ ] Step 4: commit.

### Task 32: A1 + A2 — app fora de `shell/`

**Files:** `crates/app/src/**` exceto `crates/app/src/shell/**`; `crates/app/assets/i18n/*.po` (cabeçalhos "Semeado de … TidalFast" → removidos; a proveniência fica no `THIRD-PARTY.md`). NÃO tocar a chave `ABOUT_CREDIT` (Task 33).

- [ ] Step 1: grep de base. Step 2: limpar. Step 3: greps zerados nesses caminhos; `cargo test -p tidalgpui` → PASS; clippy. Step 4: commit.

### Lote L13 — shell (`auditoria/l13-shell-texto`), Tasks 33 → 34 em sequência

### Task 33: A1 + A2 — `crates/app/src/shell/**`

**Files:** `crates/app/src/shell/**`; `ABOUT_CREDIT` removido de `messages.rs`, `en.po`, `pt-BR.po`, `settings/about.rs` e do índice de busca `settings/mod.rs`; renomear `settings_frame_matches_tidalfast` → `settings_frame_layout`, `settings_sections_follow_tidalfast` → `settings_sections_order`, `downloads_and_about_sections_follow_tidalfast` → `downloads_and_about_sections_order`; ajustar `about_shows_logo_version_credit_and_buttons` (sem a linha de crédito; renomear para `about_shows_logo_version_and_buttons`).

- [ ] Step 1: grep de base. Step 2: limpar. Step 3: `rg -ni tidalfast crates/` só em `NOTICE.md`; `rg -n '\(T[0-9]+\)' crates/` vazio; `cargo test -p tidalgpui` → PASS. Step 4: commit.

### Task 34: A3 + A4 — maiúsculas espaçadas e botões pill

**Files:** `crates/app/src/theme/tokens.rs` (`radius`, `TextStyle`), `crates/app/src/shell/mod.rs` (`with_text_style` ~145-152), `crates/app/src/shell/quality_pill.rs`, e os `Button::new`/divs clicáveis sem raio listados em r5 §A4; Test `crates/app/src/theme/tests.rs`.
**Interfaces:** Produces: `radius::PILL` (= `FULL`); `with_text_style` aplica o tracking quando `uppercase`.

- [ ] Step 1: verificar se o GPUI do projeto (`gpui-fast 0.1.19` / `gpui-kit 0.11`, em `~/.cargo/registry/src`) tem letter-spacing em `TextStyle`/`TextRun`. Se tiver: ligar `letter_spacing` dos tokens em `with_text_style` e subir `CAPITAL_DEMI` 1.2→1.5, `HEADING_5` 0.6→0.8, rótulo da pílula 0.96→1.1. Se NÃO tiver: `pub fn tracked_caps(text: &str) -> String` em `theme` que intercala U+200A entre letras (não em espaços) e usar nos 10 pontos de `.to_uppercase()` de r5 §A3.
- [ ] Step 2: testes `caps_tracking_orders_with_size` e (se helper) `tracked_caps_inserts_hair_space_between_letters`; `every_button_is_pill` não é testável por árvore — use grep de vedação: nenhum `Button::new(` sem `.rounded(` / `rounded_full()` até o `;` em `crates/app/src/shell`.
- [ ] Step 3: `radius::PILL` em todos os botões e chips clicáveis; superfícies mantêm raio. `cargo test -p tidalgpui` → PASS (testes que comparam texto maiúsculo usam o helper).
- [ ] Step 4: commit.

---

## Finalização (controlador)

- Merge de cada lote em `feat/auditoria-v1` ao fim da onda; conflitos resolvidos pelo controlador e suíte inteira rodada após cada merge.
- Revisão final da branch inteira (superpowers `final-review.md`), uma onda de correção.
- `scripts/check.sh` verde; limpar worktrees `.muse/worktrees/*` (as da tentativa anterior e as deste plano) e branches `auditoria/*` mescladas.
- superpowers:finishing-a-development-branch.

---

## Onda 4 — pedidos do autor durante a execução (base = integração após a correção final)

Origem: conversa de 2026-12-01 registrada no ledger (`.superpowers/sdd/2026-11-30-auditoria-v1/progress.md`) e o levantamento `docs/recon/auditoria-v1/r7-talune-banco-cache.md`. O Talune é código do autor: pode ser portado sem questão de licença (não citar TidalFast em código).

### Task 35: B1/B2 — portar o streaming do Talune (BTS e DASH)

**Files:** Modify `crates/engine/src/source.rs` (`RangeReader`, `open_source`, `open_dash_segments`), `crates/engine/src/decode.rs` (só se o leitor mudar de tipo); Create `crates/engine/src/stream/` se fizer sentido espelhar o Talune; Test `crates/engine/tests/decode.rs`, `crates/engine/src/player_tests.rs`. Referência: `/home/gusmunix/Developer/Velora Audio/talune-core/crates/talune-playback/src/stream/{fetch.rs,reader.rs,decode.rs,mp4.rs,mod.rs}` e `resolver.rs`.
**Interfaces:** Consumes: `Fetch::get_range`/`get_bytes`, `CachingFetch` do app (a gravação no cache por janelas contíguas tem de continuar funcionando — teste `cache_bts_guarda_com_pedacos_desalinhados` segue verde). Produces: um leitor progressivo `Read + Seek` alimentado por uma thread de busca que pede segmentos à frente (canal limitado como o `mpsc(3)` do Talune, teto por segmento 64 MiB) — o decoder nunca espera a rede a cada leitura; o mesmo leitor serve BTS (janelas de `Range`) e DASH (segmentos do MPD, sem `read_to_end` do arquivo todo — absorve o achado F1.8).

- [ ] Step 1: testes `bts_busca_a_frente_sem_bloquear_o_decoder` (Fetch falso com 50 ms por requisição: o 1.º PCM sai após ≤ 2 requisições e as seguintes acontecem enquanto o decoder consome; nº total de requisições para 8 MiB ≤ 10), `dash_toca_sem_montar_tudo` (MPD com 20 segmentos: 1.º PCM com ≤ 3 segmentos buscados; memória do leitor limitada ao canal), `seek_reinicia_a_busca_no_alvo`, `troca_de_faixa_cancela_a_thread_de_busca`.
- [ ] Step 2: FAIL. Step 3: portar o desenho (fetcher em thread + canal + leitor por segmentos; `trim_from_init` para gapless). Step 4: `cargo test --workspace` PASS. Step 5: commit.

### Task 36: cache de capas estáticas e animadas sem flash

**Files:** Create `crates/app/src/image_cache.rs` (ou `crates/library/src/images.rs` se encaixar melhor); Modify `crates/app/src/shell/pages/cards.rs` (`cover_image` e afins), os usos de capa em `shell/` (barra, fila, now playing, compacto, recentes, herói, fundos desfocados), `crates/app/src/shell/now_playing/video_cover.rs` (mp4 da capa animada), `crates/app/src/settings.rs` + `shell/pages/settings/` (Armazenamento: uso, teto, limpar), `messages.rs`/`.po`; Tests ao lado. Referência de desenho: `r7-talune-banco-cache.md` §4 (Talune `images.rs`, `cover_cache.rs`, `videos.rs`).
**Interfaces:** Produces: `ImageCache::get(url) -> Option<PathBuf>` síncrono (cache-first), `ImageCache::fetch(url)` assíncrono que grava; arquivos por `sha256(url_canônica)`; a capa é SEMPRE baixada na resolução máxima servida (1280×1280; mp4 na maior disponível) e os tamanhos menores pedidos pela UI saem desse arquivo; orçamento 1/3 fixas + 2/3 mp4; `evict(keep)` poupa o recém-gravado; `touch` no read (LRU real); teto por entrada + allowlist de content-type; versões desfocadas também em cache.

- [ ] Step 1: testes `capa_em_cache_pinta_no_primeiro_quadro` (cache quente → `img` com caminho local no 1.º render, sem placeholder), `capa_baixa_uma_vez_na_resolucao_maxima` (pedidos de 160 e 640 da mesma capa → 1 requisição, URL 1280), `lru_poupa_recem_gravado_e_toca_no_read`, `mp4_nao_expulsa_capas_fixas`, `limpar_cache_nas_configuracoes`.
- [ ] Step 2: FAIL. Step 3: implementar; prefetch da capa da próxima faixa da fila e dos cards visíveis. Step 4: PASS. Step 5: commit.

### Task 37: aceleração por GPU dedicada (ligada por padrão)

**Files:** Modify `crates/app/src/settings.rs` (`prefer_discrete_gpu: bool`, default `true`), `crates/app/src/main.rs` (aplicar antes do init do GPUI: em Linux `DRI_PRIME=1` quando não definido pelo usuário, e seleção do adaptador discreto do wgpu; log do adaptador efetivo e de FPS médio a cada 10 s sob `tidalgpui::perf`), `shell/pages/settings/` (linha "Aceleração por GPU dedicada" em Geral › Avançado, com aviso "requer reiniciar"), `messages.rs`/`.po`, `docs/gpu.md`; Tests.
**Interfaces:** se a dedicada falhar ao configurar a superfície, o app volta para a seleção padrão (integrada) e mostra aviso uma vez.

- [ ] Step 1: testes `gpu_dedicada_ligada_por_padrao`, `gpu_pref_aplica_env_antes_do_init` (função pura que monta o ambiente a partir das configurações e do ambiente atual; não sobrescreve `DRI_PRIME` do usuário), `desligar_gpu_dedicada_nao_define_env`, `fps_logger_calcula_media`.
- [ ] Step 2: FAIL. Step 3: implementar. Step 4: PASS. Step 5: commit.

### Task 38: banco local e caches no padrão do Talune (R7-1..R7-7)

**Files:** conforme o "Mapa de arquivos" de `docs/recon/auditoria-v1/r7-talune-banco-cache.md` (`crates/library/src/{db,favorites,listens,downloads}.rs`, `crates/app/src/queue_session.rs`, `crates/app/src/play_report.rs`, `crates/engine/src/player.rs` prefetch). Excluir o item de capas (Task 36).

- [ ] Step 1: um teste por item R7: `sync_parcial_nao_apaga_colecao` (R7-1), `listens_podados_no_teto` (R7-2), `fila_restaurada_normaliza_indices` (R7-3), `downloads_reconciliam_com_o_disco` (R7-4), `scrobble_offline_vai_para_outbox_com_backoff` (R7-5, se o play_report não tiver), `busca_local_nos_favoritos_offline` (R7-6), `prefetch_a_30s_inclui_capa` (R7-7).
- [ ] Step 2: FAIL. Step 3: implementar. Step 4: PASS. Step 5: commit por item.
