# R1 — Reprodução / engine (auditoria v1)

Recon somente-leitura. Base: worktree `feat/auditoria-v1` (TidalGPUI, Rust+GPUI).
Referências: TidalFast em `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast`,
Talune em `/home/gusmunix/Developer/Velora Audio/talune-core` e `talune-audio`,
levantamentos `docs/recon/`, `docs/reference/`, `docs/superpowers/specs/`.
Nenhum arquivo de código foi editado; sem `cargo build/test`.

Convenção: `arquivo:linha` na base auditada, salvo prefixo `talunecore:`,
`tidalfast:` ou `audio:` (talune-audio) explícito.

### B1 — Play lento: clique→primeiro som vs Talune

- Pedido do autor: "Ainda acho lenta o play da música (o Talune resolve muito mais rápido, houve uma spec que discorda mas eu noto. Revisa de novo." e "Tá muito ruim a reprodução... Clona o TaluneCore".
- Estado atual: clique→som no TidalGPUI hoje, por spans (`crates/engine/src/latency.rs`):
  clique `crates/app/src/player.rs:919` (play de contexto; clique simples em `:1146`, `f1_spawn` em `:1183`)
  → `f1_local_store` em `crates/app/src/player.rs:4639`
  → sem filtro: catálogo + playbackinfo EM PARALELO via `tokio::join!` em `crates/app/src/player.rs:4650`
  (`f1_track_get` `:4654`, `f1_filter` `:4656`, `f1_playbackinfo` `:4658`)
  → manifesto guardado p/ uso único em `crates/app/src/player.rs:4286` (`finish_online_resolve`)
  → `f1_load_send` em `crates/app/src/player.rs:1223`
  → motor: `begin_track_at` em `crates/engine/src/player.rs:1318` só ancora;
  resolve sai numa `thread::spawn` em `crates/engine/src/player.rs:1378`, volta como
  `Msg::ResolveDone` em `:1381`, `engine_resolve` em `:1400`
  → `open_source` BTS baixa o ARQUIVO INTEIRO em `crates/engine/src/source.rs:476`
  (`get_bytes`), `load_first_byte` em `:635`, `decode` do MP4 carrega tudo em
  `crates/engine/src/decode.rs:228` (`take(MAX+1).read_to_end`)
  → `load_first_pcm` em `crates/engine/src/source.rs:399` (via `become_streaming` em `:394`)
  → anel de 3 s em `crates/engine/src/ring.rs:37` (`capacity: 3 * rate * frame`)
  → saída abre SÓ no 1.º PCM em `crates/engine/src/player.rs:2149` (`activate_current`,
  `ensure_output`; span `output_open_start` em `:2171`), `first_write` em `:2762`.
  T41 mediu (rede local, fixture pequena, saída falsa): clique→`started_ui` ≈ 6,7 ms
  (`docs/recon/t41-medicao-latencia.md:57`).
- Causa raiz / lacuna: o número da T41 não mede o caso do autor. O gargalo em WAN é
  `get_bytes` inteiro-antes-do-1.º-PCM (`source.rs:476` + `decode.rs:228`): o Δ vira o
  tamanho da faixa (a própria T41 admite em `:78`). Com filtro de conteúdo ligado o caminho
  volta a ser SERIAL (track, depois playbackinfo em `crates/app/src/player.rs:4684`, mais
  reconferência de catálogo no resolver em `:5020`), e expirado resolve de novo na rede.
  A "spec que discorda" é a R10 (`docs/superpowers/specs/2026-11-29-paridade-tidalfast-design.md:107`,
  "BTS progressivo só depois de medir a latência") + `docs/reference/talune-reproducao-rapida.md:82`
  (§1.5: progressivo "não aproveitado — futuro"): adiou-se exatamente o trecho que dói em WAN.
