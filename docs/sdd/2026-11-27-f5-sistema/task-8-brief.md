### Task 8: `app`: modo compacto (se couber; senão → F7) (Muse contributor #xhigh)

**Files:** Create `crates/app/src/shell/compact.rs`; Modify `shell/mod.rs`, settings (`compact: bool`).

**Interfaces:**
- Mini-player 320×320 (mín 200×200; desconfiar >900), sobreposição de janela ÚNICA na taskbar (janela principal esconde; mesma entrada), constantes do CSS do TIDAL (fade .2s, gradiente 7 stops, círculos 32pt, título 16/14, barra 4px, letras 25pt y56); posição em px LÓGICOS (o bug de zoom documentado NÃO se repete).
- [ ] **Step 1: Testes:** `compact_replaces_window_single_taskbar_entry`, `compact_geometry_matches_constants`. **Steps 2–5:** FAIL → implementar → PASS; commit `feat(app): modo compacto`.

## Saída da F5 (verificação do épico)

- `scripts/check.sh` → 0; testes da reserva em dbus-run-session verdes; `#[ignore]` ao vivo: exclusivo num hw: real (o orquestrador roda no KDE com PipeWire — recusa esperada e tratada), reserva contra um segundo claim.
- Fumaça ao vivo (autor, Linux): segunda instância foca/entrega verbos; MPRIS aparece no applet do KDE e as teclas de mídia funcionam; bandeja com menu e close-esconde; `tidal.com/browse/...` abre no app; autostart ligável; exclusivo num hw: com status bit-perfect; pause libera o dispositivo (outro app toca); compact mode.
- Roteiro `docs/testing/f5-macos-windows.md`: SMTC, thumbbar, WASAPI exclusivo, CoreAudio hog, menu/Dock/notch/TouchBar — a cargo do autor.
- Revisão final de épico (Muse contributor #xhigh); arquivar workspace SDD em docs/sdd/ (regra).
