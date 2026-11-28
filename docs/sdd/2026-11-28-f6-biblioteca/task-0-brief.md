### Task 0: pendências da F3.5 (Sonnet #medium)

- Contexto novo descarta metadados das faixas da fila manual (a barra pode não atualizar quando elas tocam) — bug achado por leitura na revisão da F3.5.
- Liked Songs restaurada só com a primeira página após reinício ou troca de saída; restauração para quieta se uma página falha.
- [ ] **Testes:** `queued_track_metadata_survives_new_context`, `restored_liked_songs_context_has_every_page`, `restore_reports_a_failed_page`.
- [ ] **Commit:** `fix(app): metadados da fila manual e restauração completa`.

