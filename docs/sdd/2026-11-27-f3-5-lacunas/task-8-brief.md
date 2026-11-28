### Task 8: `app`: seleção múltipla, barra fixa e tela cheia (Sonnet #medium)

**Files:** `pages/track_table.rs`, páginas de álbum/playlist/mix/rádio, `now_playing.rs`.

- Seleção: clique, Shift/Ctrl, Ctrl+A, Delete (só em playlist editável), menu "N songs", setas. Barra fixa ao rolar o cabeçalho. Now playing/letras em tela cheia; Escape sai.
- [ ] **Testes:** `shift_click_selects_range`, `ctrl_click_toggles_row`, `delete_removes_picked_from_editable_playlist_only`, `picked_menu_shows_count`, `sticky_bar_appears_after_header_scrolls`, `escape_leaves_fullscreen`.
- [ ] **Commit:** `feat(app): seleção múltipla, barra fixa e tela cheia`.

## Saída da F3.5

- `scripts/check.sh` → 0; fumaça 124.
- Conferência ao vivo do orquestrador (captura de tela com XDG temporário quando não precisar de conta; com a conta do autor quando ele estiver presente).
- Fumaça do autor: clique direito numa faixa → Add to queue aparece no painel; curtir na barra; criar playlist e adicionar faixas; filtrar e ordenar uma playlist; atalhos.
- Revisão final (Muse contributor #xhigh) conferindo o plano **e** a lista de paridade (linhas F3 e F4 do roteiro) — regra nova.
- Arquivar workspace SDD e revisão em `docs/`.
