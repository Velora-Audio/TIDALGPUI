### Task 5: loja de downloads e espaço em disco (Sonnet #medium) — `library`, `desktop-platform`

Tabelas `downloads` (id, container, codec, qualidade, tamanho, metadados) e `download_contexts`; arquivos por conta 0700; `.part` → fsync → rename → linha; reconciliação ao abrir; `available()` de espaço livre.
- [ ] **Testes:** `an_entry_is_kept_only_when_the_file_matches_its_size`, `partial_and_orphan_files_are_swept_on_open`, `a_released_track_stays_while_another_collection_keeps_it`, `a_lossy_copy_never_satisfies_a_lossless_request`, `free_space_is_answered_through_the_nearest_existing_folder`, `signed_out_account_files_are_not_readable`.
- [ ] **Commit:** `feat(library): loja de downloads`.

