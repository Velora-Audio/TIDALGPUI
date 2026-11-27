> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 5 — Login por device code (RFC 8628): relatório

## Resumo

- **Status:** concluída. Commit atômico `695dfda` em `main`: `feat(tidal): login por device code` (3 arquivos, +488/−2).
- **Arquivos:** criado `crates/tidal/src/auth/device.rs`; modificado `crates/tidal/src/auth/mod.rs` (módulo + reexportes) e `crates/tidal/Cargo.toml` (dev-dep `tokio` com `test-util` para `tokio::time::pause` nos testes de timing).

## Interfaces entregues

- `pub struct DeviceCode { pub user_code, pub verification_uri, pub verification_uri_complete, device_code (privado), pub expires_in: u64, pub interval: u64 }` com `Debug` manual que mostra só `user_code`, URIs, `expires_in` e `interval` (`finish_non_exhaustive`) — o `device_code` nunca aparece.
- `pub async fn device_start(http, ep, cfg) -> Result<DeviceCode, AuthError>`: POST `{auth}/device_authorization` com `client_id` + `scope`, **sem** `client_secret`; URI sem esquema ganha `https://` (e `verification_uri_complete` vazio cai em `{uri}/{user_code}`); `interval` = `unwrap_or(2).max(1)`; `expires_in` padrão 300. Erros classificados com `classify` + `error_code` (mesmo mapa do T4), corpo de erro nuncaCopiado.
- `pub async fn device_poll(http, ep, cfg, code, cancel: watch::Receiver<bool>) -> Result<TidalGrant, AuthError>`: espera `interval`, POST `{auth}/token` via `post_token` com `grant_type=urn:ietf:params:oauth:grant-type:device_code`, `device_code`, `scope`, `client_id` (e `client_secret` quando não vazio, como no refresh). `Pending` continua; `Slow`/429 somam 5 s ao intervalo; `Unreachable` (rede fora) retenta até o prazo; `Expired`/`Rejected` encerram; `cancel` (valor `true` ou remetente descartado) → `Cancelled` em qualquer ponto (esperando, durante a espera ou durante a requisição, via `select!` com `wait_for`); prazo (`tokio::time::Instant::now() >= deadline`) → `Expired`. Sucesso → `TidalGrant::from_response(None, cfg, resp, now_secs())`.

## Testes (TDD: falharam com stubs `todo!()`, passaram após a implementação)

`nix develop -c cargo test -p tidalgpui-tidal` → **39 passed; 0 failed**. Novos (8):

- `device_start_omits_secret` — corpo tem `client_id`/`scope`, não tem `client_secret`; `Debug` não mostra o `device_code`.
- `device_uri_gets_scheme` — URI sem esquema ganha `https://`; `verification_uri_complete` vazio vira `uri/user_code`; `interval` ausente → 2, `interval: 0` → 1; `expires_in` ausente → 300.
- `device_poll_waits_through_pending` (`start_paused`) — pending, pending, 200 → grant com `user_id`/`country_code`; 3 POSTs no `/token` com o `grant_type` device URL-encoded.
- `device_poll_slow_down_backs_off` (`start_paused`) — slow_down + 429: intervalo 1 s → sondas em t=1, t=7 e t=18 (elapsed ≥ 17 s, provando +5 s em cada um).
- `device_poll_cancel_stops` (`start_paused`) — cancel durante a primeira espera → `Cancelled` com 0 requisições.
- `device_poll_expired_stops` (`start_paused`) — `expired_token` → `Expired` após 1 sonda.
- `device_poll_deadline_expires_without_more_polls` (`start_paused`) — prazo encerra → `Expired` sem sonda extra.
- `device_poll_retries_network_until_the_deadline` (`start_paused`) — endpoint morto (rede fora) retenta até o prazo → `Expired`.

Verificações: `cargo clippy -p tidalgpui-tidal --all-targets -- -D warnings` limpo; `nix develop -c scripts/check.sh` → exit 0 (fmt + clippy workspace + todos os testes, 13 sutes ok).

## Portado do Talune / reescrito do TidalFast

- **Talune** (`talune-api/src/auth/device.rs`, `device_tests.rs`): estrutura do polling (deadline local + intervalo que cresce com `slow_down`, select com cancelamento, rede fora = retenta) e o `Debug` que esconde o código do dispositivo. Reescrito para as interfaces do T4: `DeviceCode` com campos públicos em segundos (não `Duration`), `post_token`/`classify`/`AuthError` do próprio crate, `TidalGrant::from_response`, `watch::Receiver<bool>` direto (sem `LoginCancel`), e `interval` mínimo 1 / padrão 2 conforme o brief (Talune usava padrão 5 e mínimo 1).
- **TidalFast** (`labs/TidalFast/src/auth/tidal.rs`, `device_start_at`/`device_poll_at`, linhas ~357–531): `with_scheme` (URI sem esquema ganha `https://`), fallback de `verification_uri_complete` para `{uri}/{user_code}`, defaults `expires_in` 300 / `interval` 2 com mínimo 1, backoff de 5 s também no 429, reenvio de rede até o deadline e cancel observado no `select!` do sleep. Reescrito sem `log`, sem `TokenAnswer` próprio (usa `AuthError` do T4) e sem troca automática de código expirado (`device_sign_in`/`CODE_REFRESHES` não fazem parte desta tarefa — ficam para a sessão do app em T11).

## Preocupações

- Adicionei a feature `test-util` do tokio como **dev-dependency** de `tidalgpui-tidal` (não no `[workspace.dependencies]` global) para não inflar o binário de produção; se outros crates precisarem de `start_paused`, mover para o workspace.
- A sonda envia `client_secret` quando o fluxo device tem secret (espelho do `refresh`); o brief só proíbe o secret no `device_start`, e o TidalFast/python-tidal também o enviam no `/token` do fluxo device.
- `device_poll` não troca o código por um novo quando expira (o `CODE_REFRESHES` do TidalFast); isso é decisão da camada de sessão (T11), como no plano.
