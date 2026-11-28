### Task 1: `desktop-platform`: instância única (N1, DeepSeek #max)

**Files:** Create `crates/desktop-platform/src/instance.rs`; Modify `lib.rs`, Cargo.toml, root Cargo.toml se deps (nenhuma esperada — lock+socket puro).

**Interfaces:**
- PORTA ~verbatim de `labs/TidalFast/src/single_instance.rs` (leia o recon §1; `fastframe-instance` é a referência): lock file no dir privado per-usuário + socket Unix (Linux/macOS; path ≤104 bytes → tmpdir), `Instance::claim(app_id, profile) -> Option<Guard>`; protocolo `tidalgpui:<verb>` → `ok`/`now <snapshot>`; `ControlCommand::{Show, PlayPause, Play, Pause, Next, Previous, SeekBy(f64), VolumeBy/SetVolume, ToggleMute, SetShuffle/CycleRepeat, SetRepeat, SeekTo(f64), ToggleSaved, PlayUri(String), PlaySearch(String), OpenLink(String)}` com validação na fronteira (uri ≤128, search ≤200, id ≤64 alnum/`-`); `Guard { commands: Receiver<ControlCommand>, now_playing: atualizável, waker }` — a thread listener SÓ enfileira e acorda, nunca toca estado do app; nome por perfil (`tidalgpui-<profile>`); verbos desconhecidos sem resposta.
- `#[cfg(test)]` com dois claims, handoff de verbos, limites de validação.

- [ ] **Step 1: Testes:** `second_claim_hands_over_and_show_focusses_first`, `verbs_validate_at_boundary` (uri 129 chars → sem resposta; search 201; id com `*`), `guard_queues_and_wakes`, `profile_slot_names`. **Steps 2–4:** FAIL → portar → PASS. **Step 5: Commit** `feat(platform): instância única com protocolo de verbos`.

