### Task 3: `app`: MPRIS no Linux (Muse contributor #xhigh)

**Files:** Create `crates/app/src/mpris.rs`; root Cargo.toml (`zbus`), flake se libs.

**Interfaces:**
- Serviço `org.mpris.MediaPlayer2.tidalgpui` (zbus, no runtime tokio; `zbus` com `async-io` ou tokio — verificar a feature certa e o que o flake precisa): `org.mpris.MediaPlayer2` (Raise/Quit + CanQuit/CanRaise/Fullscreen=false) + `org.mpris.MediaPlayer2.Player`: Properties (PlaybackStatus/LoopStatus/Shuffle/Rate=1/Position → `handle.position_secs`, Metadata{trackid=`tidal:track:<id>`, título/artistas/álbum/art_url/duration/usertitle}, Volume, CanControl/CanPlay/CanPause/CanSeek honestos); métodos Play/Pause/PlayPause/Stop/Next/Previous/Seek/SetPosition(track_id, pos — filtrar por trackid)/SetVolume/SetShuffle/SetRepeat; sinal `Seeked` no seek do engine.
- PUSH por mudança do Player (observe → publish) e PULL dos comandos → comandos do Player **com geração** (comando de faixa velha descartado); teclas de mídia do KDE chegam pelo MPRIS (sem hook próprio — ruling).
- [ ] **Step 1: Testes** (zbus em sessão de teste/dbus-run-session, como a reserva na referência): `mpris_state_follows_player`, `seeked_signal_on_seek`, `set_position_filters_foreign_trackid`, `commands_apply_with_generation`, `art_url_points_to_cover`. **Steps 2–5:** FAIL → implementar → PASS; commit `feat(app): MPRIS no Linux`.

