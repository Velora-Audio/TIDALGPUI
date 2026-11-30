# R7 — Latência clique → primeiro som: TidalGPUI × Talune (item 4)

Levantamento SOMENTE LEITURA. Escopo: item 4 do pedido (`/tmp/opencode/tidal-recon/pedido.md`).
TidalGPUI: `/home/gusmunix/Developer/TidalGPUI/source` (crates `app/src/player*`, `engine`, `audio-out`, `tidal`).
Talune: `/home/gusmunix/Developer/Velora Audio` (`talune-core`: `talune-player` + `talune-playback`;
`talune-app`/`talune-client`: comando `queue_play_list` → `engine::request("play")`).

Convenção: "comprovado" = lido no código com arquivo:linha. "A medir" = hipótese que
precisa de cronometragem; não afirmar como causa sem medir.

## 1. TidalGPUI — caminho completo do clique ao primeiro som

Clique numa faixa da tabela → `TrackTable::play_from`
(`crates/app/src/shell/pages/track_table.rs:937`) → `Player::play_context_from`
(`crates/app/src/player.rs:1024`). Caso simples (`play_ids`, `player.rs:804`) é
subconjunto do mesmo caminho.

| # | Etapa | Onde | Rede / espera / buffer |
|---|-------|------|------------------------|
| 1 | Clique marca geração nova (`generation += 1`), `history.start_context`, `report_context = uri`, `context_pending = Some` | `player.rs:1039-1069` | Sem rede. Só estado local. |
| 2 | Fase 1: `resolve_one` da faixa clicada no runtime tokio (`cx.spawn` → `runtime::spawn`) | `player.rs:1074-1110` | Hops GPUI→tokio. |
| 3 | `resolve_one`: checa loja local (`DownloadStore::best_for` via `block_on`) | `player.rs:3936-3942`, `4049-4093` | Lock + leitura de banco local. Sem rede se houver cópia (só faixas baixadas). |
| 4 | `resolve_one` online: **GET 1** `v1/tracks/{id}` (catálogo: título/artista/duração) | `player.rs:3944` (`api.track`) | 1 RTT serial. |
| 5 | Filtro de conteúdo (explícito/IA, regra 14) | `player.rs:3945` | Local. |
| 6 | `resolve_one` online: **GET 2** `tracks/{id}/playbackinfopostpaywall` (manifesto; Lossless/HiRes recusado → **GET 2b** OpenAPI `trackManifests/{id}`) | `player.rs:3948`, `tidal/src/playback.rs:30-61,64-83` | 1–2 RTTs seriais após o GET 1. HTTP: timeout total 30 s, HTTP/2+gzip (`tidal/src/http.rs:83-89`). |
| 7 | Volta à UI: `Command::Load { 1 faixa }` → thread do motor → `begin_track` → `LibraryResolver::resolve` com **`block_on` DENTRO da thread do motor** | `player.rs:1094-1099`, `engine/src/player.rs:1212-1263`, `player.rs:4114-4200` | **A thread de comandos inteira bloqueia no RTT do manifesto.** `Next`/`Seek`/`Stop` enfileiram atrás. |
| 8 | `LibraryResolver::resolve`: **GET 3** `playbackinfo` **DE NOVO** para a mesma faixa (+ **GET catálogo de novo** se `!allows_all`) | `player.rs:4162-4177` | Manifesto buscado 2× por faixa (fase 1 + resolve). Comprovado: fase 1 usa só `actual_quality`/meta; o `ManifestSpec` sai do segundo fetch. |
| 9 | `spawn_load` (thread dedicada por faixa) → `open_source` | `engine/src/source.rs:409-426,450-546` | — |
| 10a | BTS (`HttpFile`): `get_bytes` baixa o **arquivo inteiro** → decode integral → `Streaming(params)` | `source.rs:458-467`, `tidal` fetch sem timeout total, connect 10 s (`tidal/src/http.rs:112-119`), idle 20 s/chunk (`tidal/src/download.rs:23`) | Primeiro PCM só após 100% dos bytes + decode. |
| 10b | DASH: `init` inteiro + (seek? 1 segmento) → `DashReader` progressivo por segmento; decode alimenta anel 3 s | `source.rs:483-543`, `ring.rs:35-37` (anel 3 s) | Primeiro PCM após init + 1.º segmento(s). Progressivo depois disso. |
| 11 | `pump` observa `Opening → Streaming(params)` → `maybe_activate` → `activate_current` (primeiro PCM = params definitivos) | `engine/src/player.rs:1697-1710,1853-1897` | Poll a cada volta; `STARVED_WAIT` 5 ms (`player.rs:43`) quando sem o que escrever. Sem limiar mínimo de buffer: 1 bloco já ativa. |
| 12 | `ensure_output`: `factory.open()` (até **3 tentativas**, `OPEN_RETRY` 80 ms entre) + `output.start(params)` | `engine/src/player.rs:2479-2523`, `OPEN_ATTEMPTS:49`, `OPEN_RETRY:51` | Até ~160 ms só de retry; ALSA `configure` negocia hw params. |
| 13 | ALSA compartilhado: `set_start_threshold(buffer)` = **buffer cheio**; `buffer_ms` default **100 ms** (faixa 20–500 ms nas configurações) | `audio-out/src/linux.rs:48-84`, `audio-out/src/output.rs:110-118`, `app/src/settings.rs:129,195` | **Piso de ~100 ms de PCM enfileirado antes do som audível**, mesmo com rede instantânea. `avail_min = period/2`. |
| 14 | `write_chunk`: blocos ≤ 4096 frames, avanço limitado a 150 ms sobre o ouvido (`LEAD_CAP_MS`) | `engine/src/player.rs:2373-2476`, `WRITE_CHUNK_FRAMES:45`, `LEAD_CAP_MS:47` | Teto de adiantamento; não atrasa o primeiro bloco. Volume 1.0 = passthrough bit-perfect. |
| 15 | Evento `Started` → canal unbounded → tarefa `drain` → `apply` → `PlayerState::Playing` → UI pinta | `player.rs:1367-1393,1509-1520,1664-1681` | Hops: motor→canal→drain→`WeakEntity::update`→`notify`. Tique de posição 250 ms (`POSITION_TICK:53`) só atualiza o relógio depois. |
| 16 | Fase 2 (fundo, NÃO bloqueia o som): `resolve_one` **serial** para cada outro id do contexto + `feed_pages` de 100 em 100 | `player.rs:1116-1216`, `CONTEXT_PAGE:139`, `feed_pages:1243-` | N×(track+playbackinfo) seriais no runtime partilhado; ver §3/H1. |

