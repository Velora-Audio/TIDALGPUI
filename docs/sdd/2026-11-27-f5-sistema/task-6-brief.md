### Task 6: `app`: seletor de dispositivo e status (Muse contributor #xhigh)

**Files:** Create `crates/app/src/shell/audio_output.rs`; Modify `settings.rs` (`audio_device: Option<String>`, `audio_buffer_ms: u32` default 100 (20..=500), `bit_perfect: bool` default false, `release_on_pause: bool` default true), `player.rs` (fábrica por settings; trocar dispositivo = restart limpo do engine — `RestartEngine` na referência).

**Interfaces:**
- UI do seletor: lista `devices()` (compartilhado `default` + hw:), status string por porta do TidalFast: `"Bit-perfect · 24-bit / 96 kHz → <device> (exclusive)"`, exclusivo-com-perda, fallback_reason (porquinho), razões compartilhadas (volume<100% desativa bit-perfect etc.); Linux mostra formato "conhecido quando tocar".
- [ ] **Step 1: Testes:** `picker_lists_devices_and_selects`, `status_names_bit_perfect_and_fallback_reason`, `device_change_restarts_engine_clean`, `bit_perfect_off_when_volume_below_100`. **Steps 2–5:** FAIL → implementar → PASS; commit `feat(app): seletor de saída com status`.

