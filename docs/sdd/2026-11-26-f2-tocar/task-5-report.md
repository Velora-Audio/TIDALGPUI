> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 5 — `engine`: player com fila, gapless e política de falha

**Status: DONE.** Motor de reprodução completo em `tidalgpui-engine`:
thread de comandos com fila, troca gapless por anéis, política de
falha (segurar vs pular), pausa estacionada sem CPU, volume de software
com teto de avanço, seek (HttpFile e DASH via `tfdt`) e o pipeline DASH
de segmentos em série. Sem TIDAL, sem GPUI — o app é a ponte pelos
traits `Fetch`/`ManifestSpec`/`PlayRequest`.

## Commits (exatamente os três do plano; cada um compila e passa sozinho — verificado em worktrees)

| Commit | Mensagem | Testes no commit |
|---|---|---|
| `ac82fcf` | `feat(engine): comandos e fila` | 23 lib + 4 integração |
| `e42e53c` | `feat(engine): gapless e política de falha` | 27 lib + 4 |
| `391c002` | `feat(engine): DASH e seek` | 38 lib + 4 (check.sh workspace inteiro: 0) |

Verificação de cada commit isolado: `git worktree` por commit +
`nix develop -c cargo test -p tidalgpui-engine` → ok nos três.

## TDD — evidência RED → GREEN por commit

- **Commit 1 (RED→GREEN):** `player_tests.rs` escrito primeiro com os 8
  helpers (FakeFetch roteirizado, TestFactory sobre o `FakeOutput`
  do `audio-out`, `PacingOutput` de 1 ms/write, RecordingOutput,
  MockClock, harness). RED: `error[E0432]: unresolved import
  crate::player` + `no method named position_secs` (não compilava).
  GREEN inicial expôs duas corridas reais que o RED-GREEN fixou:
  (a) carga que termina antes da primeira observação da thread —
  `gapless.mp4` (curto) nunca ativava (`params` ficava `None`);
  corrigido em `observe_loads` (fase `Ended` também ativa via
  `LoadShared::params()`); (b) borrow de `consume_candidate`.
  Estabilidade: 5 execuções seguidas verdes.
- **Commit 2 (RED→GREEN):** testes de gapless/hold escritos primeiro.
  RED: `error[E0432]: unresolved imports super::{Clock, hold_backoff,
  start_engine_with_clock}`. GREEN expôs um bug de design que os
  testes pegaram: a troca gapless não consumia a candidata → a faixa
  seguinte tocava DUAS vezes (559.200 frames vs 294.600 esperados);
  corrigido com `consume_candidate` na adoção. 8 execuções verdes.
- **Commit 3 (RED→GREEN):** testes DASH escritos primeiro.
  RED: `error[E0432]: unresolved import crate::dash`. GREEN na primeira
  execução correta depois de portar o parser (apenas ajustes de clippy:
  `manual_clamp`, `op_ref`, `PartialEq`).

## check.sh

`nix develop -c scripts/check.sh` → **exit 0** (fmt --check, clippy
`--workspace --all-targets -- -D warnings`, `cargo test --workspace`):
14 blocos `test result: ok`, zero falhas. Build sempre via
`nix develop`.

## Arquivos

- Criados: `crates/engine/src/{player.rs, source.rs, queue.rs, dash.rs,
  player_tests.rs}`; fixtures `tests/fixtures/{long.mp4, frag.mp4}`
  (ffmpeg, ~6 s; NOTICE.md atualizado).
- Modificados: `crates/engine/src/lib.rs`, `crates/engine/Cargo.toml`
  (quick-xml + dev-dep `audio-out` com `test-support`), root `Cargo.toml`
  (+`quick-xml = "0.38"`, mesma versão do Talune), `Cargo.lock`,
  `THIRD-PARTY.md` (quick-xml Apache-2.0/MIT).

## Arquitetura (o que é cada peça)

- **`source.rs`** — as costuras da lei (`ManifestSpec`, `PlayRequest`,
  `Fetch`, `FetchError`) + o carregador: uma thread por carga que
  abre a fonte, decodifica (`decode` da T3) e alimenta um `PcmRing` de
  3 s com contrapressão (checa espaço antes do push — o anel nunca
  transborda) e portão de estacionamento (pausa sem CPU, condvar com
  vigia de 250 ms). `LoadShared` é o estado partilhado
  (fase + anel + portão).
