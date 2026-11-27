> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 2 — `audio-out`: backend ALSA Linux (modo compartilhado)

**Status:** DONE
**Commit:** `2d489b0` `feat(audio): saída ALSA no Linux` (main, atômico, 6 arquivos)
**Data:** 2026-11-26

## Implementado

- `crates/audio-out/src/linux.rs` (novo, `#[cfg(target_os = "linux")]` via declaração em `lib.rs`):
  - `pub struct AlsaOutput` — `Output` ALSA em modo compartilhado.
  - `pub struct AlsaFactory { pub device: String }` com `Default` = `AlsaFactory { device: "default" }`;
    `OutputFactory::open()` devolve `Box<dyn Output>`, `name()` = `"alsa"`.
  - `start` valida params, fecha o PCM anterior e reabre com os novos (um novo `start` troca o formato,
    como documenta a trait); `write` valida params do buffer e faz `snd_pcm_writei` (`io_bytes().writei`)
    **em loop sobre o restante do bloco**; underrun (EPIPE/-ESTRPIPE) → `pcm.prepare()` + reescreve o
    mesmo trecho; `Ok(0)` → erro (proteção contra loop infinito); `pause` = drain + close (libera o
    dispositivo); `resume` = reabre com os mesmos params, idempotente se já aberto, sem zerar
    `played_frames`; `stop` = drain + close e limpa os params (write/resume depois dele → `Err(Failed)`);
    `played_frames` = contador próprio em software (frames aceitos por writei, nunca zera) — erro ≤ 1
    período, como pedido.
  - `configure` (hw/sw params) portado do Talune: `Access::RWInterleaved`, formato S16/S32 LE,
    `set_rate(rate, ValueOr::Nearest)`, canais, período 1024 / buffer 4096 (near), `start_threshold` =
    buffer size, `avail_min` = período/2.
  - Erros: `open`/EBUSY/ENOENT/ENODEV/ENXIO → `OutputError::Unavailable`, demais → `Failed`; mensagem
    só contexto + erro ALSA, nunca bytes de PCM.
  - Testes: `format_mapping_is_closed`, `default_factory_uses_default_device`, `alsa_output_is_send`
    (estáticos) + `alsa_plays_silence_live` (`#[ignore]`, abre `default`, `start` 44100/2/S16Le, escreve
    0,5 s de silêncio em chunks de 1024 frames, `stop`, confere `played_frames`).
- `lib.rs`: `#[cfg(target_os = "linux")] mod linux;` + `pub use linux::{AlsaFactory, AlsaOutput};`
- `crates/audio-out/Cargo.toml`: `[target.'cfg(target_os = "linux")'.dependencies]` com `alsa` e `libc`
  (`workspace = true`).
- Root `Cargo.toml` (`[workspace.dependencies]`): `alsa = "0.12"` (versão do Cargo.toml do Talune;
  0.12.1 é a mais recente, licença Apache-2.0/MIT segundo os metadados do crates.io) e `libc = "0.2"`
  (errno EPIPE/ESTRPIPE na classificação, como no Talune). `Cargo.lock` atualizado.
- `flake.nix`: **sem alteração necessária** — `alsa-lib` já está em `dynamic-libraries` (linha 40), que
  alimenta os `buildInputs` do devShell, e `pkg-config` já está em `build-dependencies`; o build linka
  contra o `alsa-lib` do Nix (verificado abaixo).
- `THIRD-PARTY.md`: novo verbete `### alsa (Apache-2.0/MIT)` na seção "Componentes de código" (crate
  `alsa` 0.12 + `alsa-lib` do sistema via flake).

## Portado do Talune vs escrito do zero

- **Portado** de `labs/monorepo-candidate/talune/audio/linux/src/output.rs` (mesmo autor; o caminho
  exato do brief não existe neste checkout, o análogo está em
  `/home/gusmunix/Developer/Velora Audio/labs/monorepo-candidate/talune/audio/linux/src/output.rs`):
  `configure` (hw/sw params, período 1024/buffer 4096, start threshold = buffer, avail_min = período/2),
  o loop de escrita com `io_bytes().writei`, a recuperação de underrun via `prepare`, drain no
  fechamento e o mapa de formatos.
