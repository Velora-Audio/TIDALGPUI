### Task 8: reprodução local (Muse #xhigh) — `engine`, `app`

`ManifestSpec::LocalFile`, `LibraryResolver` no app (local primeiro quando há arquivo válido para a qualidade pedida), metadados vindos da `library`.
- [ ] **Testes:** `a_local_flac_and_a_local_dash_file_play_gapless`, `local_reads_do_not_feed_the_adaptive_meter`, `a_downloaded_track_resolves_without_any_request`, `a_missing_local_file_skips_instead_of_holding`, `local_manifest_debug_hides_the_path`.
- [ ] **Commits:** `feat(engine): arquivo local como fonte` + `feat(app): resolver da biblioteca`.