- Referência: Talune resolve no runtime e consome por canal (`talunecore: crates/talune-player/src/player.rs:946`
  `spawn_track`, `:973` `poll_loads`, `:500` `NextSlot`, `:1184` `maybe_preload`); UM manifesto
  por faixa (`talunecore: crates/talune-playback/src/lib.rs:19`); fetcher→decoder em canal mpsc(3)
  (`talunecore: crates/talune-playback/src/stream/fetch.rs:120`) com `SegmentReader` como `Read`
  progressivo (`talunecore: crates/talune-playback/src/stream/reader.rs:17`); decoder em thread
  (`talunecore: crates/talune-playback/src/stream/decode.rs:516` `spawn_decoder`); dois modos
  (`talunecore: crates/talune-playback/src/stream/mod.rs:17` `StreamMode`, `Buffered`×`Streaming`
  em `resolver.rs:114`); trim do moov só do init (`talunecore: crates/talune-playback/src/stream/mp4.rs:66`
  `trim_from_init`). TidalFast igual: bytes offline→cache→stream (`tidalfast: src/tidal_engine/decode.rs:858`),
  spill em arquivo ao chegar (`tidalfast: src/tidal_engine/decode.rs:490`), nunca tudo em RAM.
- Mudança proposta (ordem de impacto): 1) BTS progressivo: `Fetch::get_range` com `Range`
  de verdade no `TidalFetcher` + leitor `Read` sobre segmentos (espelho de `SegmentReader`) em
  `crates/engine/src/source.rs`, `decode` passando a aceitar `Read` sem `take().read_to_end()`
  em `crates/engine/src/decode.rs:227`; 2) com filtro ligado, paralelizar catálogo+playbackinfo
  como o `allows_all` já faz (`crates/app/src/player.rs:4650`), aplicando o filtro depois;
  3) eliminar a reconferência de catálogo no resolver quando o manifesto da fase 1 vale
  (`crates/app/src/player.rs:5002`, ramo `:5011`); 4) manter saída aberta entre faixas de mesmo
  formato (hoje abre no 1.º PCM, `crates/engine/src/player.rs:2149`).
- Teste que prova: `primeiro_pcm_antes_do_arquivo_inteiro` em `crates/engine/tests/decode.rs`:
  `Fetch` que libera o 1.º segmento e trava o resto; afirma `load_first_pcm < load completo`
  (ou: 1.º chunk sai com < 10% dos bytes buscados). E `filtro_ligado_sem_serializar_rtts`
  em `crates/app/src/player/tests.rs`: TestServer com atraso por rota, afirma mesma ordem de
  spans do caminho `allows_all`.
- Tamanho: G   ·  Arquivos tocados: `crates/engine/src/source.rs`, `crates/engine/src/decode.rs`, `crates/engine/src/player.rs`, `crates/engine/src/ring.rs`, `crates/app/src/player.rs`, `crates/tidal/src/download.rs`
- Dúvida para o autor: prefere o som começar com buffer mínimo (~200 ms) mesmo sob risco de
  micro-corte em rede instável, ou manter folga maior? Recomendo: mínimo + hold atual (2 s→15 s)
  cobre a instabilidade, como no TidalFast.

Onde `docs/recon/t41-medicao-latencia.md` e `docs/reference/talune-reproducao-rapida.md` estão
ERRADOS ou incompletos: a T41 descreve baseline PRÉ-T42–T44 como se fosse o estado atual
(manifesto duplo serial `:68`, motor bloqueado `:72`, fase 2 serial `:73`) — o código já tem
`join!` (`player.rs:4650`), resolve fora da thread (`engine/player.rs:1378`) e fase 2
concorrente (`app/player.rs:4309`), tudo "aproveitado" no doc Talune (§1.1–1.4). A T41 só mede
BTS pequeno + saída falsa + filtro desligado: não mede filtro ligado (serial), DASH, seek,
re-resolve de expirado, nem ALSA real (o H5 dela segue pendente, `:75`). O `first_write`
26,9 ms é artefato do `PacingOutput`, como o próprio doc admite (`:61`).

### B2 — Hurricane: "arquivo MP4 grande demais para decodificar em memória"

