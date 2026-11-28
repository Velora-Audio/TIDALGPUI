### Task 2: escutas, histórico e estatísticas (Sonnet #medium) — `library`, `app`

Tabela `listens`, importação única do JSONL, gravação pelo play report, fusão local + remota, consultas de estatística (porta de `play_stats::report`).
- [ ] **Testes:** `a_listen_is_stored_with_track_artists_album_and_account`, `the_jsonl_log_is_imported_once_and_torn_lines_are_skipped`, `short_listens_stay_out_of_history_but_count_listening_time`, `a_play_reported_by_both_sources_within_a_minute_is_one_row`, `one_source_playing_twice_is_two_rows`, `report_totals_tops_buckets_hours_and_streaks`.
- [ ] **Commits:** `feat(library): escutas e estatísticas` + `feat(app): histórico a partir das escutas`.