- **`queue.rs`** — fila com dois cursores: a faixa corrente e o cursor
  da próxima candidata (pré-carga/avanço); faixas recusadas consomem o
  cursor sem voltar.
- **`player.rs`** — a thread do motor (`tidalgpui-engine`): loop de
  comandos (`std::sync::mpsc`), bomba anel→saída em blocos de 4096
  frames com volume de software e teto de avanço de 150 ms; pausado ou
  parado **estaciona em `recv()`** (sem polling); em hold espera o
  prazo do backoff via `recv_timeout` + despertar agendado pelo
  `Clock`. Posição = `Arc<AtomicU64>` de frames convertido pela taxa
  corrente (`None` sem faixa). `Finished`/`Started` da troca gapless
  disparam na fronteira **ouvida** (contador da saída), com a
  posição da faixa anterior mantida até cruzar.
- **`dash.rs`** — parser de MPD (quick-xml, recusa `ContentProtection`
  tipada ANTES de qualquer busca), linha do tempo/`$Number$`/`$Time$`/
  `$RepresentationID$`/`$Bandwidth$`/SegmentList/BaseURL, teto de
  10.000 segmentos, preferência por FLAC; leitores de caixa MP4 para
  `tfdt`/`mdhd` (seek); `DashReader` = leitor serial de segmentos pelo
  `Fetch`, no ritmo da decodificação, respeitando pausa/cancelamento.

## Portado do Talune vs novo

- **Do Talune** (mesmo autor, `talune-player`): a estrutura do motor
  (thread de comandos + `try_recv` no loop de escrita + estacionamento
  em `recv`), `apply_volume` (S16/S32, 1.0 passthrough), teto de
  avanço de 150 ms (`SHARED_LEAD_MS`), blocos de 4096 frames,
  `OPEN_ATTEMPTS`×80 ms, posição por `played_frames` com origem por
  segmento (aqui: por anel), Finished/Started na fronteira ouvida, e o
  parser de MPD inteiro (`dash.rs`, adaptado de anyhow para
  `DashError` tipado).
- **Do TidalFast** (mesmo autor): backoff 2 s dobrando com teto 15 s,
  `MAX_FAILURES`=5 recusas em série param, `Prev` além de 3 s recomeça
  a faixa, pré-carga na janela de 15 s, e o seek por `tfdt`
  (`track_timescale`/`fragment_start_secs` com as caixas
  `moov/trak/mdia/mdhd` e `moof/traf/tfdt`).
- **Novo** (não existia em nenhum dos dois): o `LoadShared`
  (fase+anel+portão com condvar) porque aqui o carregador é thread
  própria e o `PcmRing` é single-owner; o `Clock` injetável com
  despertar agendado (os dois usam tokio/sleep real); a máquina de
  `PendingFinish` (fronteira ouvida pendente) porque o
  `PcmRing`/`Output` deste repo têm outra forma; o `PacingOutput` de
  teste (o `FakeOutput` não consome relógio); o slot de erro do
  `DashReader` para classificar falha de busca dentro do decode.

## Review Focus — como cada cenário está coberto

1. **Manifesto protegido (DRM)** — `protected_track_is_skipped_to_next`:
  MPD com `ContentProtection` → `Skipped{reason contém "DRM", sem URL}`
  ANTES de qualquer busca; o FakeFetch registra ZERO URLs da faixa
  protegida (nem init, nem segmento) e a seguinte toca. O parse recusa
  tipado (`DashError::Protected`) e a razão nunca carrega URL
  (`fetch_error_display_never_shows_the_url` também cobre `FetchError`).
2. **Downgrade silencioso** — não é do T5 (T4/T7); o motor sempre
  reporta os params REAIS em `Started` (o pill lê daí).
3. **Pausa sem CPU** — `pause_stops_all_writes`: 1 s inteiro (relógio
  falso) sem nenhuma escrita após `Pause`; a thread está em `recv()`
  (o loop tem exatamente três ramos: bomba quando tocando,
  `recv_timeout(backoff)` em hold, `recv()` puro em pausado/parado —
  nenhum despertar periódico); o carregador estaciona no condvar do
  portão (e o `DashReader` entre segmentos); a faixa completa toca
  depois do `Resume` (nada se perdeu no anel).
