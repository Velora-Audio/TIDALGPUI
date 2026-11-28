### Task 7: fila de downloads e coleções mantidas (Sonnet #medium) — `library`, `app`

Fila persistida, concorrência 2 (1..6), pausar/retomar/repetir, cooldown, checagem de espaço, sincronização das coleções mantidas a cada 10 min. Rede medida: adiar (sem sinal da plataforma).
- [ ] **Testes:** `the_queue_keeps_to_its_limit_and_moves_on`, `a_stopped_jobs_late_answer_changes_nothing`, `the_queue_survives_a_restart`, `a_full_disk_pauses_every_download`, `rate_limits_double_the_cooldown_up_to_five_minutes`, `a_kept_playlist_follows_its_changes`, `an_empty_answer_does_not_release_a_kept_collection`.
- [ ] **Commit:** `feat(app): fila de downloads e coleções mantidas`.

