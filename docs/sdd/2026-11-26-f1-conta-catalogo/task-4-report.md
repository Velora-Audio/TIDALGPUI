> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 4 — relatório: Auth do TIDAL (config, grant, PKCE, refresh, logout, test server)

## Status: DONE

Três commits atômicos em `main`, na ordem exigida, cada um compilando e passando seus testes sozinho:

```
ed93be5 feat(tidal): grant, PKCE e refresh
a004a5d test(tidal): servidor HTTP local de teste
ae0fff8 feat(tidal): configuração do cliente e endpoints
```

## Implementado

- `crates/tidal/src/config.rs` — `ClientIds`, `Flow` (serde lowercase), `ClientConfig` com
  `device()`/`pkce()` (vazio → embutidos em base64 duplo, PKCE sem secret) e `Debug` manual
  com `"<set>"`; `Endpoints` com `Default` = auth/v1/v2/openapi de produção e campos
  públicos (tests sobrescrevem). `BUILTIN_DEVICE_ID`/`BUILTIN_DEVICE_SECRET`/`BUILTIN_PKCE_ID`
  copiados byte-a-byte de `labs/TidalFast/src/auth/tidal.rs` linhas 64–69, mantidos em base64
  duplo e decodificados em runtime; nunca impressos.
- `crates/tidal/src/auth/grant.rs` — `TidalGrant` (Serialize/Deserialize, **sem Debug**,
  `Clone/Default/PartialEq`), `valid()`, `needs_refresh(now)` (`now + 300 >= expires_at`),
  `from_response(prev, cfg, resp, now)` que repõe refresh_token/user_id/country_code/scope do
  grant anterior quando a resposta omite; `TokenResponse`/`TokenUser` (portados de
  `talune-api/src/store.rs` + shape do TidalFast).