- Pedido do autor: "Não consegui tocar Hurricane: 'Decodificação: arquivo MP4 grande demais para decodificar em memória' (Talune nunca sofreu)".
- Estado atual: a mensagem sai de `crates/engine/src/decode.rs:72` (`DecodeError::Mp4TooLarge`,
  teto `MAX_MP4_BYTES = 256 MiB` em `crates/engine/src/decode.rs:31`), armado em
  `crates/engine/src/decode.rs:230` após `.take(MAX+1).read_to_end()`. Todo MP4 passa por
  ele: BTS via `open_source` (`crates/engine/src/source.rs:476`, arquivo inteiro do
  `get_bytes`) e cópia local DASH-montada (`crates/engine/src/source.rs:486`, mesmo `decode`).
  Qualquer codec não-FLAC vira `Container::Mp4` (`crates/app/src/player.rs:4783`,
  `container_of`). O erro vira `LoadError::Permanent` ("decodificação: …") em
  `crates/engine/src/source.rs:607` — pula a faixa, nunca segura. Memória real é ~2× o
  arquivo (`Vec` do fetch + `Vec` do decode + `Cursor`).
- Causa raiz / lacuna: MP4 exige `Seek` para o symphonia, e o atalho foi "ler tudo".
  Nenhuma faixa realista precisaria disso: o `moov` (onde está o corte gapless `elst`/`iTunSMPB`)
  cabe no init/pequeno prefixo — o próprio `mp4::trim_from_bytes` em
  `crates/engine/src/decode.rs:236` só precisa dos primeiros bytes + duração.
- Referência: Talune nunca carrega o MP4 inteiro — `SegmentReader` entrega `Read`
  progressivo sobre o canal fetcher→decoder (`talunecore: crates/talune-playback/src/stream/reader.rs:17`,
  canal em `fetch.rs:120`) e o trim sai só do init (`talunecore: .../stream/mp4.rs:66`
  `trim_from_init`; arquivo local via `trim_from_path` em `:40`). Teto por SEGMENTO
  (`talunecore: .../stream/fetch.rs:14`, 64 MiB), nunca por faixa. TidalFast igual:
  spill em arquivo à medida que chega (`tidalfast: src/tidal_engine/decode.rs:490`).
- Mudança proposta: em `crates/engine/src/source.rs`, `Opened.reader` para HttpFile passa a
  ser leitor progressivo (`get_range` por janelas, como o `DashReader` já é); em
  `crates/engine/src/decode.rs`, `Container::Mp4` lê `moov` do prefixo (reusar
  `mp4::trim_from_*` sobre init+primeiros segmentos) e remove o `take(MAX+1)`/`Mp4TooLarge`
  (ou mantém o teto só como guarda de prefixo, ex. 16 MiB como `MAX_MOOV_BYTES` em `:550`).
  `LocalFile` continua direto (já é `File` com `Seek`).
- Teste que prova: `mp4_grande_decodifica_em_fluxo` em `crates/engine/tests/decode.rs`:
  MP4 sintético > 256 MiB (ou `Fetch` que conta bytes lidos) afirma 1.º PCM com fração
  minoritária buscada e fim idêntico ao decode integral (comparar contra fixture
  `crates/engine/tests/fixtures/long.mp4`).
- Tamanho: M   ·  Arquivos tocados: `crates/engine/src/decode.rs`, `crates/engine/src/source.rs`, `crates/engine/tests/decode.rs`
- Dúvida para o autor: qual o id/duração/qualidade da "Hurricane"? Se for BTS AAC comum
  (< 30 MB), o 256 MiB jamais armaria — e a causa real seria outra (ex. manifesto trocado
  ou download corrompido). Recomendo confirmar o id antes de implementar.

### B3 — "missing parameter playbackmode"

- Pedido do autor: "Não é possível tocar 1 música: missing parameter playbackmode, missing...".
- Estado atual: TODO playback de faixa e vídeo monta `playbackmode`/`audioquality` em
  caixa CAMEL: `crates/tidal/src/playback.rs:37` (`audioQuality`), `:38` (`playbackMode`),
  `:39` (`assetPresentation`); vídeo em `:95` (`videoQuality`), `:96`–`:97` idem. Os testes
  travam a caixa errada: `crates/tidal/src/playback.rs:187`–`:189`
  (`assert!(path.contains("playbackMode=STREAM"))`). Atinge TODOS os caminhos que tocam:
  fase 1 (`crates/app/src/player.rs:4650`, `:4693`), refetch do resolver (`:5075`),
  downloads (`crates/app/src/downloads/job.rs:95`, refresh em `:129`).