Resumo da conta do caminho crítico (cache frio, DASH, sem retry): **3 GETs seriais antes
de carregar (catálogo + playbackinfo ×2) + init + 1.º segmento + decode do 1.º bloco +
open do dispositivo + ~100 ms de start_threshold ALSA.**

## 2. Talune — caminho completo do clique ao primeiro som

Clique no cliente → `queue_play_list` (`talune-client/src-tauri/src/commands/mod.rs:1630`)
→ `engine::request("play", {tracks, index, source})` (IPC p/ o engine) →
`Player::play` (`talune-core/crates/talune-player/src/player.rs:874`).

| # | Etapa | Onde | Rede / espera / buffer |
|---|-------|------|------------------------|
| 1 | `play`: valida, troca a fila, `reset_next`, `start_track(index, 0.0)` **imediato**, com reply síncrono | `player.rs:874-908,910-944` | **Zero GET antes de começar.** Metadados vêm de `set_track_metadata` (lookup local, `player.rs:867-869`), não de catálogo. |
| 2 | `spawn_track(Current)` no runtime tokio → `resolver.open(track, quality)`; motor segue em `poll_loads` sem bloquear | `player.rs:946-971,973-1019` | Thread do motor **nunca bloqueia em rede** (loads chegam por `loads_rx`). |
| 3 | Cache em disco primeiro: `cache::find(track, quality)` (teto default 8 GiB) | `talune-playback/src/cache.rs:8,63`, `lib.rs:45`, `stream/source.rs:110` | Hit = `FileSource` imediato, **zero rede**. |
| 4a | Modo `Buffered` (default, `resolver.rs:57`, `TidalResolver::new`): `playback_manifest` = `trackManifests` OpenAPI primeiro, fallback `playbackinfo` | `talune-playback/src/lib.rs:19-33` | **1 GET típico**, sem catálogo prévio. |
| 4b | `Buffered`: baixa TUDO (`fetch_audio` com resume por `Range`, janela 2 s, `lib.rs:92-169`) → `cache::store` → `decode_cached` (arquivo inteiro → PCM em RAM) | `lib.rs:44-90`, `fetch_audio`, `cache.rs:76-101` | Primeiro som espera download + decode integral (mesma classe de custo do BTS do TidalGPUI). |
| 4c | Modo `Streaming` (opt-in `with_mode`, `resolver.rs:63-67,99-143`): `playback_manifest` (1 GET) → `prepare_stream`: fetch `init` + fetch segmento 0 (seriais) + probe de formato | `stream/source.rs:97-176,586-638` | 3 GETs pequenos; depois progressivo. BTS/não-DASH/codec sem trim → cai em `Buffered` (`stream_fallback`, `resolver.rs:202-229`). |
| 5 | `begin_current`: `seek(0)`, `open_for_front` (open + install), **`emit TrackStarted` IMEDIATO** | `player.rs:1021-1084` | `TrackStarted` sai na abertura da saída, **antes** do 1.º write (TidalGPUI só anuncia no 1.º PCM — `activate_current`). |
| 6 | `open_output`: exclusivo tenta e cai em compartilhado; retry só em `Other` (3×, 80 ms) | `player.rs:2003-2085`, `OPEN_ATTEMPTS:26`, `OPEN_RETRY:27` | Mesmo teto de retry do TidalGPUI. |
| 7 | `pump`: `maybe_preload` (limiar **30 s**, `PRELOAD_REMAINING_SECONDS:32`) → `write_from`: `pull` do ring; vazio → `Pending` (`PULL_WAIT` 50 ms, `stream/decode.rs:361`) → `STARVED_WAIT` 5 ms | `player.rs:1291-1323,1325-1366` | Chunks 4096 (`WRITE_CHUNK_FRAMES:30`); em shared, teto de 150 ms sobre ouvido (`SHARED_LEAD_MS:31`) — igual ao TidalGPUI. |
| 8 | Anel PCM 3 s (`PcmRing::new(3 * rate)`, `stream/source.rs:324`); `is_buffering` = vazio && !fechado; evento `buffering` só após **250 ms** (`BUFFERING_DELAY:33`) | `stream/decode.rs:432-498`, `player.rs:2231-2272` | O sinal de buffering não atrasa o som; só o report. Sem limiar mínimo: 1.º bloco já escreve. |
| 9 | ALSA Linux: buffer fixo **4096 frames** (~93 ms @44,1 kHz) + `start_threshold = buffer` | `talune-app/audio/linux/src/output.rs:14-15,87-110` | Piso ≈ igual ao default 100 ms do TidalGPUI. |
| 10 | HTTP: connect 10 s, read 20 s, pool idle 90 s; segmentos: retry janela 10 s, backoff 250 ms→2 s, 3 tentativas em 429, deadline 30 s/segmento | `stream/http.rs:6-11`, `stream/fetch.rs:11-14,178-221,251` | Retry limitado; 403/410 = expirado (refetch de manifesto). |