- `crates/tidal/src/auth/error.rs` — `AuthError` (thiserror, mensagens sem segredos) e
  `classify(status, error)`: 429→`RateLimited`, `authorization_pending`→Pending,
  `slow_down`→Slow, `expired_token`→Expired, `invalid_grant`→Rejected("a sessão expirou ou
  foi revogada"), `invalid_client|unauthorized_client`→Rejected("confira o client id do
  TIDAL nas configurações"), `access_denied`→Rejected, 408/5xx→Unreachable, outro 4xx→Rejected.
- `crates/tidal/src/auth/pkce.rs` — `PkceLogin{url,..}`, `pkce_begin` (verifier = base64url
  sem padding de 32 bytes aleatórios, S256, `client_unique_key` 16 hex, URL exata do brief
  com `redirect_uri=https%3A%2F%2Ftidal.com%2Fandroid%2Flogin%2Fauth` e **sem** `scope`),
  `parse_redirect` (`?code=` decodificado, código puro, `?error=`→Rejected, nada→NoCode),
  `pkce_finish` (POST `{auth}/token` com code/grant_type/redirect_uri/scope/code_verifier/
  client_unique_key/client_id — **sem** `client_secret`).
- `crates/tidal/src/auth/refresh.rs` — `refresh` (mesmo client_id/secret do grant; 429 e
  `slow_down` → `Unreachable` para manter o grant) e `logout` (POST `{v1}/logout` com
  Bearer, erros ignorados).
- `crates/tidal/src/test_server.rs` — `#[cfg(any(test, feature = "test-support"))]`, feature
  `test-support` no `crates/tidal/Cargo.toml`. API: `TestServer::start()` (127.0.0.1:0),
  `base_url()`, `on(method, path, ScriptedResponse)` (status, headers, body, delay opcional;
  script em sequência repetindo o último; roteamento ignora a query), `requests()` /
  `requests_to(method, path)` devolvendo `RecordedRequest{method, path+query, headers, body}`
  com `body_text()`/`header()`. Uma tarefa tokio por conexão (10 paralelas ok), lê
  `content-length` e `chunked`, responde `connection: close`.
- `crates/tidal/src/lib.rs` — `pub mod auth; pub mod config;` + test_server gateado.
- `Cargo.toml` (workspace) — `tokio` (rt-multi-thread, macros, sync, time, net, io-util),
  `reqwest 0.12` (default-features=false + rustls-tls-native-roots, json, gzip, http2,
  socks), `serde_json`, `base64`, `sha2`, `rand 0.9`, `url`; todos usados com
  `workspace = true` no crate. `Cargo.lock` atualizado.

## Evidência TDD (red → green, por commit)

- Commit 1: testes de `config.rs` com stubs `todo!()` → `cargo test -p tidalgpui-tidal`:
  **FAILED. 1 passed; 5 failed** → implementação → **ok. 6 passed**.
- Commit 2: testes de `test_server.rs` com stubs → **FAILED: 4 failed** (10 total) →
  implementação → 1ª rodada ainda falhou 1 teste (rota casava com a query; corrigido para
  rotear pelo caminho sem query) → **ok. 10 passed**, clippy `-D warnings` limpo, build com
  `--features test-support` ok.
- Commit 3: 15 testes de `auth::*` com stubs → **FAILED (15 failed; 28 passed no total)** →
  implementação → 1 falha restante (`classify(408)` caía no 4xx; 408 agora é tratado antes)
  → **ok. 29 passed; 0 failed**.

## check.sh

`nix develop -c scripts/check.sh` antes do último commit: **tudo verde** —
`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace` (inclui os 29 testes do `tidalgpui-tidal`; nenhum FAILED).

## Arquivos

- Criados: `crates/tidal/src/config.rs`, `crates/tidal/src/auth/{mod,grant,error,pkce,refresh}.rs`, `crates/tidal/src/test_server.rs`
- Modificados: `crates/tidal/src/lib.rs`, `crates/tidal/Cargo.toml`, `Cargo.toml`, `Cargo.lock`

## Self-review

- Segredos: `TidalGrant` sem `Debug` (o teste usa `.err().expect(..)` porque `expect_err`
  exigiria `Debug`); `ClientConfig`/`PkceLogin` com `Debug` manual sem valores; erros carregam
  só classificações (`error_messages_carry_no_secrets` testa isso); ids embutidos nunca em
  string impressa (teste usa `contains` sem imprimir).
- RFC 7636 appendix B: `pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk") ==
  "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"` testado.
- `refresh` com 429/`slow_down` devolve `Unreachable` (grant mantido) e `invalid_grant`
  devolve `Rejected` — coberto por `refresh_busy_keeps_grant` e `refresh_invalid_grant_is_rejected`.
- Servidor de teste: 10 requisições paralelas simultaneas servidas e registradas; delay
  respeitado; script repete a última resposta; rota desconhecida → 404 registrado.

## Portado do Talune (reescrito, nomes do brief)

- `talune-api/src/auth/test_support.rs` → base do `test_server.rs` (accept loop por conexão,
  leitura de request por content-length, registro de requests) — generalizado para rotas
  método+caminho com scripts, headers, body em bytes, delay e chunked.
- `talune-api/src/store.rs` `TokenResponse` → `auth/grant.rs` (acrescido de `user_id`/`user`
  do shape do TidalFast).
- `talune-api/src/auth.rs` / `auth/external.rs` → lógica de `post_token` (form POST, classify
  sem devolver corpo) e `parse_redirect` (query do redirect colado) — sem loopback, stdin,
  webbrowser, IPC ou LoginManager.
- Comportamento reescrito (não copiado) de `labs/TidalFast/src/auth/tidal.rs`: `classify`
  (tabela do brief), `from_response` mantendo campos anteriores, `pkce_begin`/`parse_redirect`/
  `pkce_finish`, refresh que converte 429/`slow_down` em `Unreachable`, logout best-effort, e
  as constantes em base64 duplo (ruling do plan).

## Concerns / observações

- `refresh` envia `client_unique_key` quando o grant o tem (fluxo PKCE) — o TidalFast guarda a
  chave "para o refresh" mas não a envia; mantive o envio (o Talune envia). Se o TIDAL
  recusar refresh com esse campo extra, é remover uma linha em `refresh.rs`.
- `needs_refresh` segue o brief literalmente (`now + 300 >= expires_at`), donc `expires_at == 0`
  força refresh sempre — intencional conforme a especificação da tarefa.
- `Endpoints.auth` é a base `.../v1/oauth2` e o token endpoint é `{auth}/token`; o login page
  (`LOGIN_URL`) é constante porque o brief fixa `https://login.tidal.com/authorize`.
- Testes de rede só contra 127.0.0.1; nenhuma fixture foi copiada (esta tarefa não usa as
  fixtures do TidalFast, só JSONs inline de resposta de token).

## Fix report — review "Debug sem segredos" (commit `3160e9a fix(tidal): Debug sem segredos`)

Achados do finding + grep completo de `derive(...Debug...)`/`impl Debug` no crate, e o que foi feito:

- `auth/grant.rs` `TokenResponse` — carregava `access_token`/`refresh_token`: `Debug` **removido** (sem Debug algum, como `TidalGrant`).
- `auth/grant.rs` `TokenUser` — parte do payload de token (no TIDAL real traz e-mail): `Debug` **removido** também.
- `config.rs` `ClientIds` — carregava `device_secret` e os ids: `Debug` derivado trocado por
  manual com `"<set>"`/`"<unset>"` por campo. Novo teste `client_ids_debug_hides_values`.
- `auth/pkce.rs` `PkceLogin` — o Debug manual imprimia `url`, que leva `client_id`,
  `client_unique_key` e o desafio: agora `finish_non_exhaustive()` puro.
- `test_server.rs` `RecordedRequest` — headers/body podem carregar Bearer token, código ou
  verifier, e a query do caminho pode ter `?code=`: Debug manual mostra só método, caminho
  sem query, **nomes** dos cabeçalhos e `body_len`.
- `test_server.rs` `ScriptedResponse` — o corpo pode ser uma resposta de token roteirizada:
  Debug manual análogo (status, nomes dos cabeçalhos, `body_len`, delay).
- Verificados e deixados como estavam (sem segredos): `Flow`, `Endpoints` (URLs),
  `AuthError` (só strings de classificação; `thiserror` exige `Debug`), `ClientConfig`
  (já tinha Debug manual `"<set>"`), `TidalGrant` (sem Debug por design).
- Novo teste `debug_hides_bodies_header_values_and_query` no test server: manda uma request
  com `?code=`, `Authorization: Bearer …` e corpo com `code_verifier=…` e afirma que o
  `format!("{:?}")` do `RecordedRequest` (e de um `ScriptedResponse` com token no corpo) não
  contém nenhum desses valores.

Verificação: `nix develop -c cargo test -p tidalgpui-tidal` → **31 passed, 0 failed**;
`cargo clippy -p tidalgpui-tidal --all-targets -- -D warnings` limpo; `cargo fmt --check` ok.
`client_unique_key` no refresh segue como estava (aceito na review).
