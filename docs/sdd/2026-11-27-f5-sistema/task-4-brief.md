### Task 4: `app`: bandeja SNI + exit (Muse contributor #xhigh)

**Files:** Create `crates/app/src/tray.rs`; root Cargo.toml.

**Interfaces:**
- Tray SNI (zbus `org.kde.StatusNotifier`): ícone, menu Show/Play-Pause/Next/Previous/Quit; label flip play/pause; **close na janela = esconder SE a bandeja está ativa (is_shown), senão sair**; `tray_exit` portado (Linux: `mem::forget` do tray no exit — ksni 0.3 pânico com bus morta; verificar o comportamento da crate ZBUS escolhida e portar a defesa que fizer sentido, documentando); quit → save da sessão (T9 da F4) + saída limpa.
- [ ] **Step 1: Testes:** `tray_menu_drives_player`, `close_hides_when_tray_shown_quits_otherwise`, `quit_saves_session_and_exits`. **Steps 2–5:** FAIL → implementar → PASS; commit `feat(app): bandeja com menu e exit`.

