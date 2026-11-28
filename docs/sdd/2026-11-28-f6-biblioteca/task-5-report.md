# Task 5 report: loja de downloads e espaço livre

Status: DONE. Commits: `8201f11 feat(platform): espaço livre`, `f9d2dda feat(library): loja de downloads`.

## Red-first
- library (5 testes): esqueleto com `todo!()` em open/commit/best_for/release → 5 falharam por "not yet implemented"; depois 5/5 verdes.
- platform: `free_space_is_answered_through_the_nearest_existing_folder` falhou por `todo!()`; depois verde.
- `cargo test -p tidalgpui-library -p desktop-platform` (library 20, platform 30), clippy `-D warnings` e `scripts/check.sh` limpos; suíte inteira verde (app 322, tidal 208…).

## API (library, `downloads.rs`)
- Migração 5: `downloads` (track_id PK, container flac|mp4, codec, quality, size, file, title, artists JSON, album_id/title, cover, duration_ms, created_ms) e `download_contexts` (kind album|playlist|mix|track, id, track_id FK cascade). Uma cópia por faixa.
- `DownloadStore::open(&LibraryHandle, offline_root)` (async, bloqueia em disco): pasta `<root>/<hex>` 0700 (raiz também; corrige permissão existente), reconcilia (linha só com arquivo existente de mesmo tamanho; varre `.part`, `.bin` sem linha, arquivo de tamanho errado).
- Escrita (Task 6/7): `begin(track)` → `PartFile` (`Write`, 0600, `.part`; largado sem commit apaga) → `commit(part, NewDownload{.., contexts})`: fsync, rename, fsync da pasta, upsert + contextos numa transação; tamanho vem do arquivo; se a linha falha, remove o arquivo.
- `best_for(track, wanted)` (qualidade ≥ pedida; lossy nunca atende lossless), `list`, `total_size`, `keep(track, coleção)`, `release(coleção)` (devolve ids removidos; arquivo some só sem outra coleção), `path_of`.
- Nome do arquivo: sha1(`"tidal-offline\0" + track_id`).
- platform: `diskspace::{nearest_existing, available_space}` (statvfs `f_bavail × f_frsize`).

## Mudanças de dependência (avisadas)
- `Cargo.toml` raiz intocado. `crates/library` ganhou `sha1` e `crates/desktop-platform` ganhou `libc` (ambos já no workspace e no lock); `Cargo.lock` só ganhou essas duas linhas.

## Ressalvas
1. "Deslogado ilegível" é por construção: a loja só abre com o `LibraryHandle` da conta, a pasta é 0700 e o dono compartilhado a solta ao sair. O teste cobre permissões, isolamento entre contas e a volta ao login; não há como o crate impedir um chamador que guarde a loja depois do logout.
2. `available_space` devolve `None` no Windows (falta `GetDiskFreeSpaceExW`).
3. `commit` sobre uma faixa já existente substitui a cópia (inclusive por qualidade menor); a decisão de não rebaixar é de quem chama (Task 6/7).
4. A faixa avulsa é `CollectionKind::Track`; linhas sem nenhum contexto só saem na próxima `release` de uma coleção que as continha.
5. Sem teste de falha do insert após o rename (limpeza do arquivo).
