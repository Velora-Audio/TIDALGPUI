# F6 Biblioteca: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Biblioteca local: crate `library` (SQLite por conta) com escutas, histórico e estatísticas; cache de favoritos; salvar para depois e buscas recentes; downloads (loja em disco, baixador, fila, coleções mantidas); reprodução local; sessão offline. **Critério de saída:** num processo novo, sem rede nenhuma, o app toca downloads.

**Referência:** `docs/recon/f6-recon-library.md` (achados §0, storage map §1, Talune revisado §2, nosso estado §3, DRM §4, fatia §5). Inventário de tela: `docs/reference/inventario-egui/d-conta.md` (downloads, save later, activity) e `b-paginas.md` (páginas de coleção). Talune revisado (`Velora Audio/talune-core`) é a base de esquema; o monorepo é só mapa.

**Architecture:** `library` = SQLite por conta em `state/library/<hex>.sqlite` (`rusqlite` + `rusqlite_migration`, thread própria do banco, handle assíncrono, WAL). Downloads = arquivo `state/offline/<hex>/<sha1>.bin` (bytes do stream SEM criptografia como recebidos — DRM é recusado, nunca decifrado) + linha na tabela. O engine continua sem conhecer TIDAL nem `library`: ganha `ManifestSpec::LocalFile`; o app resolve. Sessão offline: o app entra logado sem rede quando a credencial guardada existe.

## Rulings (autor, 2026-11-27)

- Downloads **por conta**, pasta 0700, **inacessíveis deslogado** e de volta no login; sem exportação.
- **Sem checagem online periódica** (paridade com o TidalFast).
- Persistência anterior continua: `recent_plays.json` (engine), sessão da fila, fila do play report. `listens.jsonl` é importado uma vez para a tabela `listens`.

## Global Constraints

- As das fases anteriores (nix, commits atômicos PT, geração, segredos/URLs assinadas nunca em log/Debug, strings EN, testes de rede só contra `test_server`, TDD com vermelho antes).
- Direção de crates: `library` depende só de `model`; `engine` sem TIDAL/`library`; `app` costura.
- Nunca dois agentes no mesmo crate ao mesmo tempo.
- Escala: Haiku/Sonnet `#medium` na conta Claude com menos uso; Muse contributor `#xhigh` nas tarefas N4 (T6, T8, T9) e na revisão final.
- O app do autor pode estar aberto: fumaça sempre com XDG temporário e slot de instância única isolado.

## Review Focus

1. **Contas nunca se misturam**: banco, downloads e escutas por conta; deslogado, nada da conta é lido.
2. **Download íntegro ou nada**: `.part` → fsync → rename → linha; reconciliação ao abrir; cancelar não deixa lixo; URL assinada nunca em log.
3. **Offline de verdade**: com o transporte falhando em tudo, o app entra na sessão, resolve faixas baixadas sem requisição e toca; o que não está baixado aparece cinza.
4. **Escutas honestas**: o mesmo play visto pelo relatório local e pelo TIDAL vira uma linha; play curto fica fora do histórico.
5. **Sem regressão de reprodução online**: o resolver online continua sendo o caminho padrão; local só quando há arquivo válido para a qualidade pedida.

---

### Task 0: pendências da F3.5 (Sonnet #medium)

- Contexto novo descarta metadados das faixas da fila manual (a barra pode não atualizar quando elas tocam) — bug achado por leitura na revisão da F3.5.
- Liked Songs restaurada só com a primeira página após reinício ou troca de saída; restauração para quieta se uma página falha.
- [x] **Testes:** `queued_track_metadata_survives_new_context`, `restored_liked_songs_context_has_every_page`, `restore_reports_a_failed_page`.
- [x] **Commit:** `fix(app): metadados da fila manual e restauração completa`.

### Task 1: `library`: fundação SQLite (Sonnet #medium)