4. **Rede caindo no meio** — `transient_failure_holds_and_retries`
  (2× `Transient` → `Held{1}`, `Held{2}` na MESMA faixa, 3ª busca
  funciona e toca; 3 buscas contadas; nenhum `Skipped`; backoff 2 s →
  4 s pelo relógio falso, sem sleep real) e
  `permanent_failure_skips_to_next` (`Permanent` → `Skipped{reason}`,
  a seguinte toca). Falha transitória no MEIO do DASH chega ao
  carregador pelo slot do `DashReader` e vale o hold; falha de decode
  de conteúdo completo é recusa (pula), como o TidalFast.
5. **Fim da fila** — `queue_end_releases_output`: `Finished` e então
  `QueueEnded`, `stop` registrado na saída (drena/libera), nenhuma
  escrita depois, `position_secs() == None`, thread estacionada.

## Testes (os 8 do briefing + extras)

`gapless_swap_does_not_restart_output` (1 start, frames contínuos,
ordem Finished→Started, pré-carga ENQUANTO a faixa 1 toca) ·
`pause_stops_all_writes` · `transient_failure_holds_and_retries` ·
`permanent_failure_skips_to_next` ·
`protected_track_is_skipped_to_next` · `queue_end_releases_output` ·
`seek_lands_within_one_second` (HttpFile, ±1 s) ·
`full_volume_is_passthrough` (byte a byte contra o decode direto do
fixture) — mais: `dash_track_plays_segments_serially` (init+3
segmentos em ordem, fluxo único),
`dash_seek_lands_within_one_second` (alvo 5 s no fragmento de
tfdt 4,04 s; init e segmento do alvo rebuscados),
`gapless_swap_with_different_params_restarts_output` (stop+start),
`half_volume_scales_the_samples` (cada amostra S16 conferida),
`next_and_prev_switch_tracks`, `append_next_plays_after_current`,
`hold_backoff_doubles_to_the_cap`, unidades de `apply_volume`,
fila (4), parser do MPD (8 portados do Talune), `tfdt` (2).

## Auto-revisão e preocupações

- **TTFS do DASH/BTS (carry-forward):** `decode()` da T3 carrega o MP4
  inteiro em memória (`read_to_end`), então a reprodução começa só
  depois do download completo — a busca serial de segmentos é real
  (uma `get_bytes` por segmento, na ordem, no ritmo do decode), mas não
  progressiva. HiRes comprido pode bater no teto de 256 MB
  (`Mp4TooLarge` → pula). Corrigir exige caminho fMP4 não-seekable no
  `decode.rs` (proibido reworkar nesta tarefa); anotado para o
  smoke ao vivo decidir a urgência.
- **"Re-fetch do manifesto quando a URL expira"** mapeado para a lei
  da interface: `FetchError` tem só duas classes (4xx = Permanente por
  lei) e o MPD é inline — cada hold/retentativa REderiva o plano
  (re-parse + re-busca de init/segmentos), que é o caminho pelo qual o
  app (T6) serve URLs frescas; 403-expirado chega como Permanente e
  pula, a menos que o app classifique como Transiente no `TidalFetcher`.
  Não implementei um "refetch once" interno: o teste de hold conta
  buscas 1:1 por tentativa e qualquer retry interno invisível
  quebraria a política observável.
- **Erros de dispositivo não têm evento:** a lei de `Event` não tem
  variante de erro de saída — falha de `write/start/pause/resume`
  emite `Stopped` e a razão se perde. O app deve tratar
  `Stopped` sem comando como falha de dispositivo (recuperação é F5).
- **Seek HttpFile = reabrir e descartar:** decodifica do começo até o
  alvo (a interface `Fetch` não tem Range e o `DecodedStream` não tem
  seek) — correto ±amostra, mas custa O(faixa) por seek. Como o
  briefing mandou ("reabre e descarta").
- **Hold é indefinido** para transitórios (como o TidalFast: espera a
  rede voltar); decode de conteúdo corrompido, porém, é Permanente
  (pula), então não há laço infinito por arquivo ruim.
- **Teto de avanço de 150 ms** é no-op com a semântica atual de
  `played_frames` (fake e ALSA contam frames aceitos, não ouvidos — o
  buffer do próprio dispositivo limita o avanço real); mantido como a
  porta do Talune (inofensivo, e passa a valer se a saída subtrair
  `delay` no futuro).
- **Corte gapless em moof:** `frag.mp4` não tem `elst`; o caminho do
  `mehd`/`trun` fica como está (aceito no briefing — o smoke dirá).
