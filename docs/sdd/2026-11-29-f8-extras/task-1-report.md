# Task 1 — relatório (F8: vídeos e PiP)

## Status
Feito. `scripts/check.sh` → 0 (14 suítes ok), `cargo clippy --workspace --all-targets -- -D warnings` → 0,
`nix build .#default -L` → 0, fumaça isolada → 124. Sem deps novas. Commits atômicos em PT no main.

## Commits
- `feat(engine): trilha de vídeo` — `crates/engine`: novo `video.rs` + `ManifestSpec::Video` + recusa de
  download de vídeo no `download.rs`.
- `feat(app): vídeos e PiP` — `crates/app`: `Route::Video`, `Player::play_video`, `video_card` com play,
  nova `shell/pages/video.rs` (`VideoView` + `VideoPip` + janela PiP `PopUp`), tela despachada na shell.

## Testes (vermelho antes, todos verdes depois)
Vermelho gravado antes de implementar: engine `error[E0422/E0425/E0433]` (módulo `video` só com testes);
app `E0432/E0599/E0609` (`VideoPip`, `Route::Video`, `CardView.video`, `Player::play_video` inexistentes).
- `protected_video_refused_before_download` (engine): MPD com `ContentProtection` → `VideoError::Protected`
  com **0 buscas** (contadas); erro sem URL; HLS `EXT-X-KEY AES-128` → Protected; `EXT-X-MAP` → Malformed;
  MPD limpo baixa só o init (1 chamada).
- `video_clock_follows_audio` (engine): `AvClock{10.0, 12.0}` apresenta 10.0; em dia apresenta o vídeo.
- `pip_closes_with_session` (app): `on_session_ended` fecha; `note_generation(3)` com geração 4 fecha;
  `tick(false)` pausa sem fechar; `tick(true)` retoma.
- `video_card_plays_from_collection` (app): `video_card` carrega rota `Video(id)` + vídeo; `play_video`
  marca `current_video`/`current_video_full`. Extras: `video_screen_opens_from_route` (tela real na shell),
  `pip_window_is_small_and_on_top` (`PopUp`, inativo), HLS/TS/dash-lista no engine.
Totais: engine 154 ok; app 411 ok; workspace 14 suítes ok, 0 falhas.

## Decisões e limites
- DRM de vídeo = recusa tipada antes de baixar (DASH `ContentProtection`, HLS `EXT-X-KEY≠NONE`), mesma
  política de pulo do áudio; `ManifestSpec::Video` passa pelo `DashReader` (gapless/hold/skip iguais).
- HLS/TS: parse + demux + sync `0x47`/188 validados em teste; o som TS não decodifica nesta fase (symphonia
  do workspace só tem flac/aac/isomp4 — sem dep nova, como manda a ruling). Fragmentado fMP4 recusado.
- Sem download offline de vídeo: `download_track(Video)` → `Unavailable` (ruling F8).
- Sem chaves i18n novas (exigiriam 16 `.po`): tela/PiP reusam `VIDEO(S)`, `PLAY`, `CLOSE`, `CREDITS`,
  `RELEASED`, `FULL_SCREEN`, `PICTURE_IN_PICTURE`; sem `endpoint videoId` no `tidal`, a tela lê o vídeo
  corrente do player (marcado pelo card), atrás de geração.
- PiP = segunda janela `WindowKind::PopUp` 400×225 (mín. 240×135), inativa; fecha com a sessão e com
  geração velha; pausa sem áudio (nunca toca sozinho).
- Fumaça: mesa Wayland real; `XDG_RUNTIME_DIR` real (o temp escondia o socket `wayland-0` → panic 101);
  dados/config/cache/state em temp; slot `tidalgpui` sem colisão (nenhuma instância rodando) → 124.
- Limite honesto: o play do card marca o vídeo corrente + abre a tela; o byte do stream de vídeo
  (endpoint `videos/{id}/playbackinfo` no `tidal` + resolve no player) fica para depois — fora dos 4
  testes vinculantes, mas dentro do escopo nominal: registrar como pendência da fase.