Resumo do caminho crítico Talune: IPC `play` → `open` (cache hit = 0 rede; streaming = 1
manifesto + init + seg0; buffered = 1 manifesto + faixa inteira) → `TrackStarted` no open
da saída → 1.º `pull`/`write` → som após encher ~93 ms do buffer ALSA.

## 3. O que explica a demora — comprovado × a medir

### Comprovado no código (causas reais, sem cronômetro)

- **C1. Manifesto duplo no TidalGPUI.** Cada primeira faixa paga `track` + `playbackinfo`
  na fase 1 (`app/src/player.rs:3944-3948`) e `playbackinfo` de novo (+ `track` de novo se
  o filtro não for `allows_all`) dentro da thread do motor (`player.rs:4162-4169`).
  Custo: ~2 RTTs seriais a mais que o Talune no caminho crítico, e a segunda cópia
  acontece com o motor inteiro parado no `block_on`.
- **C2. Thread do motor bloqueada em rede (TidalGPUI) × loads assíncronos (Talune).**
  `LibraryResolver::resolve` faz `runtime().block_on(...)` (`player.rs:4129,4162`); no
  Talune o `open` é future no runtime e o motor consome por `loads_rx`
  (`talune-player/src/player.rs:973-1019`). Sob `play` + `Next`/`Seek` rápido, o
  TidalGPUI serializa tudo atrás do RTT do manifesto.
