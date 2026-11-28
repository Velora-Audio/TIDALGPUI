### Task 5: `audio-out`: ALSA exclusivo com reserva (Muse contributor #xhigh)

**Files:** Create `crates/audio-out/src/exclusive/{mod.rs,reserve.rs,ring.rs,alsa_hw.rs}`; Modify `output.rs` (StreamParams ganha `bits: u8, valid_bits: u8` — default imune às chamadas da F2), `linux.rs` (enumeração `devices()` + nomes `hw:CARD,DEV`), Cargo.toml (zbus), flake.

**Interfaces:**
- `reserve.rs` (~verbatim do TidalFast): `org.freedesktop.ReserveDevice1.AudioN`, PRIORITY=10, RequestRelease=false até drop, thread própria + runtime current-thread, timeout 3 s, two-phase ReplaceExisting.
- `alsa_hw.rs` (blueprint TidalFast, adaptado ao NOSSO contrato `Output`): ordem reserve→open (timeout 6 s)→HwParams-probe (S16/S243/S32/S24LE-low/S32/Float nas 8 PROBED_RATES)→resample-OFF; buffer 100 ms×4; EBUSY→`InUse` (4×150 ms), EACCES→`NotAllowed` (msg de grupo de áudio), ENOENT→`NoDevice`; `pause` = drain + close + **release da reserva**; `resume` = reabre/re-reserva sem zerar frames; `stop` idem; HwVolume Master>PCM>…>LineOut com restore-on-drop (`relative_db` nunca acima do nível do sistema).
- `OutputError` ganha as recusas tipadas + `Fallback { reason, message }`; `AlsaFactory` vira `AlsaFactory { device: DeviceChoice::{Default, Hw(name)} }` com `devices()` enumerando.
- Bit-perfect: `StreamParams{bits, valid_bits}` + `encode()` LE zero-pad-up clamp (porta).
- [ ] **Step 1: Testes** (FakeBus para a reserva + `#[ignore]` ao vivo p/ o hw real; dbus-run-session na reserva como a referência): `reserve_holds_against_second_claim`, `reserve_released_on_drop_and_on_pause`, `hw_open_probes_rates_in_order`, `ebusy_is_inuse_with_retry_then_fallback_reason`, `eaccess_names_audio_group`, `pause_releases_and_resume_keeps_frames`, `encode_zero_pads_up`, `hw_volume_relative_never_above_system`. **Steps 2–5:** FAIL → implementar → PASS; commits `feat(audio): reserva de dispositivo` + `feat(audio): saída ALSA exclusiva hw:`.

