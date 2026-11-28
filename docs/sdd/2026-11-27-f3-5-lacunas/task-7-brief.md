### Task 7: `app`: sidebar e coleção (Sonnet #medium)

**Files:** `crates/app/src/shell/sidebar.rs`, `pages/collection.rs`, `settings.rs`.

- Sidebar: botão criar playlist, menu de ordem (persistido por conta), pastas, fixar, Play no hover, clique direito (renomear/apagar/fixar). Coleção: seção Mixes & Radio, ordem por seção (`page_options`, persistida), estados vazios específicos.
- [ ] **Testes:** `sidebar_sort_persists_per_account`, `pin_moves_playlist_to_top`, `folder_groups_playlists`, `collection_mixes_section_lists_mixes`, `page_sort_saved_per_page`, `sidebar_rename_updates_row`.
- [ ] **Commit:** `feat(app): sidebar e coleção com ordem e pastas`.

