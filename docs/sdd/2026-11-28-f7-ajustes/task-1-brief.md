# Task 1 brief — tela de Ajustes + aparência (F7)

Base: main atual. Só `crates/app` (+ theme tokens se preciso).

1. Rota Settings com seções (Conta, Reprodução, Áudio, Aparência, Idioma, Armazenamento, Sobre); tema claro/escuro (tokens, nada literal); layout estreito (<900px: sidebar vira rail, sem sobreposição de controles/fila).
2. O seletor de saída da F5/T6 e o modo offline da F6/T9 ganham entrada aqui se ainda não têm; sem duplicar telas.

Testes (vermelho antes): `settings_route_renders_sections`, `light_theme_uses_tokens_not_literals`, `narrow_layout_keeps_queue_reachable`.

Processo: `nix develop -c cargo test -p tidalgpui`, clippy `-D warnings`, `scripts/check.sh` → 0, build + smoke isolado 124. Commit PT: `feat(app): tela de ajustes com aparência`.
