### Task 3: `engine`: sessão de fila e integridade (N4, GLM 5.3)

**Files:** Modify `queue.rs`, `player.rs`, `EngineHandle`; `crates/app` mínimo depois.

**Interfaces:**
- Snapshot/restore (regra 9): `EngineHandle::snapshot() -> EngineSnapshot { context_uri, order, pos, queued, current, shuffle, repeat }` + `Command::Restore(snapshot)`; restaurado PAUSADO na posição; rede fora segura a faixa (política F2 de hold já vale — alinhar `failed()` do recon: inacessível NÃO pula, posição mantida).
- Play/Space durante carregamento decide a faixa carregando (§34-44): `step_while_loading` — Next/Previous durante carregamento aplicam quando o contexto chega; nunca re-toca a anterior.
- [ ] **Step 1: Testes:** `restore_resumes_paused_with_exact_order`, `played_not_replayed_after_restore`, `next_while_loading_applies_when_known`, `unreachable_holds_position_not_skips`.
- [ ] **Step 5: Commit** `feat(engine): sessão da fila com restauração`.