SQLite por conta, migrações, thread do banco + handle assíncrono, erros tipados, WAL, busy timeout. Esquema-base do Talune revisado (recon §2).
- [x] **Testes:** `migrations_apply_from_empty_and_are_idempotent`, `a_database_from_a_newer_version_is_refused_untouched`, `two_accounts_never_see_each_others_rows`, `calls_never_block_the_caller_thread`.
- [x] **Commit:** `feat(library): base SQLite por conta`.

### Task 2: escutas, histórico e estatísticas (Sonnet #medium) — `library`, `app`

Tabela `listens`, importação única do JSONL, gravação pelo play report, fusão local + remota, consultas de estatística (porta de `play_stats::report`).
- [x] **Testes:** `a_listen_is_stored_with_track_artists_album_and_account`, `the_jsonl_log_is_imported_once_and_torn_lines_are_skipped`, `short_listens_stay_out_of_history_but_count_listening_time`, `a_play_reported_by_both_sources_within_a_minute_is_one_row`, `one_source_playing_twice_is_two_rows`, `report_totals_tops_buckets_hours_and_streaks`.
- [x] **Commits:** `feat(library): escutas e estatísticas` + `feat(app): histórico a partir das escutas`.

### Task 3: favoritos em cache local (Haiku #medium) — `tidal`, `library`, `app`

A F3.5 já escreve favoritos com UI otimista. Aqui: linhas de favoritos em cache na `library` (servem offline), sincronização sem apagar nada em falha parcial, e os detalhes de API do recon (retry com o campo singular em 400; 404 no remover = feito).
- [x] **Testes:** `save_retries_with_the_singular_field_on_400`, `unsave_treats_404_as_done`, `a_partial_or_failed_sync_deletes_nothing`, `saved_state_is_unknown_before_the_first_sync`.
- [x] **Commit:** `feat(app): favoritos em cache local`.

### Task 4: salvar para depois e buscas recentes (Haiku #medium) — `tidal`, `library`, `app`

- [x] **Testes:** `the_save_later_list_reads_ids_and_the_next_cursor`, `a_save_later_write_names_the_id_and_json_api_type`, `writes_for_one_item_go_one_at_a_time_and_the_newest_wish_wins`, `opening_a_search_result_again_moves_it_to_the_top`, `only_twelve_recent_searches_are_kept`.
- [x] **Commits:** `feat(tidal): salvar para depois` + `feat(app): salvar para depois e buscas recentes`.

### Task 5: loja de downloads e espaço em disco (Sonnet #medium) — `library`, `desktop-platform`

Tabelas `downloads` (id, container, codec, qualidade, tamanho, metadados) e `download_contexts`; arquivos por conta 0700; `.part` → fsync → rename → linha; reconciliação ao abrir; `available()` de espaço livre.
- [x] **Testes:** `an_entry_is_kept_only_when_the_file_matches_its_size`, `partial_and_orphan_files_are_swept_on_open`, `a_released_track_stays_while_another_collection_keeps_it`, `a_lossy_copy_never_satisfies_a_lossless_request`, `free_space_is_answered_through_the_nearest_existing_folder`, `signed_out_account_files_are_not_readable`.
- [x] **Commit:** `feat(library): loja de downloads`.

### Task 6: baixador de faixa (Muse #xhigh) — `tidal`, `engine`

GET em streaming com Range e timeout de ociosidade (não total); BTS e DASH montados em arquivo; cancelar com trava de commit; renovar URL expirada; erros tipados (disco cheio, indisponível, rate limit, protegido). Recon §0.4–0.5 (container do DASH FLAC; fetch atual inadequado).
- [x] **Testes:** `a_cut_download_resumes_at_the_first_missing_byte`, `a_server_ignoring_range_restarts_from_zero_without_corruption`, `dash_segments_concatenate_into_a_file_that_decodes`, `a_protected_manifest_downloads_nothing`, `a_cancelled_job_leaves_nothing_on_disk`, `download_errors_never_show_the_signed_url`.
- [x] **Commits:** `feat(tidal): busca em streaming com Range` + `feat(engine): baixador de faixa`.

