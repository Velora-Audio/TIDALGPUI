> Origem: `/tmp/opencode/f2-final-review.md` — sessão `ses_de6e9a132ffeXOkoje0yXYPY8P` "Recriar TidalFast em GPUI-KIT com Rust" (orquestrador), escrito em 2026-11-27. Cópia integral; o original permanece em /tmp (volátil).
> Revisão final (épico) do fechamento da fase F2 (tocar), contra o plano `../superpowers/plans/2026-11-26-f2-tocar.md` e o ledger.

# F2 "Tocar" — revisão final de épico (revisor fresco, read-only)

Escopo: `git diff db766f8..HEAD` (18 commits, 7 tarefas). Verificado por leitura
estática contra o plano (`docs/superpowers/plans/2026-11-26-f2-tocar.md` —
Global Constraints + Review Focus) e o ledger.

## Veredito por área

| Área | Veredito |
|---|---|
| 1. Segredos / URLs de stream | **1 IMPORTANT** (Debug derivado no engine carrega URL com token), 1 MINOR latente nos DTOs |
| 2. Fronteira de DRM ponta a ponta | OK com 1 MINOR (BTS `drmData` não varrido) — cadeia DTO → MPD → Permanent→Skipped → resolve-por-faixa está íntegra, sem pânico, sem download de protegido |
| 3. Threads / ownership | OK — `block_on` nos loaders é thread std externa num runtime multi-thread (seguro); callback usa canal unbounded (`send_blocking` nunca bloqueia); `EngineHandle::send` ignora desconexão e o `Drop` dá join sem risco de travar > ~1 período de ALSA. 1 MINOR: corrida rate/frames na posição |
| 4. Gapless entre módulos | OK — pré-carga a ≤15 s numa thread carregadora dedicada (não bloqueia a thread de áudio); anel de 3 s com contrapressão; troca no mesmo params mantém um único `start` e `played_frames` contínuo; params diferentes fazem stop+start. Testes cobrem os dois casos |
| 5. Consistência | OK com 1 MINOR (429 classificado como Permanent no app, contra o contrato do `Fetch`) — volume f32 0–1 com clamp dos dois lados e teto de 150 ms no fio; posição em frames internamente e secs só no handle; taxonomia FetchError/LoadError/DecodeError/DashError/OutputError/ApiError coerente |
| 6. Leftovers | 1 MINOR (allows stale); sem TODO/FIXME; features usadas |
| 7. Docs vs código | 1 MINOR (`docs/testing/f2-notas.md` não existe); 1 MINOR de estado (fila toda recusada durante play deixa motor tocando fila velha) |

## Achados

1. **IMPORTANT — `Debug` derivado no engine imprime a URL assinada (token na query).**
   `crates/engine/src/source.rs:32` (`ManifestSpec::HttpFile { url }`),
   `source.rs:48` (`PlayRequest`), `crates/engine/src/player.rs:49` (`Command::Play { queue }`)
   e `crates/engine/src/dash.rs:42` (`DashManifest`: `init_url`, `media_url`,
   `explicit_urls`) dérivam `Debug` com a URL/MPD crus. A constraint global da
   fase é "segredos nunca em log/Debug/Display" e a F1 corrigiu exatamente essa
   classe de vazamento; aqui `model::ManifestSource` ganhou Debug manual que
   redige (`<stream url>`), mas os tipos equivalentes do engine não. Nada loga
   esses tipos hoje, porém qualquer `{:?}`/pânico no caminho de comandos vaza o
   token. **Fix:** `Debug` manual que redige a query da URL e o XML do MPD em
   `ManifestSpec`/`PlayRequest`/`Command`/`DashManifest` (teste estilo
   `manifest_debug_hides_stream_urls_and_tokens`).

2. **MINOR — `Debug` derivado latente nos DTOs de manifesto.**
   `crates/tidal/src/dto/playback.rs:20` (`PlaybackInfoDto.manifest` — base64 com
   a URL), `:35` (`BtsManifestDto.urls`), `:57` (`uri` da data: URL). São
   `pub(crate)` e nunca impressos hoje; mesmo padrão de risco do item 1.
   **Fix:** remover o derive ou redigir.

3. **MINOR — BTS com `drmData` não é recusado na fronteira do `tidal`.**
   `BtsManifestDto` (`dto/playback.rs:35-40`) não tem campo `drm_data`; o plano
   lista `drmData` como marcador de recusa, e o engine não varre BTS
   (`HttpFile` vai direto ao `get_bytes`). Um manifesto BTS protegido só por
   `drmData` passaria para download. `encryptionType`/`keyId`/`ContentProtection`
   (MPD) e `drmData` do OpenAPI estão cobertos. **Fix:** adicionar
   `drm_data: Option<serde_json::Value>` ao `BtsManifestDto` → `StreamProtected`.

