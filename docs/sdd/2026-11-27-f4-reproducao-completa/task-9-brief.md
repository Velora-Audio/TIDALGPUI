### Task 9: `app`: persistência da sessão de fila (N2, GLM Flash)

**Files:** Create `crates/app/src/queue_session.rs`.

**Interfaces:**
- Regra 9 inteira no app: salvar no quit (e a cada troca de faixa? — TidalFast salva na saída; debounced 3 s) `queue.json` no dir state: snapshot do engine + fila manual + shuffle+ordem devidas + repeat + volume + now-playing aberto; iniciar o app NÃO toca (restaura pausado na posição); faixa salva que o TIDAL não tem mais → pula p/ a próxima do contexto; offline segura; sign-out apaga; per-conta.
- [ ] **Step 1: Testes:** `quit_and_restore_paused_at_position`, `missing_saved_track_skips_to_context_next`, `signout_clears_queue_session`. **Step 5: Commit** `feat(app): sessão de fila persistida`.

