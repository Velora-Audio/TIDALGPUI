### Task 2: `app`: toasts, título da janela e atalhos globais (Sonnet #medium)

**Files:** `crates/app/src/shell/{toast.rs,keys.rs,mod.rs}`, `main.rs`.

- Host de toasts empilhados com fade; erros ficam mais tempo (TF `ui/mod.rs:1474-1520`). Título "Artista - Título" tocando, "TidalGPUI" parado (TF `app.rs:13310`). Atalhos (TF `keys.rs:35-110`): Space, Ctrl+←/→ faixa, Ctrl+↑/↓ volume ±5, Shift+←/→ seek ±10 s, M/S/R/Q/L, `/` e Ctrl+F busca, Ctrl+Q sair, Ctrl+L/H; cartão de atalhos. Ignorados com campo de texto focado.
- [ ] **Testes:** `toast_expires_and_errors_stay_longer`, `title_follows_playing_track`, `title_resets_when_paused`, `space_toggles_play`, `keys_ignored_while_text_focused`, `ctrl_up_changes_volume_by_five`, `shift_right_seeks_ten_seconds`.
- [ ] **Commits:** `feat(app): avisos` + `feat(app): título da janela e atalhos`.

