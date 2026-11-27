> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 1 — `audio-out`: traits de saída e falso dispositivo

**Status:** DONE
**Commit:** `2abd6df` `feat(audio): saída de áudio e falso dispositivo`
**Data:** 2026-11-26

## Implementado

Crate `audio-out` (lib `audio_out`, sem TIDAL, sem dispositivo de áudio, sem `alsa`):

- `crates/audio-out/src/output.rs`
  - `PcmFormat { S16Le, S32Le }` (+ `bytes_per_sample()`).
  - `StreamParams { sample_rate: u32, channels: u16, format: PcmFormat }` (+ `frame_size()`).
  - `PcmBuffer { params, bytes }` — intercalado, little-endian; **`Debug` manual** que mostra
    só `params` e o tamanho (`N bytes`), nunca os bytes (restrição global "sem PCM em log").
  - `trait Output: Send` com `start`/`write`/`pause`/`resume`/`stop`/`played_frames`, portado
    do Talune (`talune-player/src/output.rs`) e adaptado: sem tipos de `talune-protocol`;
    documentado que `pause` drena e libera o dispositivo e `resume` reabre **sem zerar**
    `played_frames`.
  - `trait OutputFactory: Send + Sync` com `open()` e `name()`.
  - `OutputError` via `thiserror` (`workspace = true`): `Unavailable` →
    "dispositivo de áudio indisponível: {0}", `Failed` → "erro no dispositivo de áudio: {0}".
- `crates/audio-out/src/fake.rs` — `#[cfg(any(test, feature = "test-support"))] pub mod fake`
  (mesmo padrão do `test_server` do crate `tidal`):
  - `FakeOutput` com interior mutability (`Arc<Mutex<State>>`): registra os params de cada
    `start` (Vec), cada `write` aceito como `WriteRecord { frames, at: Instant }`, contadores
    de pausas/resumes/stops (transições efetivas; repetir é idempotente) e contador próprio
    de `played_frames` (cumulativo, nunca zera).
  - `write` durante pausa e após `stop` → `Err(OutputError::Failed(...))`; `write` com params
    diferentes do último `start` → `Err(Failed)`; buffer não múltiplo do frame → `Err(Failed)`.
  - Padrão de observação **escolhido e documentado** no doc de módulo:
    `FakeOutput::shared() -> (Box<dyn Output>, FakeStats)`; o motor fica com o box e o teste
    observa pelo handle `FakeStats` (`Send + Sync`, travado por teste).
  - `FakeFactory` (`name() == "fake"`), `WriteRecord` público.
- `lib.rs`: `mod output` + re-exports na raiz; `#[cfg(any(test, feature = "test-support"))] pub mod fake;`
  (mesmo padrão do `test_server` do crate `tidal`).
- `Cargo.toml`: `thiserror = { workspace = true }` (já no root) e feature `test-support = []`.
  Root `Cargo.toml` intocado; `Cargo.lock` atualizado. Sem `alsa`, sem dispositivo (fica para o Task 2).

## Evidência TDD

- **RED** (`nix develop -c cargo test -p audio-out` com stubs `todo!()` e `PcmBuffer` com
  `Debug` derivado):
  `test result: FAILED. 1 passed; 7 failed` — falharam os 6 de comportamento (panics em
  `todo!()`) e `pcm_buffer_debug_hides_bytes` com vazamento real:
  `byte 222 (0xDE) vazou em "PcmBuffer { ..., bytes: [222, 222, ...] }"`.
- **GREEN** (mesmo comando após implementar):
  `test result: ok. 8 passed; 0 failed` — os 4 testes do brief verbatim
  (`fake_records_writes_and_frames`, `pause_resume_keeps_frame_count`,
  `write_with_mismatched_params_is_error`, `error_display_has_no_pcm`) + extras
  (`stop_ends_the_stream_and_restart_continues`, `fake_factory_opens_named_output`,
  `fake_types_are_send_sync`, `pcm_buffer_debug_hides_bytes`).

## Verificação

- `nix develop -c cargo test -p audio-out` → `8 passed; 0 failed`.
- `nix develop -c cargo clippy -p audio-out --all-targets -- -D warnings` → limpo
  (2 lints corrigidos no caminho: `useless_vec`, `manual_is_multiple_of`).
- `nix develop -c cargo check -p audio-out --features test-support` → limpo, sem warnings.
- `nix develop -c scripts/check.sh` → fmt + clippy workspace + testes do workspace, tudo ok
  (91 do tidal, 28, 8, 5, 8 + doc-tests).

## Arquivos

- Criados: `crates/audio-out/src/output.rs`, `crates/audio-out/src/fake.rs`
- Modificados: `crates/audio-out/src/lib.rs`, `crates/audio-out/Cargo.toml`, `Cargo.lock`
- Commit: `2abd6df feat(audio): saída de áudio e falso dispositivo` (direto no main, sobre `db766f8`)

## Auto-revisão

- Nomes ipsis litteris do brief: `PcmFormat`, `StreamParams`, `PcmBuffer`, `Output`,
  `OutputFactory`, `OutputError`, `FakeOutput`, `FakeFactory`; assinaturas das traits
  exatamente como no brief (verificado contra o texto).
- Erros com os textos exatos do brief via `thiserror::Error`; sem PCM em `Debug`/`Display`
  (`PcmBuffer` com `Debug` manual testado; `OutputError` só carrega mensagens; nada do fake
  guarda bytes — testado com bytes marcantes `DE AD BE EF` no caminho real de erro).
- Decisões documentadas no código (escolhidas dentro da latitude do brief):
  - pausa/resume contam só transições efetivas; `pause`/`resume` sem fluxo → `Err(Failed)`;
  - `stop` é idempotente (Ok) e conta só transições;
  - `played_frames` é cumulativo entre restarts (não zera no novo `start`);
  - write antes de `start` e buffer não múltiplo do frame também são `Err(Failed)`.
- O `output.rs` em si não tem teste próprio de comportamento além do Debug (o resto do
  contrato é exercitado pelos testes do fake).

## Preocupações

- Baixas: as semânticas de pausa/resume/stop acima são escolhas minhas documentadas; o
  Task 2 (ALSA) deve seguir o contrato do doc da trait (drenar/liberar na pausa, retomar
  sem zerar `played_frames`) e o Task 5 pode confiar nos contadores do fake como estão.
- `Cargo.lock` entrou no commit (3 linhas: thiserror como dependência do `audio-out`).
