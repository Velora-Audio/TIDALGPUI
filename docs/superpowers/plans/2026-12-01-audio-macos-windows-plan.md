# Shared audio macOS+Windows Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Tocar música no macOS (CoreAudio) e no Windows (WASAPI compartilhado), fechando o `NoAudio` fora do Linux.

**Architecture:** Dois backends push em `audio-out` nos moldes do monorepo talune-app (`audio-v1.1.0`): AudioUnit HAL pedindo a taxa da faixa no mac, `EventsShared` com `autoconvert` no Windows; ambos adaptados ao nosso contrato `Output`, fiação mínima no player.

**Tech Stack:** Rust 1.98, `coreaudio-rs 0.14`, `rtrb 0.3`, `objc2-audio-toolbox 0.3`, `wasapi 0.26`.

**Spec:** `docs/superpowers/specs/2026-12-01-audio-macos-windows-design.md` — o plano argumenta a partir dele; executores leem os dois.

## Global Constraints

- Edition 2024; `#![deny(unsafe_op_in_unsafe_fn)]`; zero `unsafe` novo neste plano.
- `audio-out` não conhece TIDAL, rede ou decode; erros nunca carregam bytes de PCM; mensagens curtas em PT-BR.
- TDD nos crates sem UI; `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` do crate verdes.
- Commits atômicos em inglês convencional (`feat(audio): ...`); sem push sem pedir.
- Windows aqui é só verificação de compilação (`--target`); fumaça de runtime é do autor.
- Sandbox: `~/.cargo` e `~/.rustup` bloqueiam escrita — todo comando cargo/rustup usa `CARGO_HOME=/tmp/cargo-home RUSTUP_HOME=/tmp/rustup-home`.
- Método de execução já definido: um implementador por worktree/branch (esta sessão), resto inline no orquestrador; revisão do agente por diff do orquestrador (economia de tokens, registrado).

## Review Focus

1. Dispositivo removido no meio da faixa → `write` falha `NoDevice`, nunca trava (mac: `AliveListener`; win: `StreamInvalidated` reabre uma vez). Pino: teste de mapeamento de erro + checagem ao vivo do autor.
2. `write` com params divergentes do fluxo → `Failed`, sem tocar no dispositivo. Pino: teste unitário em cada backend.
3. `pause` sem stream e `resume` sem params → `Ok` e `Failed` respectivamente. Pino: testes unitários.
4. `played_frames` nunca anda para trás através de pause/resume. Pino: teste ao vivo ignorado (`#[ignore]`) com silêncio.
5. Formato que o SO recusa (ex.: taxa fora do mix) → `Unsupported` tipado, nunca mudo. Pino: teste de mapeamento + checagem ao vivo do autor.

## File Structure

- `crates/audio-out/src/coreaudio.rs` (CRIAR — já redigido na base): backend macOS. Responsabilidade: ciclo abrir→tocar→pausar→retomar→parar sobre a AudioUnit padrão.
- `crates/audio-out/src/wasapi.rs` (CRIAR — Task 1): backend Windows. Responsabilidade: idem sobre WASAPI compartilhado.
- `crates/audio-out/src/lib.rs` (Task 3): registra `mod coreaudio` (`cfg macos`) e `mod wasapi` (`cfg windows`) + reexports.
- `crates/audio-out/Cargo.toml`, `Cargo.toml` (base, orquestrador): deps por `cfg` — já redigidas, só comitar.
- `crates/app/src/player.rs` (Task 3): `system_outputs` usa `CoreAudioFactory` no mac, `WasapiFactory` no win.
- `THIRD-PARTY.md` (Task 3): entradas coreaudio-rs/rtrb/objc2-audio-toolbox/wasapi (MIT, conferir textos).
- `CHANGELOG.md` (Task 6): entrada da entrega.
- `docs/superpowers/ledger.md` (Task 6): linhas de veredito por tarefa.

## Task 1: backend WASAPI (agente, worktree própria)

**Files:**
- Create: `crates/audio-out/src/wasapi.rs` (único escritor; não tocar em mais nada)
- Worktree: `/Users/gusmunix/Developer/TIDALGPUI/.worktrees/audio-wasapi`, branch `feat/audio-wasapi` (criada pelo orquestrador a partir de `feat/audio-base`)

