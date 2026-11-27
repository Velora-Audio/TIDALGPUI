### Task 6: `engine`+`app`: crossfade, limiter e adaptativo (N4, GLM 5.3)

**Files:** Create `crates/engine/src/{crossfade.rs,limiter.rs,adaptive.rs}`; Modify `player.rs`, `crates/app/src/player.rs`.

**Interfaces:**
- Crossfade: equal-power (sin/cos), ≤ `MAX_CROSSFADE_MS = 12_000` configurável; só em fim natural com próxima pré-carregada PRONTA; taxas iguais (diferentes = gapless seco); volume 1.0/bit-perfect → 0; skip manual derruba o `outgoing` (como o recon).
- Limiter: `catch_overs` (passthrough bit-exato abaixo do full scale; só overs do crossfade clampeados); mesmo ganho nos dois canais; look-ahead 8 ms, release 100 ms. Cadeia: anel → volume → limiter → saída. Config `crossfade_secs: u32` nas Settings (default 0 = desligado, paridade TidalFast default? — ver recon; documente o default escolhido).
- Adaptativo: `Meter` no buffer do engine (janelas 8 s, `KEEP 0.95`/`UP 0.85` após 2, stall desce ≥1); o engine EMITE `Event::QualitySuggestion(quality)`; o `app` aplica na RESOLUÇÃO DA PRÓXIMA faixa (nunca acima da pedida). Nada de troca no meio da faixa.
- [ ] **Step 1: Testes:** `crossfade_equal_power_and_cap`, `crossfade_only_natural_and_equal_rate`, `bit_perfect_disables_crossfade`, `limiter_passthrough_below_full_scale`, `adaptive_suggests_down_on_stall`, `suggestion_never_above_requested`. **Step 5: Commits** `feat(engine): crossfade e limiter` + `feat(app): qualidade adaptativa entre faixas`.

