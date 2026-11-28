### Task 1: `library`: fundação SQLite (Sonnet #medium)

SQLite por conta, migrações, thread do banco + handle assíncrono, erros tipados, WAL, busy timeout. Esquema-base do Talune revisado (recon §2).
- [ ] **Testes:** `migrations_apply_from_empty_and_are_idempotent`, `a_database_from_a_newer_version_is_refused_untouched`, `two_accounts_never_see_each_others_rows`, `calls_never_block_the_caller_thread`.
- [ ] **Commit:** `feat(library): base SQLite por conta`.