- Causa raiz / lacuna: a API do TIDAL espera os nomes em MINÚSCULA. As duas referências
  mandam minúsculo: TidalFast (`tidalfast: src/api/tidal/mod.rs:3233`–`:3236`
  `.query("audioquality"…).query("playbackmode","STREAM").query("assetpresentation","FULL")`,
  vídeo em `:3258`–`:3261`) e Talune (`talunecore: crates/talune-api/src/v1.rs:552`
  `("playbackmode","STREAM")`, com `audioquality`/`assetpresentation`/`countryCode` junto).
  `countryCode` está OK aqui (`crates/tidal/src/api.rs:156`–`:164`); só a caixa diverge —
  o servidor responde "missing parameter playbackmode" porque o parâmetro minúsculo não veio.
- Referência: TidalFast `playback_info_at`/`video_playback_info` (`tidalfast: src/api/tidal/mod.rs:3227`,
  `:3252`) e Talune `V1Client::playback_info` (`talunecore: crates/talune-api/src/v1.rs:538`).
- Mudança proposta: minúsculas nas chaves em `crates/tidal/src/playback.rs:36`–`:40` e
  `:94`–`:98` (`audioquality`, `playbackmode`, `assetpresentation`, `videoquality`);
  atualizar asserts em `crates/tidal/src/playback.rs:187`–`:189` e `:467`; novo teste
  `playbackinfo_usa_parametros_minusculos` afirmando a query completa.
- Teste que prova: `playbackinfo_usa_parametros_minusculos` em `crates/tidal/src/playback.rs`:
  TestServer captura o path e afirma conter `audioquality=`, `playbackmode=STREAM`,
  `assetpresentation=FULL` e NÃO conter as variantes camel.
- Tamanho: P   ·  Arquivos tocados: `crates/tidal/src/playback.rs`
- Dúvida para o autor: nenhuma — é bug certo; recomendo fazer antes de qualquer outro item
  deste relatório (pode ser a causa de B2/B6 aparentes: faixa que "não toca" e retries).

### B4 — Vídeos não executam (HLS/TS, H.264 via openh264 `Wels*`)

- Pedido do autor: "Vídeos ainda não executam. Foco em reproduzir rapidamente e aguentar músicas com alta qualidade."
- Estado atual: o som do vídeo resolve (`crates/app/src/player.rs:933`, `play_video`;
  `video_playbackinfo` em `:953`, `LibraryResolver::resolve` em `:4951`), mas SÓ o MPD-DASH
  chega ao motor: `video_manifest_spec` em `crates/app/src/player.rs:4795` devolve
  `ManifestSpec::Video` só com `mpd: Some(_)`; EMU/HLS (mestre `m3u8` em
  `crates/tidal/src/dto/playback.rs:90`–`:123`, `mpd: None`, `model::VideoStream` em
  `crates/model/src/video.rs:21`) cai no `Err(COULDNT_PLAY)` em `:4798`. No motor, o braço
  `Video` (`crates/engine/src/source.rs:499`) faz `parse_video_mpd` (`crates/engine/src/video.rs:373`)
  e decodifica SÓ o áudio como `Container::Mp4` (`source.rs:557`): não existe `VideoHub`
  (grep vazio fora de `video.rs`/`ts.rs`), nenhum quadro sai para a UI. O demux TS existe
  (`crates/engine/src/ts.rs:34` `first_video_pts`, usado só p/ relógio em `video.rs:344`) e o
  relógio A/V existe (`crates/engine/src/video.rs:401` `AvClock`), mas nada pinta: a tela
  (`crates/app/src/shell/pages/video.rs:139` `VideoView`, `:52` `VideoPip`) mostra capa/moldura.
  E o H.264 está morto: `Wels*` não ligados (`crates/engine/src/h264.rs:17`–`:23`),
  `decode` valida NALs e devolve `Unsupported` (`:165`–`:174`); soname do nixpkgs por conferir
  (`LIBRARY_NAMES` em `:26`–`:32`).
