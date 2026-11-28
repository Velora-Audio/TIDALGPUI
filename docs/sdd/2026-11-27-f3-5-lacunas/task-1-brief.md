### Task 1: `tidal`: escrita de favoritos e playlists (Haiku #medium)

**Files:** `crates/tidal/src/{collection.rs,playlist_edit.rs}` (+ dto, fixtures), `crates/model` se preciso.

- Chamadas: adicionar/remover favorito de faixa/álbum/artista/playlist/mix; follow/unfollow artista; criar/renomear/editar (título, descrição, público)/apagar playlist; pastas criar/renomear/apagar/mover. Referência: `labs/TidalFast/src/api/tidal/{playlist_v2.rs,mod.rs}` (file:line na auditoria).
- Cache `favorite_ids` (F3) atualizado após escrita.
- [ ] **Testes:** `add_favorite_track_posts_user_scope`, `remove_favorite_is_delete`, `follow_artist_roundtrip`, `create_playlist_returns_uuid_and_etag`, `delete_playlist_412_retries_once`, `rename_playlist_keeps_description`, `folder_move_uses_trn`, `favorite_ids_cache_updates_after_write`.
- [ ] **Commits:** `feat(tidal): escrita de favoritos e follow` + `feat(tidal): criar, editar e apagar playlists e pastas`.

