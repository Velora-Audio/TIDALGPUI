### Task 4: `app`: menu de contexto da faixa (Sonnet #medium)

**Files:** `crates/app/src/shell/track_menu.rs`; `pages/track_table.rs`, `player_bar.rs`, `now_playing.rs`.

- Clique direito e `…` abrem o MESMO construtor: Play next, Add to queue, Remove from queue, Like, Go to track radio, Credits, Go to album / Go to artist (submenu com vários artistas), Copy link. Itens condicionais (Review Focus 2).
- [ ] **Testes:** `row_menu_lists_play_next_and_add_to_queue`, `right_click_opens_menu`, `add_to_queue_blocked_track_hidden`, `go_to_album_hidden_on_own_album`, `playing_menu_has_no_play_next`, `remove_from_queue_only_for_manual_rows`.
- [ ] **Commit:** `feat(app): menu de contexto da faixa`.