- Causa raiz / lacuna: três faltas encadeadas — (1) HLS recusado antes do motor (maioria dos
  vídeos é HLS, não DASH); (2) sem canal quadro→UI (sem hub); (3) sem decoder real. R8 do
  design manda openh264 via dlopen sem baixar binário (`...design.md:104`), e o ledger marca
  "HLS-TS sem demux (follow-up)" + "Wels* (símbolos não ligados)" (`docs/superpowers/ledger.md:191`).
- Referência: TidalFast toca vídeo como faixa — `HlsMedia` (som + imagem, som é o relógio) em
  `tidalfast: src/tidal_engine/video.rs:418`, segmentos para o `VideoHub` (`:92`), escolha de
  variante por qualidade/janela (`choose`, `:371`), áudio demuxado segmento a segmento (`:500`).
  Recusas: EXT-X-KEY/DASH-fMP4 → `UNPLAYABLE` (`:387`–`:393`).
- Mudança proposta (mínimo p/ um clipe tocar COM imagem): 1) `ManifestSpec::Video` carrega
  também o mestre HLS (`crates/engine/src/source.rs:46`, `crates/app/src/player.rs:4795`,
  `crates/model/src/video.rs:21`); 2) no motor, buscar mestre→variante (`VideoQuality::max_height`,
  `crates/engine/src/video.rs:47`)→mídia→segmentos TS via `Fetch`, demuxar áudio p/ o anel e
  PES de vídeo p/ `h264::Decoder` (`crates/engine/src/video.rs`, `ts.rs`, `h264.rs:158`);
  3) ligar `Wels*` e preencher `Frame` (`h264.rs:158`–`:174`); 4) pintar quadros no
  `VideoView`/`VideoPip` (`crates/app/src/shell/pages/video.rs:139`, `:52`) sob `AvClock`
  (`video.rs:401`). Manter a recusa DRM antes de qualquer busca (`video.rs:373`).
- Teste que prova: `hls_toca_som_e_entrega_quadro` em `crates/engine/src/video.rs` (ou
  `tests/`): mestre+mídia sintéticos (2 segmentos TS, como `tidalfast: .../video.rs:667`),
  `Fetch` falso; afirma PCM do áudio + ≥ 1 `Frame` com `width/height` da variante + relógio
  nunca à frente do áudio.
- Tamanho: G   ·  Arquivos tocados: `crates/engine/src/video.rs`, `crates/engine/src/ts.rs`, `crates/engine/src/h264.rs`, `crates/engine/src/source.rs`, `crates/engine/src/player.rs`, `crates/tidal/src/dto/playback.rs`, `crates/model/src/video.rs`, `crates/app/src/player.rs`, `crates/app/src/shell/pages/video.rs`
- Dúvida para o autor: HLS primeiro e DASH-vídeo depois (ordem do TidalFast), ou só HLS?
  Recomendo HLS primeiro: é o formato da maioria dos clipes.

### B5 — Capa animada (`videoCover`) não aparece

- Pedido do autor: "Não vi capa animada funcionar."
- Estado atual: o gate existe mas NÃO PINTA. `now_playing` calcula `cover_loop`
  (`crates/app/src/shell/now_playing.rs:1174`, via `loop_url` em
  `crates/app/src/shell/now_playing/video_cover.rs:31`, URL `video_cover_url` do
  `model`, tamanhos em `crates/model/src/video.rs:33`), exige "Capas animadas" ligada
  (`settings.appearance.animated-covers`, default `true` em `crates/app/src/settings.rs:380`)
  + uuid + decoder — e JOGA FORA: `let _overlay = cover_loop.as_deref();` em
  `crates/app/src/shell/now_playing.rs:1182`. Nenhum fetch do mp4, nenhum `Decoder::decode`,
  nenhum `RenderImage`/quadro: só a fixa pinta (`:1222`). `decoder_present`
  (`video_cover.rs:18`) abre a lib A CADA chamada e só avisa no log
  (`VIDEO_DECODER_MISSING`, `crates/app/src/messages.rs:862`); com `Wels*` fora (B4),
  `decode` sempre devolve `Unsupported` e `use_still_cover` pede a fixa
  (`crates/engine/src/h264.rs:84`).
