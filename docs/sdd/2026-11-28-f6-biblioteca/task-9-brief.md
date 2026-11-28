### Task 9: modo offline e sessão offline (Muse #xhigh) — `tidal`, `app`

Ajuste de modo offline, guarda HTTP, estado logado-offline, contexto que cai para o que está baixado (na ordem do contexto) e contexto "todos os downloads", restauração da fila salva, escutas offline enfileiradas para o relatório, reconexão. Detecção por `ApiError::Network` + chave manual.
- [ ] **Testes:** `offline_mode_refuses_every_request_until_turned_off`, `a_start_without_network_enters_the_offline_session`, `a_refused_grant_still_signs_out`, `an_unreachable_context_plays_what_is_downloaded_in_its_order`, `offline_listens_are_queued_for_the_account`, `going_offline_keeps_the_queue_session`.
- [ ] **Commits:** `feat(tidal): guarda de modo offline` + `feat(app): sessão offline`.

