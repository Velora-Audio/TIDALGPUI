# Task 1 brief — vídeos e PiP (F8)

Base: main atual. `crates/engine` (trilha de vídeo: DASH vídeo/HLS/TS, demux, clock A/V) + `crates/app` (tela de vídeo, PiP como segunda janela mínima, play nos cards de vídeo).

Regras: DRM de vídeo = recusa tipada antes de baixar (igual ao áudio F2/F6); PiP nunca toca sozinho (fecha/pausa com a sessão; geração guardada); streaming apenas, sem download offline.

Testes (vermelho antes): `protected_video_refused_before_download`, `video_clock_follows_audio`, `pip_closes_with_session`, `video_card_plays_from_collection`.

Processo: `nix develop -c cargo test -p tidalgpui-engine -p tidalgpui`, clippy `-D warnings`, `scripts/check.sh` → 0, build + smoke isolado 124. Commits PT: `feat(engine): trilha de vídeo` + `feat(app): vídeos e PiP`.
