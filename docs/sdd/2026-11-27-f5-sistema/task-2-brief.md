### Task 2: `app`: handoff dos verbos + `tidal://` + opener (Muse contributor #xhigh)

**Files:** Create `crates/app/src/handoff.rs`; Modify `main.rs`, `shell/mod.rs`; `desktop-platform/src/opener.rs` (+ lib.rs).

**Interfaces:**
- `opener.rs` (desktop-platform): `pub fn open_web(url: &str) -> Result<(), String>` com allowlist http/https + host (porta a regra de `opener.rs` do TidalFast; crate `open`).
- `handoff.rs`: `Guard` conectado ao `Player`/`Router`: Show → foca a janela (gpui API — verifique), Play/Pause/Next/Previous/Seek/Volume/Shuffle/Repeat → comandos do engine, PlayUri → `parse_tidal_uri` (F3/T7) + play, PlaySearch → rota Search; `now_playing` snapshot alimentado pelo Player (estado, título/artistas/álbum, posição, volume, shuffle/repeat — forma tab-delimited como a referência); segunda instância com `--play`/link entrega o verbo e MORRE.
- `tidal://` Linux: escrever/atualizar `.desktop` com `MimeType=x-scheme-handler/tidal;` + `Exec=… %u` (AppDirs.config/…applications; `update-desktop-database` best-effort) — na primeira execução e a cada start (a referência refresca).
- [ ] **Step 1: Testes:** `second_instance_play_uri_reaches_player`, `show_focuses_window`, `desktop_entry_registered_with_mimetype`, `opener_allowlists_hosts`. **Steps 2–5:** FAIL → implementar → PASS; commits `feat(platform): opener com allowlist` + `feat(app): handoff de verbos e links tidal://`.

