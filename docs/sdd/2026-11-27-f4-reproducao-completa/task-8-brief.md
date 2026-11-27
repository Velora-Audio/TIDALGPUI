### Task 8: `tidal`: edição de playlist com etag (N3, Mistral Large 4)

**Files:** Create `crates/tidal/src/playlist_edit.rs`; fixtures.

**Interfaces:**
- `pub async fn playlist_etag(&self, id) -> Result<(String, u32 /*len*/), ApiError>` (`playlists/{id}/items?limit=1&order=INDEX&orderDirection=ASC`, fallback `playlists/{id}`); `pub async fn add_tracks(&self, id, &[TrackId], to_index: Option<u32>)` (form, `onArtifactNotFound=SKIP`, `onDupes=ADD`, etag fresco, **1 retry em 412**); `pub async fn remove_tracks(&self, id, positions: &[u32])` (mapear uris→índices varrendo páginas em ordem, excluir do maior p/ baixo em chunks); `pub async fn reorder(&self, id, range_start: u32, insert_before: u32)`; capa custom: `set_playlist_cover(id, bytes)` (limite 256 KB base64 pós 640/480/320×q90-60, JPEG/PNG ≤8192²) via upload assinado.
- [ ] **Step 1: Testes (server roteiriza 412):** `etag_add_with_412_retry`, `remove_maps_positions_desc`, `reorder_moves_range`, `cover_downscaled_to_fit`. **Step 5: Commit** `feat(tidal): edição de playlist com etag`.

