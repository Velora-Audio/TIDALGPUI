# Task 1 report — library: fundação SQLite

Status: DONE (com ressalva no `nix build`, abaixo). Commit: `feat(library): base SQLite por conta`.

- Red-first: com o esqueleto `todo!()`, os 4 testes falharam por "not yet implemented"; depois 4/4 passam.
- Deps: rusqlite 0.43.0 (`bundled`), rusqlite_migration 2.9.0 (workspace); no crate: async-channel, thiserror, tempfile (dev) já no workspace. THIRD-PARTY.md atualizado. `bundled` não precisa de nada novo no flake.
- Desenho: `Library::open(dir, conta)` síncrono (abre/migra); thread `library-db` dona da conexão; `LibraryHandle` Clone+Send+Sync com `call(closure)` assíncrono (std mpsc + async_channel como oneshot). Versão mais nova é checada via `PRAGMA user_version` antes de qualquer escrita/WAL (arquivo intacto, sem -wal). Migração 1 = só `meta`.
- `cargo clippy -D warnings` limpo; `scripts/check.sh` → 0.
- `nix build .#default -L`: o crate library compila; a build falha só em testes de `crates/app` (player::tests::queued_track_metadata_survives_new_context, queue_session::tests::restore_reports_a_failed_page, restored_liked_songs_context_has_every_page) — trabalho em andamento do outro agente (a build do nix vê a árvore suja). Precisa ser reexecutada quando o app estiver estável.
- Nota: a build do nix só vê arquivos novos depois de `git add`.
