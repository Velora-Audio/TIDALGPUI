### Task 6: baixador de faixa (Muse #xhigh) — `tidal`, `engine`

GET em streaming com Range e timeout de ociosidade (não total); BTS e DASH montados em arquivo; cancelar com trava de commit; renovar URL expirada; erros tipados (disco cheio, indisponível, rate limit, protegido). Recon §0.4–0.5 (container do DASH FLAC; fetch atual inadequado).
- [ ] **Testes:** `a_cut_download_resumes_at_the_first_missing_byte`, `a_server_ignoring_range_restarts_from_zero_without_corruption`, `dash_segments_concatenate_into_a_file_that_decodes`, `a_protected_manifest_downloads_nothing`, `a_cancelled_job_leaves_nothing_on_disk`, `download_errors_never_show_the_signed_url`.
- [ ] **Commits:** `feat(tidal): busca em streaming com Range` + `feat(engine): baixador de faixa`.

