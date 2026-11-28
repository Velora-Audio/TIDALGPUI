### Task 3: `app`: curtir e seguir (Sonnet #medium)

**Files:** `crates/app/src/favorites.rs`, player bar, track_table, cabeçalhos.

- Entidade `Favorites` compartilhada (ids por tipo, por conta, limpa no sign-out) com toggle otimista, rollback + toast na recusa, geração por item. Coração da barra (hoje morto), da linha, do cabeçalho; Follow no artista.
- [ ] **Testes:** `like_toggles_optimistically`, `like_refusal_rolls_back_and_toasts`, `late_response_does_not_undo_user_toggle`, `heart_state_follows_ids_cache`, `signout_clears_favorites_state`.
- [ ] **Commit:** `feat(app): curtir e seguir com rollback`.

