### Task 5: `app`: playlists — seletor e diálogos (Sonnet #medium)

**Files:** `crates/app/src/shell/{playlist_picker.rs,dialogs.rs}`; `queue_panel.rs`, `pages/radio.rs`.

- Submenu "Add to playlist" (busca, recentes, "New playlist", aviso de duplicata), "Remove from playlist" (só em playlist própria), diálogos criar/editar (título, descrição, público, capa via `set_playlist_cover`)/apagar com confirmação, pastas; "Save queue as playlist" e "Save radio as playlist".
- [ ] **Testes:** `add_to_playlist_calls_add_tracks_with_etag`, `duplicate_prompt_before_adding`, `create_playlist_dialog_validates_title`, `delete_playlist_requires_confirm`, `save_queue_as_playlist_keeps_order`, `playlist_page_refreshes_after_edit`, `sidebar_list_updates_after_create`.
- [ ] **Commits:** `feat(app): adicionar a playlist` + `feat(app): diálogos de playlist`.

