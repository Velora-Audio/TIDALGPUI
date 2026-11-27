### Task 10: `app`: painel de fila (N3, Mistral Large 4)

**Files:** Create `crates/app/src/shell/queue_panel.rs`; Modify `player_bar.rs` (botão Queue, drop-target).

**Interfaces:**
- Painel flutuante 334px, 8 da borda, r12, opaco; UMA área de rolagem: História (≤100, por último no fim, dim 0.55) → "Playing from" + Clear → linha tocando → "Playing next" + lixeira → "Next up from <context>"; `QueueFollow` (Playing from no topo até o usuário rolar); linha 60px/capa 44px; clique em Next-up pula (duplo clique ignora o 2º); cross remove (r. 11); drag reordena SÓ em Playing next (Next up nunca é alvo); fila vazia → drop no botão Queue da barra; "Save as playlist".
- [ ] **Step 1: Testes:** `panel_click_next_up_skips_once`, `drag_reorders_playing_next_only`, `clear_removes_only_manual`, `history_click_replays_that_context`. **Step 5: Commit** `feat(app): painel de fila`.