- Causa raiz / lacuna: T50 entregou gate+URL sem o pipeline (o próprio ledger admite:
  "ViewGate … sem pintura de quadro; com Wels* fora, o caminho animado nunca pinta",
  `docs/superpowers/ledger.md:191`). Sem B4 (linkar `Wels*`), B5 não tem como funcionar —
  é dependência dura, não paralelizável na parte do decode.
- Referência: TidalFast pinta `video_cover` sobre a capa (`h264.rs` do motor cita
  `video_cover.rs` da referência em `crates/engine/src/h264.rs:2`).
- Mudança proposta: em `crates/app/src/shell/now_playing.rs:1182`, trocar `_overlay` por
  download do mp4 (cliente de imagens existente) → `split_annex_b` (`h264.rs:91`) →
  `Decoder::decode` → quadros `Frame.rgb` → `RenderImage` em loop sobre a fixa;
  cachear `Decoder::load` (hoje abre por chamada em `video_cover.rs:18`); teste cobre
  gate (desligada/sem decoder/sem uuid → só fixa, já existe em `video_cover.rs:52`) +
  novo `loop_pinta_quadros_sobre_a_fixa`.
- Teste que prova: `capa_animada_pinta_quadros` em `crates/app/src/shell/now_playing/`:
  `enabled+uuid+decoder` com mp4 falso → afirma elemento de overlay presente e nº de
  quadros > 0; sem decoder → só a fixa.
- Tamanho: M   ·  Arquivos tocados: `crates/app/src/shell/now_playing.rs`, `crates/app/src/shell/now_playing/video_cover.rs`, `crates/engine/src/h264.rs` (linkar `Wels*` é B4)
- Dúvida para o autor: loop mudo em 640 px (`COVER_LOOP_PX`, `video_cover.rs:12`) está bom,
  ou prefere acompanhar a resolução da janela? Recomendo manter 640 (custo/CPU).

### B6 — Rate-limit repetido nos downloads (`download da faixa 73639920…`)

- Pedido do autor: log `WARN tidalgpui::downloads::job] download da faixa 73639920: o TIDAL está limitando as requisições; aguarde um pouco` repetido.
- Estado atual: o texto vem de `FetchError::RateLimited` (`crates/engine/src/source.rs:188`,
  `crates/engine/src/download.rs:57`, `crates/tidal/src/error.rs:15`) e é logado POR TENTATIVA
  em `crates/app/src/downloads/job.rs:102` (playbackinfo) e `:162` (bytes). Backoffs por camada:
  fila de downloads — `RateLimited` dobra `cool` 20 s→300 s (`crates/app/src/downloads.rs:1370`,
  `COOL_FIRST/LONGEST` em `:68`–`:69`), `Network/Expired` retenta 2× a cada 5 s
  (`AUTO_RETRIES` `:65`, `RETRY_STEP` `:66`, em `:1376`); bomba em `pump` (`:1100`, concorrência
  `downloads_at_once`, default 2 em `crates/app/src/settings.rs:309`); HTTP global — semáforo 6
  + cooldown de 429 (`crates/tidal/src/api.rs:27`, `:44`–`:56`, `:241`–`:256`, `:531`–`:545`);
  motor — hold 2 s dobrando, teto 15 s (`crates/engine/src/player.rs:2539`, `hold_backoff`
  em `:3002`); bytes — 4 transientes (`crates/engine/src/download.rs:41`) + 3 refreshes (`:44`).
  O 429 vira `Transient` no motor (`source.rs:570`) = segura+retenta com a MESMA mensagem.
- Causa raiz / lacuna: não há loop infinito achado — há ENXURRADA + reaviso por camada.
  Fase 2 dispara até 4 resolves (`BG_RESOLVE_LIMIT`, `player.rs:146`, `resolve_in_order`
  em `:4309`) × 2 GETs (`:4650`) + preload + 2 jobs de download (playbackinfo+bytes) +
  refetch do resolver (catálogo+playbackinfo com filtro, `:5066`) — tudo no semáforo 6, que
  estoura 429; cada camada retenta no seu backoff e loga de novo. Agravantes: `Retry-After`
  do 429 é honrado no `api.rs` (`:252`, `:542`, teto `:33`) mas DESCARTADO na fila
  (`job_error` em `job.rs:188` perde os segundos → escada fixa 20 s…300 s); `Expired`
  volta a resolver sem teto de tentativas (hold em `engine/player.rs:2555`); com B3 ativo
  (parâmetro camel rejeitado), cada retry de playbackinfo é 4xx — verificar B3 antes de
  afinar este item.