- Decisões documentadas no código: `Prev`>3 s recomeça; `Next` no fim
  da fila = `QueueEnded` (fim é fim); `AppendNext` não auto-toca;
  pré-carga recusada definitivamente pula na hora e a seguinte entra.

---

## Correções da revisão final do épico (F2) — commit `db3b04e` `fix(engine): Debug sem URLs e posição atômica única`

### 1 (IMPORTANTE) — Debug vazava a URL assinada do stream

O `derive(Debug)` em `ManifestSpec`/`PlayRequest` imprimia `url` (com
token na query) e o XML do MPD (que contém as URLs assinadas de
init/segmento). Substituído por impls manuais espelhando o
`ManifestSource` do `model` (`catalog.rs`): `"<stream url>"` para URL de
arquivo e URLs de init/mídia, `"<mpd xml>`" para o MPD inline.

**Auditoria de TODOS os tipos do engine com campos que carregam URL:**

| Tipo | Campos | Ação |
|---|---|---|
| `source::ManifestSpec` | `HttpFile{url}` (assinada), `Dash{mpd}` (XML com URLs assinadas) | Debug manual: `<stream url>` / `<mpd xml>` |
| `source::PlayRequest` | `manifest` | Debug manual, delegando ao manifesto redigido |
| `dash::DashManifest` | `init_url`, `media_url`, `explicit_urls` | Debug manual: `<stream url>` + contagem de URLs |
| `dash::Representation` (privado) | `base_url`, `media`, `initialization`, `list_urls` | Debug manual: placeholders + contagem |
| `player::Command` | `Vec<PlayRequest>` | Derive mantido — delega ao Debug redigido (provado no teste) |
| `queue::Queue` | `tracks: Vec<PlayRequest>` | Derive mantido — mesma delegação (provado no teste) |
| `player::Event` | `Skipped{reason}` | Derive mantido — razões são sem URL por contrato (`fetch_error_display_never_shows_the_url`) |
| `source::{FetchError, LoadError}` | razões | Derive mantido — sem URL por contrato |
| `dash::{DashError, Segment}`, `decode::*`, `ring::*`, `player::Status` | nenhum | — |
| internos `Hold`/`Current`/`NextSlot`/`PendingFinish`/`Opened`/`DashReader`/`LoadShared` | sem derive(Debug) | — |

Teste `debug_never_leaks_the_stream_url`: URL marcante
`https://x.example/stream?token=deadbeef` no manifesto HttpFile e DENTRO
do MPD (init + media) do pedido Dash; `format!("{:?}")` de
`ManifestSpec`, `PlayRequest` (HttpFile e Dash), `Command::Play{queue}`,
`Queue` e `DashManifest` já parseado — nenhum contém `deadbeef`,
`x.example` nem `https://`; placeholders conferidos.

### 2 (MINOR) — Corrida de taxa/frames em `PositionShared`

Rate e frames eram dois atômicos: na troca de faixa o leitor podia
emparelhar taxa nova com frames velhos. Agora é UMA `AtomicU64`:
taxa nos 20 bits baixos (todo rate real cabe; satura na máscara),
frames nos 44 de cima (saturam em ~1,7 × 10¹³ — anos de áudio; layout
documentado no tipo); palavra 0 = nada tocando. Sem locks (wait-free
como antes). Unidades: `position_word_roundtrips_and_saturates` (ida e
volta em 44.1/96/192 kHz, saturação de frames e de taxa, taxa 0 →
palavra 0) e `position_shared_sets_divides_and_clears` (set/divisão/
clear); a troca de taxa em si não é testável deterministicamente — os
testes existentes de posição (seek, queue-end, pausa) seguem verdes.

### 3 (MINOR) — `#[allow(dead_code)]` velhos no `FakeFetch`

`with_error` e `calls` são usados pelos testes de política de falha
desde o commit 2 — allows removidos; clippy `-D warnings` limpo.

Verificação: `nix develop -c cargo test -p tidalgpui-engine` → 41 lib +
4 integração ok; clippy `--all-targets -- -D warnings` ok;
`nix develop -c scripts/check.sh` → exit 0 (workspace inteiro, junto
com o trabalho concorrente em `crates/app`/`crates/tidal`). Um commit
atómico `db3b04e`, só em `crates/engine`.
