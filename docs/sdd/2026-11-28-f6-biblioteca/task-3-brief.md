### Task 3: favoritos em cache local (Haiku #medium) — `tidal`, `library`, `app`

A F3.5 já escreve favoritos com UI otimista. Aqui: linhas de favoritos em cache na `library` (servem offline), sincronização sem apagar nada em falha parcial, e os detalhes de API do recon (retry com o campo singular em 400; 404 no remover = feito).
- [ ] **Testes:** `save_retries_with_the_singular_field_on_400`, `unsave_treats_404_as_done`, `a_partial_or_failed_sync_deletes_nothing`, `saved_state_is_unknown_before_the_first_sync`.
- [ ] **Commit:** `feat(app): favoritos em cache local`.