- Referência: TidalFast segura a faixa em 429 (`UNREACHABLE`, backoff 2 s→15 s,
  `tidalfast: src/tidal_engine/mod.rs:2048`) e renova URL expirada até 3×
  (`REFRESHES=3`, `tidalfast: src/tidal_engine/buffer.rs:51`); Talune desiste de
  `trackManifests` em rate-limit sem fallback (`talunecore: crates/talune-playback/src/lib.rs:37`)
  e dorme `retry_after` no playbackinfo (`talunecore: crates/talune-api/src/v1.rs:563`).
- Mudança proposta: 1) propagar `Retry-After` até `failed()` (`job.rs:186`, `downloads.rs:1368`)
  em vez da escada fixa; 2) dedupar `resolve_one` concorrente por id (fase 2 + preload +
  motor pedem a mesma faixa); 3) reduzir `BG_RESOLVE_LIMIT` para 2 após 429 (ou escalonar a
  fase 2 fora do caminho do som); 4) teto de tentativas p/ `Expired`/`RateLimited` no hold
  (`engine/player.rs:2555`) com pulo avisado. Logar 429 em `debug`, não `warn` (`job.rs:102`).
- Teste que prova: `rate_limit_obedece_retry_after_sem_enxurrada` em
  `crates/app/src/downloads/tests.rs` + `crates/tidal/src/api.rs`: TestServer devolve 429 com
  `Retry-After: 2` p/ N jobs; afirma 1 espera ≈ 2 s, zero requisição no intervalo e 1 WARN
  (ou nenhum) no total.
- Tamanho: M   ·  Arquivos tocados: `crates/app/src/downloads.rs`, `crates/app/src/downloads/job.rs`, `crates/tidal/src/api.rs`, `crates/tidal/src/download.rs`, `crates/engine/src/player.rs`, `crates/engine/src/source.rs`
- Dúvida para o autor: downloads podem ceder vez à reprodução (pausar fila ao tocar)?
  Recomendo sim — o som nunca deveria disputar os 6 permits com o fundo.

## Mapa de arquivos

| Arquivo | IDs |
|---|---|
| `crates/engine/src/source.rs` | B1, B2, B4, B6 |
| `crates/engine/src/decode.rs` | B1, B2 |
| `crates/engine/src/player.rs` | B1, B4, B6 |
| `crates/engine/src/ring.rs` | B1 |
| `crates/engine/src/video.rs` | B4 |
| `crates/engine/src/ts.rs` | B4 |
| `crates/engine/src/h264.rs` | B4, B5 |
| `crates/engine/src/download.rs` | B6 |
| `crates/engine/tests/decode.rs` | B1, B2 |
| `crates/tidal/src/playback.rs` | B3 |
| `crates/tidal/src/api.rs` | B6 |
| `crates/tidal/src/download.rs` | B1 |
| `crates/tidal/src/dto/playback.rs` | B4 |
| `crates/model/src/video.rs` | B4 |
| `crates/app/src/player.rs` | B1, B4, B6 |
| `crates/app/src/player/tests.rs` | B1 |
| `crates/app/src/downloads.rs` | B6 |
| `crates/app/src/downloads/job.rs` | B3, B6 |
| `crates/app/src/downloads/tests.rs` | B6 |
| `crates/app/src/shell/now_playing.rs` | B5 |
| `crates/app/src/shell/now_playing/video_cover.rs` | B5 |
| `crates/app/src/shell/pages/video.rs` | B4 |
| `crates/app/src/settings.rs` | B5, B6 |

Sem sobreposição de escrita por ID exceto `source.rs`/`player.rs` (engine+app) em B1×B2×B4×B6:
dividir por ID com ordem B3 → B6 → B2 → B1 → B4 → B5 (B5 depende do `Wels*` de B4).