4. **MINOR — corrida rate/frames na posição compartilhada.**
   `crates/engine/src/player.rs:124-136`: `PositionShared` grava `rate` e
   `frames` em dois atômicos; na troca de faixa o leitor pode parear taxa nova
   com frames antigos (1 tique de 250 ms de posição errada). **Fix:** empacotar
   (rate, frames) num único `AtomicU64` ou usar `Mutex`.

5. **MINOR — 429 de stream é classificado `Permanent`, não `Transient`.**
   `crates/app/src/player.rs:572-577`: só 5xx e `Network` viram `Transient`;
   429 cai no braço permanente → a faixa é pulada. O contrato do `Fetch`
   (`engine/src/source.rs:65-67`) e o plano (T5) dizem que 429 é transitório
   (segurar com backoff). **Fix:** incluir `status == 429` no braço
   `FetchError::Transient`.

6. **MINOR — `#[allow(dead_code)]` obsoletos.**
   `crates/engine/src/player_tests.rs:164,175` (`FakeFetch::with_error`/`calls` —
   ambos usados pelos testes de política de falha) e
   `crates/app/src/runtime.rs:24` (`runtime()` — hoje usada pelo
   `TidalFetcher`). **Fix:** remover os allows.

7. **MINOR — nota de plataforma da F2 não existe.**
   O plano ("Saída da F2") manda anotar o roteiro Linux-only em
   `docs/testing/f2-notas.md`; o diretório só tem `f0-`/`f1-macos-windows.md`.
   **Fix:** criar o arquivo com a nota (ALSA compartilhado; macOS/Windows no
   áudio entram na F5).

8. **MINOR — fila nova toda recusada durante uma reprodução deixa o motor tocando a fila velha com a UI em `Notice`.**
   `crates/app/src/player.rs:281-295`: se a resolução do `play_ids` corrente
   falha por completo, nenhum `Play`/`Stop` vai ao motor — o engine segue a
   fila anterior enquanto o estado mostra o aviso. **Fix:** mandar
   `Command::Stop` (ou re-enviar a fila velha) nesse ramo.

9. **MINOR (nota, accepté pelo ruling F6) — perfil de memória de download inteiro.**
   `Fetch::get_bytes` baixa o arquivo inteiro (`app/src/player.rs:568`) e o
   `DashReader.pending` (`engine/src/dash.rs:648`) só cresce — no fim da faixa o
   track todo está em RAM. Consistente com o ruling "sem store/cache até a
   F6", e a pré-carga não bloqueia a thread de áudio (thread própria), mas
   vale registrar que HiRes longo = pico de RAM alto. **Fix:** nenhuma agora;
   F6 cobre.

## O que foi verificado e está OK

- DRM: recusa tipada antes de qualquer download nos dois layers
  (`dto/playback.rs` encryptionType/keyId/drmData/ContentProtection;
  `engine/src/dash.rs:176` + `source.rs:300` parse antes do 1º fetch);
  recusa vira `Skipped` + avanço (nunca pânico/aborto), com teto de 5 skips
  seguidos (`player.rs:40,1235`); resolve do app pula por faixa
  (`player.rs:494`).
- Review Focus 2 (downgrade visível): `actual_quality` do manifesto flui até o
  pill (`player.rs` → `PlayerState::Playing` → `quality_pill.rs`); testado.
- Review Focus 3 (pausa sem CPU): `pause` drena/libera o dispositivo e a
  thread estaciona em `recv`/`recv_timeout`; loaders parkem no portão
  (condvar, sem polling). Testado com `FakeOutput`.
- Review Focus 4/5: hold 2 s→15 s na mesma faixa com `Held`; permanente pula;
  fim de fila emite `QueueEnded` + `stop`. Testados.
- `PcmBuffer`/`OutputError`/`FetchError`/`DecodeError` nunca carregam PCM nem
  URL; `get_bytes` usa `without_url()`; logs do `tidal` só caminho sem query.
- `EngineHandle::send` pós-fechamento é no-op seguro; `Drop` envia `Shutdown` e
  dá join; o callback do motor entra por canal unbounded.

**F2 precisa de correções: [1 — Debug derivado vaza URL de stream com token nos tipos do engine (source.rs/player.rs/dash.rs)]**