- **C3. Sem cache transparente de áudio no TidalGPUI.** `resolve_one` só evita rede com
  cópia baixada (`DownloadStore`); **toda repetição da mesma faixa refaz catálogo +
  2× playbackinfo + bytes**. O Talune acerta `cache::find` em disco e toca sem rede
  (`stream/source.rs:110-114`, `cache.rs:63-74`). Em uso real (replay, "tocadas
  recentemente"), isso sozinho explica "o Talune parece instantâneo".
- **C4. BTS = download integral antes do decode (TidalGPUI sempre; Talune no `Buffered`).**
  `engine/src/source.rs:458-467` (`get_bytes` inteiro → `Cursor` → decode). DASH é
  progressivo nos dois. Se a conta/qualidade entrega BTS, o TidalGPUI nunca tem
  primeiro som antecipado; o Talune em `Streaming` também cai em `Buffered` para BTS
  (`stream_fallback`), mas o cache disfarça na repetição (C3).
- **C5. Fase 2 serial por faixa.** `play_context_from` resolve o resto do contexto num
  `for ... await` (`player.rs:1124-1136`) e páginas de 100 (`CONTEXT_PAGE:139`). Não
  atrasa o 1.º som por desenho, mas N requisições seriais competem pelo mesmo runtime/
  pool de conexões do manifesto/hold da faixa corrente.
- **C6. Anúncio tardio do `Started` (diferença pequena, mas real).** TidalGPUI anuncia no
  1.º PCM (`activate_current`, `engine/src/player.rs:1865-1896`); Talune anuncia no open
  da saída (`player.rs:1080-1083`). A UI do TidalGPUI troca `Loading → Playing` um
  decode + open de dispositivo depois.
- **C7 (piso comum, não diferença).** `start_threshold = buffer cheio` nos dois ALSA
  (~100 ms TidalGPUI default, ~93 ms Talune fixo). Não explica a diferença entre eles,
  mas é o piso de qualquer medição fim-a-fim.

### A medir (hipóteses — não afirmar sem cronometrar)

- **H1.** Contenção da fase 2 no pool HTTP atrasando init/segmento da faixa corrente
  (C5). Medir com/sem fase 2 (álbum de 1 faixa × playlist de 300).
- **H2.** `DownloadStore::best_for` (`block_on` no caminho do clique, `player.rs:3937,
  4079-4081) lento com biblioteca grande — medir o tempo do lock+lookup local.
- **H3.** Custo dos hops GPUI→tokio→canal→motor→thread de load→canal→drain→UI vs IPC +
  runtime do Talune — medir com rede mockada (servidor local) para isolar.
- **H4.** Tamanho real do manifesto+init+seg0 vs faixa BTS típica na conta/qualidade do
  autor — define se C4 ou C1 domina. Medir bytes-e-tempo por qualidade (Low→HiRes).
- **H5.** `buffer_ms` efetivo negociado (`set_buffer_time_near` arredonda; `http.rs`
  do ALSA) — ler de volta `get_buffer_size` e comparar com os 4096 fixos do Talune.

## 4. Instrumentação proposta (medir antes de otimizar)

Princípio: spans com `Instant::now()` atrás de variável de ambiente (ex.
`TIDALGPUI_LAT=1` / `talune LAT=1`), log em stderr de uma linha por span
(`op=...,t_ms_desde_o_clique=...`), sem segredos (nunca URL/token — seguir o padrão
dos `Debug` já redigidos). Repetir cada cenário 5×, cache frio e quente, rede real e
mockada.

Spans TidalGPUI (onde pôr):

| Span | Ponto de inserção |
|------|-------------------|
| `click→f1_spawn` | `player.rs:1071` (antes do `cx.spawn`) |
| `f1_local_store` | volta de `local_store()` / `best_for` em `resolve_one` (`player.rs:3936`) |
| `f1_track_get` | ao redor de `api.track` (`player.rs:3944`) |
| `f1_playbackinfo` | ao redor de `api.playback_info` (`player.rs:3948`) |
| `f1→load_send` | antes de `handle.send(Command::Load)` (`player.rs:1094`) |
| `engine_resolve` | ao redor de `self.resolver.resolve` (`engine/src/player.rs:1234`) |
| `resolver_playbackinfo` | ao redor do `block_on` (`player.rs:4162`) |
| `load_first_byte` | 1.º `sink`/chunk em `download_range`/`get_bytes` (`tidal/src/download.rs:70-106`) |
| `load_first_pcm` | `become_streaming` (`engine/src/source.rs:382`) |
| `output_open/start` | `ensure_output` (`engine/src/player.rs:2479`) + `AlsaOutput::start` (`audio-out/src/linux.rs:138`) + leitura de `get_buffer_size` real |
| `started→ui` | `emit(Started)` → `apply(Started)` (`player.rs:1667`) com delta |
| `phase2_total` | duração da fase 2 + nº de ids (`player.rs:1116-1216`) |

Spans Talune (onde pôr):

| Span | Ponto de inserção |
|------|-------------------|
| `ipc→play` | recepção `play` no dispatch/sidecar até `Player::play` (`talune-player/src/player.rs:874`) |
| `open_start` | `spawn_track` (`player.rs:946`) |
| `cache_lookup` | `cache::find` (`talune-playback/src/cache.rs:63`, `stream/source.rs:110`) |
| `manifest_get` | `playback_manifest` (`talune-playback/src/lib.rs:19`) com qual rota venceu |
| `streaming_init_seg0` | `prepare_stream` (`stream/source.rs:586`): split init × seg0 × probe |
| `buffered_total` | `prepare` inteiro (`lib.rs:44`) + split download × decode |
| `track_started→write` | `emit_started` → 1.º `write_from` com frames (`player.rs:1086,1325`) |
| `buffering_flag` | quando `buffering=true` acende (deve ser raro no clique; `player.rs:2268`) |

Bancada sugerida: reutilizar `TestServer` (`tidal/src/test_server.rs`) e o servidor de
fixture do Talune (`stream/source.rs:1321+`, `resolver.rs:311+`) com atraso injetado
(0/50/200 ms por rota) para separar C1 (nº de RTTs) de C4 (bytes). Cenários: DASH×BTS,
cache frio×quente, contexto 1×300 faixas, `buffer_ms` 20×100×500.

## 5. Propostas de tarefas pequenas (arquivos, assinaturas, testes)

1. **Eliminar o playbackinfo duplo (C1).** Passar o manifesto já resolvido na fase 1
   para o motor em vez de re-resolver: estender `EngineTrack` ou `Command::Load` com o
   `ManifestSpec` (ex. `Load { context_uri, tracks: Vec<(Track, Option<ManifestSpec>)>,
   start }`), com o `Resolver` usando o manifesto emprestado quando presente e caindo
   no fetch quando ausente (expirado). Arquivos: `app/src/player.rs` (`resolve_one`,
   `play_context_from`, `LibraryResolver::resolve`), `engine/src/player.rs`
   (`Command::Load`, `load`, `begin_track_at`), `engine/src/queue.rs` (`Track`).
   Teste: `TestServer` conta GETs de playbackinfo == 1 por faixa nova
   (`tidal/src/test_server.rs`, `app/src/player/tests.rs`).
2. **Resolver assíncrono no motor (C2).** Tirar o `block_on` da thread de comandos:
   resolver devolve `Pending` e o `spawn_load` resolve o manifesto dentro da thread de
   carga (que já é por faixa), ou fila de `loads_rx` como no Talune. Arquivos:
   `engine/src/source.rs` (`spawn_load`, `Resolver`), `engine/src/player.rs`
   (`begin_track_at`, `on_resolve_failed`), `app/src/player.rs` (`LibraryResolver`).
   Teste: `Next` durante resolve lento ainda troca de faixa (relógio injetado
   `start_engine_with_clock`, `engine/src/player.rs:476`).
3. **Cache transparente de áudio (C3).** Guardar bytes do stream por
   `(track_id, quality)` ao fim do download integral (BTS) ou da faixa DASH
   (`PartWriter`-like em `engine/src/source.rs:feed`), com `cache::find/store` e
   `ManifestSpec::LocalFile`-like antes da rede; invalidar por expiração de URL.
   Arquivos: `engine/src/source.rs`, `engine/src/decode.rs`, novo
   `engine/src/cache.rs`, `app/src/player.rs` (`resolve_one`). Teste: 2.º play da mesma
   faixa com `TestServer` desligado toca (padrão dos testes de `decode_cached` do Talune).
4. **Fase 2 concorrente e limitada (C5/H1).** `FuturesUnordered` com janela (ex. 8) para
   o resto do contexto + prioridade: manifesto/hold da faixa corrente nunca espera
   atrás de resolve de fundo (runtime dedicado ou semaphore). Arquivos:
   `app/src/player.rs` (`play_context_from` fase 2, `feed_pages`), `app/src/runtime.rs`.
   Teste: playlist de 300 ids com servidor lento resolve fase 1 em tempo ≈ 1 faixa.
5. **Paralelizar catálogo + playbackinfo (C1/H4).** `tokio::join!` em `api.track` e
   `api.playback_info` na fase 1 quando o filtro permite (conteúdo `allows_all` dispensa
   o catálogo antes do manifesto). Arquivo: `app/src/player.rs:3943-3950`. Teste:
   asserts de ordem/concorrência no `TestServer` (2 GETs sobrepostos).
6. **Span de latência atrás de env var (§4).** Módulo `engine/src/latency.rs` (ou
   `tidal/src/latency.rs`): `span(&str)` no-op por default, habilitado por env;
   instrumentar os pontos da tabela §4. Teste: com env ligada, `play_ids` num teste
   com saída falsa emite todos os spans em ordem e sem URL/token no texto.
7. **BTS progressivo (C4, maior).** `Range` + decode incremental para BTS (o Talune
   documenta o alvo em `2026-10-31-progressive-buffer.md` e ainda não tem — aqui valeria
   fazer primeiro e portar o aprendizado). Arquivos: `tidal/src/download.rs`
   (`download_range` já existe), `engine/src/source.rs` (`open_source` HttpFile →
   leitor por `Range` como `DashReader`), `engine/src/decode.rs`. Teste: servidor que só
   serve `Range`, primeiro PCM antes do último byte (padrão `pull_all`/`pull_some` dos
   testes do Talune em `stream/source.rs:906-933`).

## 6. Funcionalidades que o TidalGPUI/TidalFast têm e o Talune não tem (inicial — o autor amplia)

Só entram abaixo itens com evidência no TidalGPUI e **sem** evidência encontrada no
Talune (`talune-core`, `talune-app`, `talune-client`, `talune-protocol` consultados por
busca; ausência = "não encontrado", não prova definitiva — riscar o que já existir).

| # | Funcionalidade | Evidência TidalGPUI (tem) | Checagem Talune (não encontrado) |
|---|----------------|---------------------------|----------------------------------|
| 1 | Downloads offline com loja por conta (`tidal:offline`, `DownloadStore`) | `app/src/player.rs:136-137,4043-4093`, `tidal/src/download.rs`, engine `ManifestSpec::LocalFile` (`engine/src/source.rs:62-68`) | Só `.part`/cache de playback e fila offline de favoritar (docs); sem loja offline de faixas |
| 2 | Filtro de conteúdo explícito/IA (regras 13–14, `ContentFilter`, `Blocks`) | `app/src/player.rs:511-521,4043-4103`, `app/src/blocks.rs` | Flag `explicit` existe no catálogo, mas sem filtro de reprodução encontrado |
| 3 | Reprodução de vídeo (manifesto `Video`, rota `video_playbackinfo`) | `engine/src/source.rs:54-57`, `engine/src/video.rs`, `app/src/player.rs:832-997`, `tidal/src/playback.rs:85-104` | `videos.rs` existe no dispatch, mas sem trilha de vídeo no player |
| 4 | Crossfade com limiter `catch_overs` | `engine/src/crossfade.rs`, `engine/src/limiter.rs`, `engine/src/player.rs:2091-2201` | Não encontrado |
| 5 | Equalizador (preamp + 5 bandas, por conta) | `engine/src/eq.rs`, `app/src/player.rs:1010-1016`, `EqSettings` | Não encontrado |
| 6 | Qualidade adaptativa (medidor + degraus `SuggestedQuality`) | `engine/src/adaptive.rs`, `app/src/player.rs:72-131`, evento `QualitySuggestion` (`engine/src/player.rs:302-310`) | Não encontrado (teto `Ceiling` existe, mas sem adaptação por medição) |
| 7 | Restauração de sessão pausada na posição (`queue.json`, `Restore`→`Place`) | `engine/src/player.rs:1017,1045-1093`, regra 9 em `app/src/player.rs:534-541` | `Restore` existe mas volta parado sem `Place`/contexto posterior (a confirmar) |
| 8 | Fila manual "Playing next" + History de 100 + "Next up" (regras 2–11) | `engine/src/queue.rs`, `app/src/player.rs:326-432` (`QueueHistory`) | `Append`/fila existe; sem History/Playing-next separados encontrados |
| 9 | Pré-carga gapless da próxima faixa (15 s, anel dedicado) | `engine/src/player.rs:57,1799-1851`, `NextSlot` | Pré-carga existe (30 s), mas sem anel dedicado/swap documentado — comparar |
| 10 | Dispositivo exclusivo `hw:` com fallback e motivo visível + troca pela barra | `audio-out/src/exclusive/*`, `audio-out/src/fallback.rs`, `app/src/player.rs:626-654` | Fallback existe; sem modo exclusivo/`hw:` no Linux encontrado |
| 11 | Play report / scrobble de listens (`PlayReporter`, flush 30 s + quit) | `app/src/play_report.rs`, `app/src/player.rs:1827-` | `scrobble.rs` existe no dispatch — **verificar equivalência antes de contar como gap** |
| 12 | MPRIS + tray | `app/src/mpris.rs`, `app/src/tray.rs` | Não encontrado |
| 13 | Letras sincronizadas? | `model/src/lyrics.rs`, `tidal/src/lyrics.rs`, `app/src/lyrics.rs` | Comando `lyrics` existe no protocolo — **verificar equivalência** |
| 14 | Créditos do álbum/faixa | Item 5 do pedido diz que **não funciona no TidalGPUI** — não é gap a favor; fica fora da lista |
| 15 | Modo compacto / PiP, volume vertical, blur, sidebar de Coleção etc. | Itens 11–17 do pedido (UI) | UI do `talune-client` é outro stack (Svelte) — gaps de UI devem ser avaliados tela a tela pelo autor |

Nota: os pontos 11 e 13 pedem verificação fina (o Talune pode já cobrir); os demais são
candidatos sólidos a partir deste levantamento. O autor acrescenta itens depois.
