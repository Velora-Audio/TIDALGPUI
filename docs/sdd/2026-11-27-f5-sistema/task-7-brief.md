### Task 7: `desktop-platform`+`app`: autostart e energia (Muse contributor #xhigh)

**Files:** Create `crates/desktop-platform/src/{autostart.rs,power.rs}`; Modify `crates/app/src/main.rs`.

**Interfaces:**
- `autostart.rs` (porta ~verbatim): `~/.config/autostart/tidalgpui.desktop` (via AppDirs), quoting/`%%` escape, tmp+rename atômico, compare-before-write, `supported()` (false em mac/flatpak/perfil), OVERRIDE_ENV p/ teste, APPIMAGE-aware; `--minimized` no Exec.
- `power.rs`: inibição logind (`org.freedesktop.login1` Inhibit "play" via zbus já no grafo), `Budget::{Normal,Saver,Background}` com a regra da referência (hidden/display_off/locked → Background; saver/unfocused → Saver); `Activity::begin("TidalGPUI playback")`; Suspending → save da sessão + ack (delay inhibitor). App: budget por ocultação (regra `covered → Background`: desenho para, lógica segue — verificar o que o GPUI dá de evento Occluded; sem z-walk).
- `--minimized` no app: inicia com janela escondida (bandeja mostra).
- [ ] **Step 1: Testes:** `autostart_entry_written_atomically_and_idempotent`, `autostart_unsupported_on_flatpak`, `power_budget_follows_occlusion`, `suspend_saves_session_and_acks`. **Steps 2–5:** FAIL → implementar → PASS; commits `feat(platform): autostart XDG` + `feat(app): energia com inibição e oclusão`.

