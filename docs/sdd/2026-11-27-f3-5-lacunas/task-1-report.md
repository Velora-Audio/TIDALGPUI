# Task 1 — `tidal`: escrita de favoritos, follow, playlists e pastas

**Status:** DONE. `scripts/check.sh` exit 0 (fmt, clippy `-D warnings`, `cargo test --workspace`).

## Commits (main, sobre 92635c5)

- `64bf0e7` feat(tidal): escrita de favoritos e follow
- `e466db9` feat(tidal): criar, editar e apagar playlists e pastas

Arquivos: `crates/tidal/src/{collection.rs,playlist_edit.rs,api.rs}`, `crates/model/src/collection.rs`. `crates/app` não foi tocado.

## Testes binding

| Teste | Onde | Resultado |
|---|---|---|
| `add_favorite_track_posts_user_scope` | collection.rs | ok |
| `remove_favorite_is_delete` | collection.rs | ok |
| `follow_artist_roundtrip` | collection.rs | ok |
| `create_playlist_returns_uuid_and_etag` | playlist_edit.rs | ok |
| `delete_playlist_412_retries_once` | playlist_edit.rs | ok |
| `rename_playlist_keeps_description` | playlist_edit.rs | ok |
| `folder_move_uses_trn` | collection.rs | ok |
| `favorite_ids_cache_updates_after_write` | collection.rs | ok |

Suíte `tidalgpui-tidal` + `tidalgpui-model`: 202 passed, 0 failed (antes 197 + 8 novos da fase de favoritos e 5 da fase de playlists).

**Red:** cada fase foi escrita com os testes antes da implementação. O vermelho observado foi erro de compilação (métodos e `FavoriteItem` inexistentes), não falha de asserção. Nenhum teste foi visto falhando por asserção.

**Correção dentro do commit 1:** na revisão, achei que escrita de álbum passava `None` para o cache, embora `FavoriteKind::Albums` exista. Corrigi, acrescentei a asserção de álbum ao teste do cache e fiz fixup no `64bf0e7` (autosquash). Essa asserção foi escrita junto com a correção, sem ter sido vista vermelha antes.

## Decisões

- **Seguir artista** = favoritar (`users/{id}/favorites/artists`, form `artistIds`; DELETE para deixar de seguir). O TIDAL não tem outra lista para artista, e o TidalFast também não.
- **Seguir playlist alheia** = `my-collection/playlists/folders/add-favorites` (PUT v2, `folderId=root`, `uuids`); desseguir = `folders/remove` com `trn:playlist:{id}`.
- **Mix** = `favorites/mixes/{add,remove}` (PUT v2, `mixIds`; `onArtifactNotFound=FAIL` só no add).
- **Pastas** com `trn:` como no TidalFast: `create-folder`, `rename` (`trn:folder:`), `move` (`trns=trn:playlist:…`, `folderId` ou `root`), `remove`.
- **`delete_folder`** move as playlists para a raiz antes, lê a pasta de volta e só remove se ela estiver vazia. Pasta com itens devolve `ApiError::Status { 409 }` com mensagem local, sem nova variante de `ApiError` (evita tocar em `crates/app`).
- **Apagar playlist** usa ETag como nas edições de itens (`If-None-Match`, 412 → uma repetição). O TidalFast não manda ETag no DELETE; o brief pediu o fluxo da F4/T8.
- **Criar playlist** → `(PlaylistId, etag)`: POST OpenAPI (`playlists`, JSON:API, `accessType` `PUBLIC`/`UNLISTED`), depois a pasta (se houver), depois o ETag via `playlist_etag`.
- **Cache `favorite_ids`**: campo `favorites` em `TidalApi` (`collection::FavoriteCache`, por `FavoriteKind`) e método `cached_favorite_ids`. Cada escrita atualiza o tipo, se ele já estiver lido. Um contador `epoch` sobe a cada escrita, então leitura que começou antes dela não grava o cache (resposta velha não desfaz clique novo). `favorite_ids` continua sendo a leitura de rede, sem cache.

## Preocupações

1. **Caminho de referência:** `labs/TidalFast` não existe dentro de `source/`; está em `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast`. Usei esse.
2. **Não há ligação na UI.** Nada em `crates/app` chama os métodos novos. A tarefa 3 precisa usar `cached_favorite_ids` e limpar o cache no sign-out (o cache vive no `TidalApi`).
3. **Playlist e mix não entram no cache.** `favorites/ids` traz só TRACK/ALBUM/ARTIST. Escritas nesses tipos só sobem a época.
4. **Sem fallback singular** (`trackId`/`albumId`/`artistId` em vez do plural). O TidalFast tenta o singular em 400 para deployments antigos; não portei isso.
5. **`create_folder` devolve `()`**: o id da pasta nova não sai da resposta, então quem chamar precisa reler `playlist_folders()`.
6. **`create_playlist` faz uma leitura extra** (`GET playlists/{id}/items`) para obter o ETag, além do POST.
