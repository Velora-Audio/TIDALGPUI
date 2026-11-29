# F8/T5 — What's New e checagem de update

Status: DONE — commit `8c3f467` `feat(app): novidades e checagem de update` (main).

## Verificação
- `cargo test -p tidalgpui`: 443 passed, 0 failed, 3 ignored.
- clippy `--workspace --all-targets -D warnings`: limpo. `scripts/check.sh` → 0.
  `nix build .#default -L` → 0. Fumaça isolada (HOME/XDG_* temporários, `XDG_RUNTIME_DIR`
  temporário com só o socket Wayland ligado → slot próprio de instância única) → 124; o
  `settings.json` temporário saiu com `"whats_new_seen": "0.1.0"` (instalação nova grava sem abrir).

## Vermelho primeiro
Com os campos de Settings já existindo (para compilar), antes da implementação:
- `whats_new_shows_once_per_version` → `não chegou: o What's New` (o diálogo nunca abriu).
- `update_check_reports_new_version` → `missing ElementId "settings-check-updates"` (sem botão).
Depois, verdes. Mais 3 testes de unidade em `updates.rs` (semver, regra do "due", link recusado).

## Decisões
- **Versão vista por máquina** (`Settings.whats_new_seen`), não por conta: as notas são do
  programa instalado. Abre quando a versão vista ≠ a que roda; **gravada no momento em que
  abre** (um fim abrupto não reabre). Instalação nova (`None`) grava sem abrir (como o TidalFast,
  que só mostra com `last_seen` presente). Ajustes › Sobre › "What's new" reabre sob pedido.
- **Update só manual**: botão "Check for updates" (Ajustes › Sobre e o diálogo). Estados:
  Checking… (spinner, botão desabilitado) / "You're up to date." / "TidalGPUI {version} is
  available." + "Release notes" (abre a página) / "Couldn't check for updates." + "Retry".
  Nada roda no início, nada baixa nem instala (ruling F8). Resposta de checagem antiga
  descartada por geração.
- **Endpoint**: `GET` ao `releases/latest` no formato da API do GitHub (`tag_name`, `html_url`),
  equivalente ao que o TidalFast faz contra o host dele (o TidalFast usa um manifesto assinado
  em `files.devalt.cloud` + página do GitHub; aqui só o aviso, sem manifesto). Sem dado pessoal,
  só user agent `TidalGPUI/<versão>`. `html_url` só http/https.
- Notas em `crates/app/assets/release-notes.md`, **só em inglês por ora**; render mínimo
  (`#` título 18 bold, `- ` item com ponto 3px/gutter 20, parágrafo 15/23, gap 9 — d-conta §58).
  Cartão 560 (margem 64, mín 240), raio 16, borda outline, sombra (0,10)/40 — d-conta §59.
  Desvio: sem acordeão das versões anteriores. Esc e clique fora fecham.
- Strings EN com chaves i18n (`whats-new.*`, `update.*`) + pt-BR. `UPDATE_FAILED` já existia
  (playlist) → a nova é `UPDATE_CHECK_FAILED`.

## Preocupações
- `RELEASES_URL` padrão (`api.github.com/repos/tidalgpui/tidalgpui/releases/latest`) é
  **provisório**: o projeto não tem remoto público. Sobrescrevível por `update_url` no
  `settings.json`; até lá a checagem real cai em "Couldn't check". O autor deve trocar a const.
- A checagem usa reqwest próprio (proxy do sistema por env), não a política de proxy da sessão.
- Visual não conferido (fumaça para no login).
