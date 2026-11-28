# Task 2 brief — EQ e AutoEq (F7)

Base: main atual. `crates/engine` (eq::Processor: apo + autoeq por fone, ganho com teto do limiter, ANTES do limiter; bypass bit-exato quando flat) + `crates/app` (página do equalizador: bandas, presets, AutoEq por modelo; persistido por conta). Cadeia: anel → volume → EQ → limiter → saída (ruling F4).

Testes (vermelho antes): `eq_flat_is_bit_exact`, `eq_boost_clamped_by_limiter`, `autoeq_preset_applies_curve`.

Processo: `nix develop -c cargo test -p tidalgpui-engine -p tidalgpui`, clippy `-D warnings`, `scripts/check.sh` → 0, build + smoke isolado 124. Commits PT: `feat(engine): equalizador antes do limiter` + `feat(app): página do equalizador`.
