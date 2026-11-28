# Task 4 brief — i18n pt-BR + en (F7)

Base: main atual. Só `crates/app` (+ novos arquivos de catálogo).

1. Catálogos `.po` (16 idiomas; pt-BR e en completos; resto cai para en). Chave por string nova das F3.5–F6 (as marcadas "copy nova" nos relatórios).
2. Teste de cobertura que falha com string dura nas telas novas; `pt_br_catalog_covers_keys`.

Testes (vermelho antes): `no_hardcoded_ui_strings_in_new_screens`, `pt_br_catalog_covers_keys`.

Processo: `nix develop -c cargo test -p tidalgpui`, clippy `-D warnings`, `scripts/check.sh` → 0, build + smoke isolado 124. Commit PT: `feat(app): i18n com pt-BR`.