- **Adaptado à trait nova do Task 1**: o Talune tinha `pause` por hardware (`snd_pcm_pause`) e `drain`
  separado, com `played_frames` via `delay()` do dispositivo; aqui `pause` = drain + **close** e
  `resume` = **reopen** com os mesmos params (semântica documentada da trait que o Task 5 usa), e
  `played_frames` é contador em software próprio.
- **Dropado (F5)**: modo exclusivo `hw:N`, `OutputMode`, `Fallback`, device listing (`CardIter`),
  `bit_perfect` e tudo relacionado a PipeWire-reserve.
- **Escrito do zero**: validação de params/buffer espelhando o `FakeOutput`, classificação de erros para
  `OutputError::{Unavailable, Failed}`, `AlsaFactory { device }` com `Default`, os testes e o live test.

## Evidência TDD

- **RED**: `linux.rs` só com o teste vivo referenciando `AlsaFactory` → `nix develop -c cargo test -p
  audio-out` falhou com `E0432` (unresolved import) — "não compila", como previsto no Step 2.
- **GREEN**: após a implementação, `nix develop -c cargo test -p audio-out` → `test result: ok.
  11 passed; 0 failed; 1 ignored` (o vivo fica `ignored` sem `--ignored`).

## Verificação (tudo via Nix)

- `nix develop -c cargo test -p audio-out` → ok, 11 passed / 1 ignored.
- `nix develop -c cargo clippy -p audio-out --all-targets -- -D warnings` → limpo (2 lints corrigidos:
  `collapsible_if` no drain, `unnecessary_cast` no writei — `Frames` é `usize` no alsa 0.12).
- `nix develop -c cargo fmt --all --check` → ok.
- `nix develop -c scripts/check.sh` → **exit 0** (fmt + clippy `--workspace --all-targets -D warnings`
  + `cargo test --workspace`).
- **Live**: `nix develop -c cargo test -p audio-out -- --ignored --nocapture` →
  `test linux::tests::alsa_plays_silence_live ... ok` — `test result: ok. 1 passed; 0 failed ... finished
  in 0.57s` (0,5 s de silêncio tocados de verdade no dispositivo real via KDE/PipeWire; exit 0).

## Self-review

- Semântica de pausa confere com a doc da trait: `pause` drena e libera (o `default` fica livre para
  outros apps), `played_frames` congela e `resume` reabre sem zerar — o engine do Task 5 depende disso.
- `write` durante pausa/stop → `Err(Failed)` (sem dispositivo aberto), params divergentes → `Err`;
  buffer não múltiplo do frame → `Err` — parity com o `FakeOutput`.
- Erros nunca carregam PCM: só contexto + mensagem do ALSA.
- Sem resampler (ruling F2): `set_rate(..., Nearest)` no modo compartilhado deixa o plug/PipeWire
  converter — documentado no doc do módulo.
- `#[cfg(target_os = "linux")]` em tudo; no macOS/Windows o crate continua só com as traits + fake.
- Commit atômico único, compila sozinho; `main` em `2d489b0`.

## Concerns / notas

- O caminho do brief para o fonte do Talune (`TidalGPUI/labs/monorepo-candidate/...`) não existe; usei
  o equivalente em `Developer/Velora Audio/labs/monorepo-candidate/talune/audio/linux/src/output.rs`.
- `flake.nix` não precisou de mudança (`alsa-lib` já estava nos `buildInputs` do devShell via
  `dynamic-libraries`); verifiquei o link real pelo teste vivo.
- `alsa = "0.12"` resolutionou para 0.12.1; adicionei `libc` além do pedido mínimo do brief porque a
  classificação de errno (EPIPE/ESTRPIPE) precisa das constantes — mesmo padrão do Cargo.toml do
  Talune.
- `played_frames` conta frames *submetidos* (aceitos por writei), não frames ouvidos pelo DAC — erro de
  até ~1 período/buffer, dentro do tolerado (≤ 1 período); após `stop` o drain garante que o buffer foi
  tocado antes de fechar.