**Interfaces:**
- Consumes: `crate::output::{Output, OutputError, OutputFactory, PcmBuffer, PcmFormat, StreamParams}` (existem; ler `output.rs`).
- Produces: `pub struct WasapiFactory` (unit; `name()` = `"wasapi"`), `pub struct WasapiOutput`; ambos `Send`.
- Referência exata: `/Users/gusmunix/Developer/talune-app/audio/windows/sidecar/src/win.rs` — portar `WasapiOutput`, `open_shared`, `plan_write`, `drain_measured`, `reopen_shared_default`, `output_error`; NÃO portar `ContainerMap`, `pipe.rs`, `session/`, `default.rs`, exclusivo.
- Mapa de erros: `DEVICE_INVALIDATED`→`NoDevice`, `UNSUPPORTED_FORMAT`→`Unsupported`, `DEVICE_IN_USE|EXCLUSIVE_NOT_ALLOWED`→`InUse`, `ELEMENT_NOT_FOUND|DeviceNotFound`→`NoDevice`, resto→`Failed`.

- [ ] **Step 1: Escrever o teste que falha** — `wasapi.rs#tests`: `write` antes de `start` falha; `start` com taxa 0 falha; params divergentes falham. (Compilam só no alvo Windows; ver passo 4.)
- [ ] **Step 2: Implementar `WasapiFactory`/`WasapiOutput`** — `open()` não toca no dispositivo; `start` valida (taxa>0, canais>0, `S16Le|S32Le` senão `Unsupported`), drena+fecha o anterior, abre (`initialize_mta`, enumerador, dispositivo padrão via `get_default_device`, `WaveFormat::new(bits, valid, &SampleType::Int, rate, canais, None)`, `EventsShared { autoconvert: true, buffer_duration_hns: default_period }`, render + evento + tamanho do buffer); `write` consome o bloco inteiro em loop (espera no evento), `submitted` conta frames aceitos; `played_frames = submitted − padding`; `pause` drena (teto 2 s) + `stop_stream` + solta cliente/render/evento; `resume` reabre; `stop` drena + solta + limpa params; `StreamInvalidated` no `write` reabre uma vez.
- [ ] **Step 3: Checar compilação Windows** — `CARGO_HOME=/tmp/cargo-home RUSTUP_HOME=/tmp/rustup-home cargo check -p audio-out --target x86_64-pc-windows-msvc --tests` (instalar o alvo antes com `rustup target add`; se falhar por rede/toolchain, reportar e parar). Esperado: zero erros.
- [ ] **Step 4: Commitar** — `git add crates/audio-out/src/wasapi.rs`, `git commit -m "feat(audio): backend WASAPI compartilhado (Windows)"` na branch da worktree. Reportar SHA + saída do check.

## Task 2: verificar CoreAudio no mac (orquestrador, inline)

**Files:** `crates/audio-out/src/coreaudio.rs` (já na base); sem arquivos novos.
- [ ] Compilar e testar: `cargo test -p audio-out` (com `CARGO_HOME` de `/tmp`); corrigir o que quebrar. Esperado: testes mac verdes (o ao vivo segue `#[ignore]`).
- [ ] Commitar fixes na base se houver.

## Task 3: merge da base + fiação + THIRD-PARTY (orquestrador, inline, após Tasks 1–2)

**Files:** `crates/audio-out/src/lib.rs`, `crates/app/src/player.rs`, `THIRD-PARTY.md`.
- [ ] Revisar o diff do agente (Task 1) e fazer merge `--no-ff` para `main`: `feat/audio-base`, `feat/audio-wasapi`, `feat/audio-coreaudio`.
- [ ] Registrar os módulos por `cfg` + reexports; `system_outputs`: mac→`CoreAudioFactory`, win→`WasapiFactory` (imports sob `cfg`); THIRD-PARTY com as 4 entradas.
- [ ] `cargo fmt --check`, `cargo clippy -p audio-out --all-targets`, `cargo test -p audio-out`, `cargo build -p tidalgpui`. Esperado: tudo verde (só os 6 warnings prévios do Linux).

## Task 4: marca losango + toggle (orquestrador, inline, independente)

**Files:** já alterados na árvore (`shell/sidebar.rs`, `shell/top_bar.rs`, `shell/mod.rs`, `shell/window.rs`, testes, 2 SVGs).
- [ ] Revisar diff, `cargo fmt --check`, commitar em `feat/sidebar-toggle`: `feat(shell): marca losango e toggle após semáforos no macOS`.

## Task 5: check Windows (orquestrador, após Task 1)

- [ ] `cargo check -p audio-out --target x86_64-pc-windows-msvc --tests` com os HOME de `/tmp`. Se o alvo não instalar, registrar a lacuna e seguir (fumaça do autor cobre).

## Task 6: changelog + fumaça (orquestrador, após Task 3)

- [ ] Merge `--no-ff` de `feat/sidebar-toggle` para `main`; entrada no `CHANGELOG.md`; linhas no `ledger.md`.
- [ ] Subir o app e tocar 44,1 kHz, 48 kHz e hi-res no mac; reportar o resultado como última mensagem desta sessão.
