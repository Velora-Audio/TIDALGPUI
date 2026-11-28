# Task 0 brief — pendências de áudio e copy (F7)

Base: main atual. Só `crates/app` (+ `crates/audio-out`/`crates/engine` se o volume de hardware exigir método novo — documente).

1. Ligar `audio_buffer_ms` (20..=500, default 100) e `release_on_pause` (default true) — gravados na F5 sem efeito — ou remover com motivo documentado.
2. `set_volume` por hardware onde houver mixer; sem mixer, software (status honesto).
3. A lista de copy inventada (M7 F3.5 + toasts F6) é decisão do autor — NÃO trocar textos; registrar no relatório o que aguarda ok.

Testes (vermelho antes): `buffer_size_applies_to_engine`, `release_on_pause_releases_hw`, `hardware_volume_used_when_mixer_exists`.

Processo: `nix develop -c cargo test -p tidalgpui -p audio-out`, clippy `-D warnings`, `scripts/check.sh` → 0, build + smoke isolado 124. Commit PT: `feat(app): ajustes de áudio aplicados`.