### Task 7: fila de downloads e coleções mantidas (Sonnet #medium) — `library`, `app`

Fila persistida, concorrência 2 (1..6), pausar/retomar/repetir, cooldown, checagem de espaço, sincronização das coleções mantidas a cada 10 min. Rede medida: adiar (sem sinal da plataforma).
- [x] **Testes:** `the_queue_keeps_to_its_limit_and_moves_on`, `a_stopped_jobs_late_answer_changes_nothing`, `the_queue_survives_a_restart`, `a_full_disk_pauses_every_download`, `rate_limits_double_the_cooldown_up_to_five_minutes`, `a_kept_playlist_follows_its_changes`, `an_empty_answer_does_not_release_a_kept_collection`.
- [x] **Commit:** `feat(app): fila de downloads e coleções mantidas`.

### Task 8: reprodução local (Muse #xhigh) — `engine`, `app`

`ManifestSpec::LocalFile`, `LibraryResolver` no app (local primeiro quando há arquivo válido para a qualidade pedida), metadados vindos da `library`.
- [x] **Testes:** `a_local_flac_and_a_local_dash_file_play_gapless`, `local_reads_do_not_feed_the_adaptive_meter`, `a_downloaded_track_resolves_without_any_request`, `a_missing_local_file_skips_instead_of_holding`, `local_manifest_debug_hides_the_path`.
- [x] **Commits:** `feat(engine): arquivo local como fonte` + `feat(app): resolver da biblioteca`.

### Task 9: modo offline e sessão offline (Muse #xhigh) — `tidal`, `app`

Ajuste de modo offline, guarda HTTP, estado logado-offline, contexto que cai para o que está baixado (na ordem do contexto) e contexto "todos os downloads", restauração da fila salva, escutas offline enfileiradas para o relatório, reconexão. Detecção por `ApiError::Network` + chave manual.
- [x] **Testes:** `offline_mode_refuses_every_request_until_turned_off`, `a_start_without_network_enters_the_offline_session`, `a_refused_grant_still_signs_out`, `an_unreachable_context_plays_what_is_downloaded_in_its_order`, `offline_listens_are_queued_for_the_account`, `going_offline_keeps_the_queue_session`.
- [x] **Commits:** `feat(tidal): guarda de modo offline` + `feat(app): sessão offline`.

### Task 10: páginas e saída da fase (Sonnet #medium) — `app`

Páginas Downloads, History e Save for later; linhas cinza offline; faixa de aviso offline; ações de download nos menus (faixa, álbum, playlist, mix — os construtores da F3.5); uso de espaço e "remover tudo"; limpar histórico; grids da Coleção virtualizados (pendência M1 da F3.5). Textos e medidas do inventário (`d-conta.md`).
- [x] **Testes:** `rows_not_downloaded_are_greyed_offline`, `removing_all_downloads_empties_the_store_and_the_queue`, `clearing_history_empties_the_page`, `collection_grid_renders_only_visible_cards`, **`offline_plays_downloads_with_no_network`** (critério de saída: processo novo, transporte falso que falha em tudo, credencial num cofre em memória, arquivos em disco, saída de áudio falsa; afirma que sai PCM e que o número de requisições é zero).
- [x] **Commits:** `feat(app): páginas de downloads, histórico e salvar para depois` + `perf(app): grids da coleção virtualizados`.

## Fora da fase

Cache LRU de áudio e buffer em disco (adiado desde a F2): re-adiado explicitamente para depois do critério de saída; reavaliar no fechamento. Sinal de rede medida da plataforma: adiado.

## Saída da F6

- `scripts/check.sh` → 0; `offline_plays_downloads_with_no_network` verde.
- Conferência ao vivo: baixar um álbum, cortar a rede, reiniciar o app, tocar.
- Revisão final (Muse contributor #xhigh) conferindo plano, lista de paridade (linha F6 do roteiro) e inventário (`d-conta.md`).
- Arquivar workspace SDD e revisão em `docs/`.
