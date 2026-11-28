# Task 5 — relatório: `audio-out`, ALSA exclusivo `hw:` com reserva

Dois commits atômicos em `main` (PT, cada um verde):
- `cac21a8 feat(audio): reserva de dispositivo` — `exclusive/{mod,ring,reserve}.rs`,
  `lib.rs`, `Cargo.toml`/`Cargo.lock` (zbus `tokio` + tokio + log no Linux).
- `8d896eb feat(audio): saída ALSA exclusiva hw:` — `output.rs`, `linux.rs`,
  `exclusive/alsa_hw.rs`, `engine::{decode,ring}.rs`, resto do fio.

## Portado verbatim vs adaptado (TidalFast = blueprint, ruling da F5)

- **Verbatim (lógica idêntica, comentários em PT):** `reserve.rs` (dança em duas
  fases, PRIORITY=10, RequestRelease=false, thread própria + runtime
  current-thread, timeout 3 s, `owned()`); `ring.rs` (Shared/Ring/start_at +
  os 4 testes); `exclusive/mod.rs`: `candidates`, `encode`, `is_bit_perfect`,
  `relative_db`, `PROBED_RATES`, `Capabilities::describe`; `card_and_device`,
  `HwVolume` (ordem Master>PCM>Digital>Headphone>Speaker>LineOut, restore,
  `relative_db` sem passar o sistema); mapa de recusas EBUSY/EACCES/ENOENT.
- **Adaptado ao NOSSO `Output` (push síncrono):** sem thread de render —
  `write` entrega em loop `writei` com recover EPIPE→prepare (como o
  compartilhado); `played` em software, nunca zerado; `pause` = drain + close
  + **release da reserva**, `resume` = re-reserva + reabre sem zerar;
  `stop` = pause + esquece params. `ring.rs` fica como primitiva portada com
  testes (não fiada; `#[allow(dead_code)]` documentado). Sem timeout próprio
  de open: a reserva tem o dela (3 s) e as chamadas PCM voltam na hora —
  igual ao compartilhado (documentado no módulo). `HwVolume` sem `Mixer`
  guardado (abre→aplica→fecha; `Send`-seguro); restore no `Drop` do stream.
- **Do Talune, só o shape:** `StreamParams{bits,valid_bits}` +
  `Fallback { reason, message }` (com `FallbackReason{InUse,NotAllowed,NoDevice,Unsupported}`).
  O caminho Linux do monorepo NÃO foi portado (sem reserva, pause≠drain).
- **Motor:** toque mínimo e documentado — `decode.rs` preenche
  `bits/valid_bits` (FLAC hi-res → 32/24; AAC → 16/16); resto do motor
  intocado. Caminho padrão (`AlsaFactory::default()` → `default`
  compartilhado) byte a byte o de hoje.

## Testes (8 vinculantes + 2 ao vivo `#[ignore]`)

Todos escritos antes do fio (vermelho primeiro) e verdes depois:
- Vermelho em dois passos: (1) `mod.rs` sem `reserve`/`ring` → `E0583`;
  (2) `alsa_hw.rs` só com testes → `E0432/E0405`. Depois, implementação.
- `reserve_holds_against_second_claim`, `reserve_released_on_drop_and_on_pause`:
  **pegadinhas reais encontradas** — o filtro do filho re-exec precisa do path
  libtest (`exclusive::…`, sem prefixo `audio_out::`, senão o filho roda
  0 testes e passa vazio) e o tmpdir precisa de sufixo por teste (colisão de
  `create_dir` entre testes paralelos pulava em silêncio).
- `hw_open_probes_rates_in_order`, `ebusy_is_inuse_with_retry_then_fallback_reason`
  (4 tentativas, 3×150 ms, depois `Fallback{InUse}`), `eaccess_names_audio_group`,
  `pause_releases_and_resume_keeps_frames`, `encode_zero_pad_up`,
  `hw_volume_relative_never_above_system` — com dublês (`FakeTakes`,
  `FakeBackend` com roteiro de errno); `set_volume`/restore cobertos por
  `hw_volume_forwards_gain_and_restores_on_drop` (extra).
- Reserva rodada sob barramento privado: os testes re-exec sobem
  `dbus-run-session` com sessão privada (padrão TidalFast); sem o binário,
  pulam e o `check.sh` segue verde. Comandos:
  - `nix develop -c cargo test -p audio-out` (inclui reserva privada)
  - Ao vivo: `nix develop -c cargo test -p audio-out -- --ignored`
    (`live_hw_exclusive_open_holds_reservation`, + o `alsa_plays_silence_live`
    pré-existente; opcional `TIDALGPUI_TEST_HW=hw:0,0`).
- **Achado ao vivo:** no sandbox há um `sof-hda-dsp` (igual à máquina do
  autor). O teste ao vivo passou de verdade: reserva → open → probe recusou
  44,1 kHz com `Unsupported` tipado, 48 kHz abriu, silêncio tocou, pause
  soltou, resume retomou, stop fechou. O teste tenta [48k, 44.1k, 96k].

## Portas para a Task 6 (seletor)

`DeviceChoice::{Default,Hw(name)}`, `AlsaFactory{device}`, `devices()` (default
primeiro + `hw:C,D` com nomes humanos), `DeviceFormat`/`Capabilities`/`candidates`/
`encode`/`PROBED_RATES` públicos. `ExclusiveAlsaOutput::set_volume` existe
(com `#[allow(dead_code)]`) mas só a Task 6 o fia ao volume do jogador.

## Verificação

`cargo test -p audio-out -p tidalgpui-engine -p tidalgpui` (29+119+174 ok),
`cargo clippy --workspace --all-targets -- -D warnings` → 0,
`scripts/check.sh` → 0, `nix build .#default -L` → 0,
`timeout 8 ./result/bin/tidalgpui` → 124 (app viva; só warnings ambientes).
`flake.nix` **não** mudou: zbus é Rust puro e o `dbus` (dbus-run-session) já
estava nas dependências dinâmicas. Sem subagentes. `retry index.lock`
não foi preciso (um `git add`/`commit` por vez, com `sleep 2`).
