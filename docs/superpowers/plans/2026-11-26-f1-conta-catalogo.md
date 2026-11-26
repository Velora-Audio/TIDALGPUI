# F1 Conta e catálogo: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Login no TIDAL (PKCE hi-res e device code), sessão guardada no cofre do sistema e restaurada ao abrir, cliente HTTP com as regras do TIDAL e o catálogo básico (conta, faixa, álbum, artista, playlist, mix, busca) como tipos do `model`.

**Architecture:** `desktop-platform` ganha diretórios, gravação atômica e o cofre de segredos (genéricos, sem TIDAL). `tidalgpui-model` ganha os tipos do domínio. `tidalgpui-tidal` é async puro sobre tokio + reqwest, sem GPUI: auth, tokens, pipeline HTTP e endpoints, com DTOs privados convertidos para o `model`. O `app` roda um runtime tokio estático; a UI aguarda o `JoinHandle` num `cx.spawn` e aplica o resultado na entidade `Session` (padrão de `GPUI-KIT/website/docs/image.md` e `task.md`).

**Tech Stack:** Rust 1.98, GPUI-KIT 0.11, tokio 1, reqwest 0.12 (rustls), serde, keyring 3, directories 6, thiserror 2.

**Spec:** `docs/superpowers/specs/2026-11-26-tidalgpui-design.md` (roteiro: `docs/superpowers/plans/2026-11-26-roadmap.md`)

## Global Constraints

- Raiz: `/home/gusmunix/Developer/TidalGPUI/source`. Todo comando via `nix develop -c ...`. Verificação por tarefa: `cargo check/clippy -D warnings/test -p <crate tocado>`; `scripts/check.sh` antes do último commit da tarefa.
- Commits atômicos, mensagem em português `tipo(escopo): descrição`, cada um compilando sozinho.
- Direção: `tidal → model`; `desktop-platform` e `audio-out` sem crates `tidalgpui-*`; só `app` depende de GPUI-KIT; `tidal` não depende de GPUI.
- Dependências novas vão em `[workspace.dependencies]` e são usadas com `workspace = true`; crate novo não óbvio ganha comentário de uma linha no `Cargo.toml`.
- Segredos (access/refresh token, client secret, código PKCE, verifier) nunca em log, `Debug`, `Display` de erro ou mensagem de teste. `TidalGrant` não implementa `Debug`; `ClientConfig` mostra `"<set>"`.
- Sem arquivo de texto com token: só o cofre do sistema. Cofre indisponível: a sessão vale até fechar o app, sem fallback em arquivo.
- Credenciais OAuth (ruling desta fase, ver ledger): primeiro `settings.json` (`tidal_client_id`, `tidal_client_secret`, `tidal_pkce_client_id`); vazio, os ids públicos embutidos que os clientes abertos usam (python-tidal, TidalFast, Talune), guardados em base64 duplo como em python-tidal. Nunca logados.
- Rede fora da thread da UI. Nenhuma mutação de entidade GPUI dentro de tarefa tokio.
- Testes de rede contra servidor local (`127.0.0.1`), nunca contra o TIDAL. Fixtures JSON copiadas de `labs/TidalFast/src/api/tidal/fixtures/` para `crates/tidal/tests/fixtures/` (dados, não código).
- Referências de leitura (somente leitura): `labs/TidalFast/docs/_reference/tidal-api.md` (§1 auth, §3 endpoints, §5 HTTP), `how-it-connects.md`; código do Talune em `/home/gusmunix/Developer/Velora Audio/talune-core/crates/talune-api/src/` (pode ser portado); código do TidalFast em `labs/TidalFast/src/auth/tidal.rs`, `src/api/tidal/mod.rs` (referência de comportamento, reescrever).
- Interface otimista: respostas atrasadas (geração antiga) são descartadas, nunca desfazem a ação do usuário.

## Review Focus

1. Rajada de 401 com token expirado: deve custar um único refresh e as requisições seguem com o token novo. Teste em T6 (`a_burst_of_401s_costs_one_refresh`).
2. TIDAL respondendo 429 em série: todas as requisições esperam o `Retry-After` (teto 30 s) e no fim recebem `RateLimited`, sem martelar. Teste em T6 (`rate_limit_waits_retry_after_then_gives_up`).
3. Refresh com `invalid_grant` ao abrir o app: volta ao login e apaga o grant; refresh com 429 ou rede fora: mantém o grant. Testes em T4 (`refresh_invalid_grant_is_rejected`, `refresh_busy_keeps_grant`) e T11 (`restore_rejected_grant_signs_out_and_deletes`).
4. Cofre do sistema indisponível (sem Secret Service): o login funciona na sessão atual e avisa; nada vai para arquivo. Teste em T11 (`sign_in_without_keyring_keeps_session_in_memory`).
5. Resposta que chega depois de cancelar ou sair (geração antiga) não reabre a sessão. Teste em T11 (`late_sign_in_after_cancel_is_dropped`).

---

### Task 1: Diretórios e gravação atômica em `desktop-platform` (N2, GLM Flash)

**Files:**
- Create: `crates/desktop-platform/src/paths.rs`, `crates/desktop-platform/src/fs.rs`
- Modify: `crates/desktop-platform/src/lib.rs`, `crates/desktop-platform/Cargo.toml`, `Cargo.toml` (workspace deps `directories = "6"`, dev `tempfile = "3"`)

**Interfaces:**
- Produces:
  - `pub struct AppDirs { pub config: PathBuf, pub state: PathBuf, pub cache: PathBuf }`
  - `AppDirs::for_app(qualifier: &str, organization: &str, application: &str) -> Option<AppDirs>` via `directories::ProjectDirs`: `config = config_dir`, `cache = cache_dir`, `state = state_dir()` quando existir (Linux) senão `data_local_dir`.
  - `AppDirs::under(root: &Path) -> AppDirs` (`root/config`, `root/state`, `root/cache`; para testes e perfis).
  - `pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()>`: cria o diretório pai, grava em temporário no mesmo diretório, `sync_all`, `rename` sobre o destino; no Unix também `sync_all` do diretório.
  - `pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()>`: igual, com permissão `0o600` no Unix antes do rename.

- [x] **Step 1: Testes que falham** em `fs.rs` (`#[cfg(test)]`, `tempfile::tempdir`):
  - `write_atomic_creates_parent_and_writes`: grava em `dir/a/b/f.json`, lê `b"x"`.
  - `write_atomic_replaces_existing`: grava `b"1"` depois `b"2"`, lê `b"2"`.
  - `write_atomic_leaves_no_temp_files`: após gravar, o diretório só contém `f.json`.
  - `#[cfg(unix)] write_private_is_owner_only`: modo `& 0o777 == 0o600`.
  - Em `paths.rs`: `under_builds_three_dirs`: `AppDirs::under("/r")` → `/r/config`, `/r/state`, `/r/cache`.
- [x] **Step 2:** `cargo test -p desktop-platform` → FAIL.
- [x] **Step 3:** Implementar.
- [x] **Step 4:** `cargo test -p desktop-platform` → PASS; clippy limpo.
- [x] **Step 5: Commits** `feat(platform): diretórios do app` e `feat(platform): gravação atômica e privada`.

### Task 2: Cofre de segredos em `desktop-platform` (N3, Mistral Large 4)

**Files:**
- Create: `crates/desktop-platform/src/secrets.rs`
- Modify: `crates/desktop-platform/src/lib.rs`, `crates/desktop-platform/Cargo.toml`, `Cargo.toml`, `flake.nix` (adicionar `dbus` às bibliotecas se o backend Linux precisar)

**Interfaces:**
- Produces:
  - `#[derive(Debug, thiserror::Error)] pub enum SecretError { #[error("cofre do sistema indisponível: {0}")] Unavailable(String), #[error("o cofre do sistema não respondeu a tempo")] Timeout, #[error("a gravação no cofre não confere")] Verification, #[error("erro do cofre: {0}")] Other(String) }`. Nenhuma variante carrega o valor do segredo.
  - `pub trait SecretStore: Send + Sync { fn load(&self, key: &str) -> Result<Option<String>, SecretError>; fn save(&self, key: &str, value: &str) -> Result<(), SecretError>; fn delete(&self, key: &str) -> Result<(), SecretError>; }` (`delete` de chave inexistente é `Ok`).
  - `pub struct KeyringStore` com `KeyringStore::new(service: &str) -> KeyringStore`: crate `keyring` 3 (backends nativos: Secret Service no Linux, Keychain no macOS, Credential Manager no Windows). Toda operação roda numa única thread dedicada (`std::thread` + canal), com timeout de 30 s por operação → `Timeout`. `save` relê e compara → `Verification` se diferir.
  - `pub struct MemoryStore` (`Default`), público para testes de outros crates.

- [x] **Step 1: Testes que falham**:
  - `memory_store_roundtrip`: save → load `Some(v)`; delete → load `None`; delete de novo `Ok`.
  - `secret_error_display_has_no_value`: `format!("{}", SecretError::Other("x".into()))` não contém um valor de segredo salvo no teste.
  - `#[ignore] keyring_store_roundtrip_live` (precisa do cofre real): service `"tidalgpui-test"`, chave aleatória; save/load/delete.
- [x] **Step 2:** FAIL. **Step 3:** Implementar. **Step 4:** `cargo test -p desktop-platform` → PASS; `cargo test -p desktop-platform -- --ignored keyring_store_roundtrip_live` → PASS no KDE (o orquestrador também roda).
- [x] **Step 5: Commit** `feat(platform): cofre de segredos do sistema`.

### Task 3: Tipos do domínio em `tidalgpui-model` (N1, DeepSeek Flash)

**Files:**
- Create: `crates/model/src/ids.rs`, `quality.rs`, `image.rs`, `catalog.rs`, `account.rs`, `page.rs`
- Modify: `crates/model/src/lib.rs` (reexporta tudo), `crates/model/Cargo.toml` (`serde` com `derive`)

**Interfaces:**
- Produces (todos `Debug, Clone, PartialEq, Serialize, Deserialize`; ids também `Eq, Hash`, e os numéricos `Copy`; `Display` dos ids mostra o valor):
  - `ids.rs`: `TrackId(pub u64)`, `AlbumId(pub u64)`, `ArtistId(pub u64)`, `VideoId(pub u64)`, `UserId(pub u64)`, `PlaylistId(pub String)`, `MixId(pub String)`.
  - `quality.rs`: `enum AudioQuality { Low, High, Lossless, HiResLossless }` com `PartialOrd, Ord` nessa ordem; `fn as_api(self) -> &'static str` (`"LOW"`, `"HIGH"`, `"LOSSLESS"`, `"HI_RES_LOSSLESS"`); `fn from_api(s: &str) -> Option<Self>` (aceita também `"HI_RES"` → `HiResLossless`).
  - `image.rs`: `struct Image(pub String)` (uuid do TIDAL); `fn url(&self, width: u32, height: u32) -> String` = `https://resources.tidal.com/images/{uuid com '-' trocado por '/'}/{w}x{h}.jpg`.
  - `catalog.rs`: `ArtistRef { id: ArtistId, name: String }`; `AlbumRef { id: AlbumId, title: String, cover: Option<Image> }`; `Track { id, title, version: Option<String>, duration_secs: u32, track_number: u32, volume_number: u32, explicit: bool, artists: Vec<ArtistRef>, album: Option<AlbumRef>, quality: Option<AudioQuality>, streamable: bool }`; `Album { id, title, artists: Vec<ArtistRef>, cover: Option<Image>, release_date: Option<String>, number_of_tracks: u32, duration_secs: u32, explicit: bool, quality: Option<AudioQuality> }`; `Artist { id, name, picture: Option<Image> }`; `Playlist { id: PlaylistId, title, description: Option<String>, creator_name: Option<String>, image: Option<Image>, square_image: Option<Image>, number_of_tracks: u32, duration_secs: u32 }`; `Mix { id: MixId, title, subtitle: Option<String>, image_url: Option<String> }`; `SearchResults { artists: Page<Artist>, albums: Page<Album>, tracks: Page<Track>, playlists: Page<Playlist> }`.
  - `account.rs`: `User { id: UserId, name: String, picture: Option<Image>, country_code: String }`; `Subscription { kind: String, status: String, valid_until: Option<String>, highest_quality: Option<AudioQuality> }`.
  - `page.rs`: `Page<T> { items: Vec<T>, offset: u32, limit: u32, total: u32 }`; `fn has_more(&self) -> bool` (`offset + items.len() < total`); `Page::empty()`.
    - **Correção na T8 (ver ledger):** `has_more` passou a usar a janela do
      TIDAL (`offset + limit < total`), com `next_offset()`, porque itens
      filtrados (vídeos) deixam a lista menor que a janela.

- [x] **Step 1: Testes que falham**:
  - `image_url_uses_slashes`: `Image("a1b2-c3d4".into()).url(320, 320) == "https://resources.tidal.com/images/a1b2/c3d4/320x320.jpg"`.
  - `quality_api_roundtrip_and_order`: `from_api(q.as_api()) == Some(q)` para as quatro; `Low < HiResLossless`; `from_api("HI_RES") == Some(HiResLossless)`; `from_api("x") == None`.
  - `page_has_more`: `Page { items: vec![1,2], offset: 0, limit: 2, total: 3 }.has_more()`; com `total: 2` não.
- [x] **Step 2:** FAIL. **Step 3:** Implementar. **Step 4:** PASS.
- [x] **Step 5: Commit** `feat(model): tipos do catálogo e da conta`.

### Task 4: Auth do TIDAL: configuração, grant, PKCE, refresh e logout (N3, Mistral Large 4)

**Files:**
- Create: `crates/tidal/src/config.rs`, `crates/tidal/src/auth/{mod.rs,grant.rs,error.rs,pkce.rs,refresh.rs}`, `crates/tidal/src/test_server.rs`
- Modify: `crates/tidal/src/lib.rs`, `crates/tidal/Cargo.toml`, `Cargo.toml` (workspace: `tokio`, `reqwest` com `rustls-tls-native-roots, json, gzip, http2, socks`, `serde`, `serde_json`, `thiserror`, `base64`, `sha2`, `rand`, `url`)

**Interfaces:**
- Consumes: nada de T1 a T3.
- Produces:
  - `config.rs`: `pub struct ClientIds { pub device_id: Option<String>, pub device_secret: Option<String>, pub pkce_id: Option<String> }`; `pub enum Flow { Device, Pkce }` (serde); `pub struct ClientConfig { pub flow: Flow, pub client_id: String, pub client_secret: String }` com `ClientConfig::device(&ClientIds)` e `ClientConfig::pkce(&ClientIds)` (vazio → embutidos em base64 duplo; PKCE sem secret); `Debug` manual mostrando `"<set>"`. `pub struct Endpoints { pub auth: String, pub v1: String, pub v2: String, pub openapi: String }` com `Default` = `https://auth.tidal.com/v1/oauth2`, `https://api.tidal.com/v1`, `https://api.tidal.com/v2`, `https://openapi.tidal.com/v2`.
  - `auth/grant.rs`: `pub struct TidalGrant { pub flow: Flow, pub client_id: String, pub client_secret: String, pub access_token: String, pub refresh_token: String, pub expires_at: u64, pub user_id: u64, pub country_code: String, pub client_unique_key: String, pub scope: String }` (Serialize/Deserialize, **sem Debug**); `fn valid(&self) -> bool` (client_id e refresh_token não vazios, user_id ≠ 0); `fn needs_refresh(&self, now: u64) -> bool` (`now + 300 >= expires_at`); `fn from_response(prev: Option<&TidalGrant>, cfg: &ClientConfig, resp: TokenResponse, now: u64) -> TidalGrant` (mantém refresh_token, user_id, country_code e scope anteriores quando a resposta omite).
  - `auth/error.rs`: `pub enum AuthError { Pending, Slow, Expired, Rejected(String), RateLimited, Unreachable(String), Cancelled, NoCode }` (thiserror; mensagens sem segredos); `fn classify(status: u16, error: Option<&str>) -> AuthError` conforme `tidal-api.md` §1 e o mapeamento do TidalFast (`authorization_pending`→Pending, `slow_down`→Slow, `expired_token`→Expired, `invalid_grant`→Rejected("a sessão expirou ou foi revogada"), `invalid_client|unauthorized_client`→Rejected("confira o client id do TIDAL nas configurações"), `access_denied`→Rejected, 429→RateLimited, 408 e 5xx→Unreachable, outro 4xx→Rejected).
  - `auth/pkce.rs`: `pub struct PkceLogin { pub url: String, verifier: String, client_unique_key: String }`; `pub fn pkce_begin(cfg: &ClientConfig) -> PkceLogin` (verifier = base64url sem padding de 32 bytes aleatórios; challenge S256; `client_unique_key` = 16 hex; URL `https://login.tidal.com/authorize?response_type=code&redirect_uri=https%3A%2F%2Ftidal.com%2Fandroid%2Flogin%2Fauth&client_id=…&lang=EN&appMode=android&client_unique_key=…&code_challenge=…&code_challenge_method=S256&restrict_signup=true`); `pub fn parse_redirect(input: &str) -> Result<String, AuthError>` (código de `?code=`, decodificado, aceita código puro, `?error=` → Rejected, nada → NoCode); `pub async fn pkce_finish(http: &reqwest::Client, ep: &Endpoints, cfg: &ClientConfig, login: &PkceLogin, code: &str) -> Result<TidalGrant, AuthError>` (POST `{auth}/token`: `code`, `grant_type=authorization_code`, `redirect_uri`, `scope=r_usr w_usr w_sub`, `code_verifier`, `client_unique_key`, `client_id`).
  - `auth/refresh.rs`: `pub async fn refresh(http, ep, grant: &TidalGrant) -> Result<TidalGrant, AuthError>` (mesmo client_id do grant; 429 ou `slow_down` → `Unreachable`, para o grant ser mantido); `pub async fn logout(http, ep, access_token: &str)` (POST `{v1}/logout` com Bearer, erros ignorados).
  - `test_server.rs` (`#[cfg(any(test, feature = "test-support"))]`, feature `test-support` no Cargo.toml): servidor HTTP/1.1 local com respostas roteirizadas por método+caminho e registro das requisições recebidas (cabeçalhos e corpo), para T4 a T9 e para o app. Base: `talune-api/src/auth/test_support.rs`.
- [x] **Step 1: Testes que falham** (contra `test_server`):
  - `pkce_url_has_challenge_and_no_scope`; `pkce_challenge_matches_rfc7636` (vetor do apêndice B da RFC 7636); `parse_redirect_extracts_code`, `parse_redirect_accepts_bare_code`, `parse_redirect_error_is_rejected`, `parse_redirect_empty_is_no_code`.
  - `pkce_finish_posts_verifier_without_secret` (corpo tem `code_verifier`, não tem `client_secret`).
  - `refresh_keeps_refresh_token_when_omitted`; `refresh_invalid_grant_is_rejected`; `refresh_busy_keeps_grant` (429 → `Unreachable`).
  - `client_config_debug_hides_ids` (`format!("{:?}", cfg)` não contém o client id).
  - `classify_maps_oauth_errors` (tabela acima).
- [x] **Step 2:** FAIL. **Step 3:** Implementar (pode portar de `talune-api/src/auth.rs` e `auth/external.rs`). **Step 4:** `cargo test -p tidalgpui-tidal` → PASS.
- [x] **Step 5: Commits** `feat(tidal): configuração do cliente e endpoints`, `test(tidal): servidor HTTP local de teste`, `feat(tidal): grant, PKCE e refresh`.

### Task 5: Login por device code (N3, Mistral Large 4)

**Files:** Create `crates/tidal/src/auth/device.rs`; Modify `auth/mod.rs`.

**Interfaces:**
- Consumes: `ClientConfig`, `Endpoints`, `TidalGrant::from_response`, `AuthError`, `test_server` (T4).
- Produces: `pub struct DeviceCode { pub user_code: String, pub verification_uri: String, pub verification_uri_complete: String, device_code: String, pub expires_in: u64, pub interval: u64 }`; `pub async fn device_start(http, ep, cfg) -> Result<DeviceCode, AuthError>` (POST `{auth}/device_authorization` com `client_id` e `scope`, **sem secret**; URI sem esquema ganha `https://`; `interval` mínimo 1, padrão 2; `expires_in` padrão 300); `pub async fn device_poll(http, ep, cfg, code: &DeviceCode, cancel: tokio::sync::watch::Receiver<bool>) -> Result<TidalGrant, AuthError>` (espera `interval`, POST `{auth}/token` com `grant_type=urn:ietf:params:oauth:grant-type:device_code`; `Pending` continua; `Slow`/429 somam 5 s ao intervalo; rede fora tenta até o prazo; `Expired` e `Rejected` encerram; `cancel` → `Cancelled`; prazo → `Expired`).
- [x] **Step 1: Testes que falham**: `device_start_omits_secret`, `device_uri_gets_scheme`, `device_poll_waits_through_pending`, `device_poll_slow_down_backs_off` (intervalo cresce 5 s; use `tokio::time::pause`), `device_poll_cancel_stops`, `device_poll_expired_stops`.
- [x] **Step 2–4:** FAIL → implementar (base `talune-api/src/auth/device.rs`) → PASS.
- [x] **Step 5: Commit** `feat(tidal): login por device code`.

### Task 6: Tokens e pipeline HTTP do TIDAL (N4, GLM 5.3)

**Files:** Create `crates/tidal/src/{tokens.rs,http.rs,api.rs,error.rs}`; Modify `lib.rs`.

**Interfaces:**
- Consumes: T4 (`TidalGrant`, `refresh`, `Endpoints`, `AuthError`), `test_server`.
- Produces:
  - `http.rs`: `pub enum ProxyConfig { Off, System, Http { host: String, port: u16, username: Option<String>, password: Option<String> }, Socks { mesmos campos } }` (SOCKS como `socks5h://`, inválido → erro, nunca conexão direta); `pub struct HttpConfig { pub proxy: ProxyConfig, pub user_agent: String }`; `pub fn build_client(cfg: &HttpConfig) -> Result<reqwest::Client, ApiError>` (timeout 30 s, gzip, http2, rustls).
  - `tokens.rs`: `pub type PersistGrant = Arc<dyn Fn(&TidalGrant) + Send + Sync>`; `pub struct Tokens` com `Tokens::new(grant: TidalGrant, http: reqwest::Client, ep: Endpoints, persist: PersistGrant) -> Arc<Tokens>`; `async fn access_token(&self, rejected: Option<&str>) -> Result<String, ApiError>` (refresh quando `needs_refresh` ou quando `rejected` é o token atual; um único refresh por vez com `tokio::sync::Mutex` e comparação do token; grant novo vai para `persist`; `Rejected` → `ApiError::SignInExpired`); `fn user_id(&self) -> u64`; `fn country_code(&self) -> String`; `fn set_country_code(&self, cc: &str)` (persiste).
  - `error.rs`: `pub enum ApiError { NotSignedIn, SignInExpired, RateLimited, Status { status: u16, sub_status: Option<u32>, message: String }, Network(String), Decode(String) }` (thiserror; `message` legível por subStatus: 4010 limite mensal, 4032/4035 região, 4033 assinatura, 4005 indisponível, 404 não encontrado, 403 não permitido; senão `userMessage`; senão `"TIDAL respondeu HTTP {status}"`).
  - `api.rs`: `pub struct TidalApi { … }` com `TidalApi::new(http: reqwest::Client, ep: Endpoints, tokens: Arc<Tokens>) -> TidalApi`; `pub async fn get_json<T: DeserializeOwned>(&self, base: Base, path: &str, query: &[(&str, String)]) -> Result<T, ApiError>`; `pub enum Base { V1, V2, OpenApi }`. Regras: `Authorization: Bearer`, `x-tidal-client-version: 2025.7.16`, `countryCode` na query; semáforo de 6; GET com até 3 tentativas em erro de rede, corpo truncado ou 5xx, espera `500ms * 2^(n-1)`; 429 lê `Retry-After` (teto 30 s), arma uma espera compartilhada por todas as requisições e tenta de novo, esgotado → `RateLimited`; 401 com subStatus 11002/11003 ou `userMessage` começando com "The token has expired" (expirado) ou 11001/11004/11005/1001 (inválido) → refresh único e repete, falhando de novo → `SignInExpired`; outro 401 (ex.: 4005) → `Status`, sem refresh. Log só método, caminho sem query, status e ms.
- [x] **Step 1: Testes que falham** (servidor local; `tokio::time::pause` onde houver espera):
  - `requests_carry_bearer_version_and_country`.
  - `a_burst_of_401s_costs_one_refresh` (10 GETs simultâneos com token vencido no servidor → 1 POST no `/token`, todos terminam com 200).
  - `availability_401_is_not_expiry` (401 subStatus 4005 → `Status`, nenhum refresh).
  - `rate_limit_waits_retry_after_then_gives_up` (429 com `Retry-After: 2` sempre → espera e `RateLimited` após 3 tentativas).
  - `get_retries_5xx_then_succeeds`; `truncated_json_is_retried_once`.
  - `refresh_rejected_becomes_sign_in_expired`; `refreshed_grant_is_persisted`.
  - `invalid_socks_proxy_is_an_error`.
- [x] **Step 2–4:** FAIL → implementar → PASS (`cargo test -p tidalgpui-tidal`).
- [x] **Step 5: Commits** `feat(tidal): cliente HTTP e proxy`, `feat(tidal): tokens com refresh único`, `feat(tidal): pipeline de requisições do TIDAL`.

### Task 7: Conta: sessão, usuário e assinatura (N2, GLM Flash)

**Files:** Create `crates/tidal/src/account.rs`, `crates/tidal/src/dto/{mod.rs,account.rs}`, fixtures `sessions.json`, `user.json`, `subscription.json` em `crates/tidal/tests/fixtures/`.

**Interfaces:**
- Consumes: `TidalApi::get_json`, `Base` (T6); `model::{User, UserId, Subscription, AudioQuality, Image}` (T3).
- Produces: métodos em `impl TidalApi`: `pub async fn session(&self) -> Result<SessionInfo, ApiError>` (`GET v1/sessions`; `pub struct SessionInfo { pub user_id: u64, pub country_code: String }`); `pub async fn me(&self) -> Result<model::User, ApiError>` (`GET v1/users/{id}`; nome = `firstName`+`lastName`, senão `username`, senão `email` antes do `@`; `picture` → `Image`); `pub async fn subscription(&self) -> Result<model::Subscription, ApiError>` (`GET v1/users/{id}/subscription`). DTOs privados com `#[serde(rename_all = "camelCase")]`, campos opcionais com `default`.
- [x] **Step 1: Testes que falham**: `session_fixture_parses` (valores da fixture), `me_fixture_maps_to_user`, `subscription_fixture_maps` (servidor local servindo as fixtures).
- [x] **Step 2–4:** FAIL → implementar → PASS.
- [x] **Step 5: Commit** `feat(tidal): sessão, usuário e assinatura`.

### Task 8: Catálogo: faixa, álbum, artista, playlist e mix (N2, GLM Flash)

**Files:** Create `crates/tidal/src/catalog.rs`, `crates/tidal/src/dto/catalog.rs`; fixtures `track.json`, `album.json`, `album_tracks.json`, `playlist.json`, `playlist_items.json`, `mix_items.json`.

**Interfaces:**
- Consumes: T6, T3.
- Produces em `impl TidalApi`: `track(TrackId) -> Track` (`v1/tracks/{id}`); `album(AlbumId) -> Album` (`v1/albums/{id}`); `album_tracks(AlbumId, offset: u32, limit: u32) -> Page<Track>` (`v1/albums/{id}/tracks`); `artist(ArtistId) -> Artist` (`v1/artists/{id}`); `artist_top_tracks(ArtistId, offset, limit) -> Page<Track>` (`v1/artists/{id}/toptracks`); `playlist(&PlaylistId) -> Playlist` (`v1/playlists/{uuid}`); `playlist_items(&PlaylistId, offset, limit ≤ 100) -> Page<Track>` (`v1/playlists/{uuid}/items?order=INDEX&orderDirection=ASC`; itens que não são faixa são pulados nesta fase); `mix_items(&MixId, offset, limit) -> Page<Track>` (`v1/mixes/{id}/items`). Conversão DTO → model num só lugar (`dto/catalog.rs`), reutilizada por T9. `audioQuality` via `AudioQuality::from_api`; `duration` em segundos; `streamReady`/`allowStreaming` → `streamable`.
- [x] **Step 1: Testes que falham**: um por endpoint, checando campos concretos da fixture (título, id, número de faixas, primeiro artista, qualidade) e `Page::total`.
- [x] **Step 2–4:** FAIL → implementar → PASS.
- [x] **Step 5: Commits** `feat(tidal): faixa, álbum e artista` e `feat(tidal): playlist e mix`.

### Task 9: Busca (N2, GLM Flash)

**Files:** Create `crates/tidal/src/search.rs`; fixture `search.json`.

**Interfaces:**
- Consumes: conversões de `dto/catalog.rs` (T8), T6.
- Produces: `pub async fn search(&self, query: &str, limit: u32) -> Result<model::SearchResults, ApiError>` (`GET v1/search?query=&types=ARTISTS,ALBUMS,TRACKS,PLAYLISTS&limit=`); consulta vazia ou só espaços → `SearchResults` vazio sem requisição.
- [x] **Step 1: Testes que falham**: `search_fixture_maps_four_kinds`; `blank_query_makes_no_request` (servidor não recebe nada).
- [x] **Step 2–4:** FAIL → implementar → PASS.
- [x] **Step 5: Commit** `feat(tidal): busca`.

### Task 10: Configurações do app (N2, GLM Flash)

**Files:** Create `crates/app/src/settings.rs`; Modify `main.rs` (`mod settings;`), `crates/app/Cargo.toml` (`serde`, `serde_json`, `tempfile` dev).

**Interfaces:**
- Consumes: `desktop_platform::{AppDirs, write_atomic}` (T1); `model::AudioQuality` (T3).
- Produces: `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] #[serde(default)] pub struct Settings { pub version: u32, pub tidal_client_id: Option<String>, pub tidal_client_secret: Option<String>, pub tidal_pkce_client_id: Option<String>, pub tidal_quality: AudioQuality, pub proxy_mode: ProxyMode, pub proxy_host: Option<String>, pub proxy_port: Option<u16>, pub proxy_username: Option<String> }` com `Default` (`version: 1`, `tidal_quality: Lossless`, `proxy_mode: System`); `pub enum ProxyMode { Off, System, Http, Socks }` (serde minúsculo); `Settings::load(dirs: &AppDirs) -> Settings` (`config/settings.json`; ausente → padrão; inválido → padrão e log de aviso sem conteúdo, sem sobrescrever o arquivo); `Settings::save(&self, dirs: &AppDirs) -> io::Result<()>` (`write_atomic`, JSON com indentação); `fn client_ids(&self) -> tidal::ClientIds`; `fn http_config(&self, user_agent: &str) -> tidal::HttpConfig` (senha do proxy fica para F7: `password: None`). `Debug` manual que esconde `tidal_client_secret`.
- [x] **Step 1: Testes que falham**: `missing_file_gives_defaults`, `roundtrip_save_load`, `unknown_fields_are_ignored`, `invalid_json_gives_defaults_and_keeps_file`, `debug_hides_client_secret`.
- [x] **Step 2–4:** FAIL → implementar → PASS.
- [x] **Step 5: Commit** `feat(app): configurações em settings.json`.

### Task 11: Runtime e sessão no app (N4, GLM 5.3)

**Files:** Create `crates/app/src/runtime.rs`, `crates/app/src/session.rs`, `crates/app/src/session/tests.rs`; Modify `main.rs`, `crates/app/Cargo.toml` (`tokio`; dev `tidalgpui-tidal` com feature `test-support`).

**Interfaces:**
- Consumes: T1, T2 (`SecretStore`, `KeyringStore`, `MemoryStore`), T4 a T7, T10.
- Produces:
  - `runtime.rs`: `pub fn runtime() -> &'static tokio::runtime::Runtime` (`LazyLock`, multi-thread, 2 workers, `thread_name("tidalgpui-runtime")`); `pub fn spawn<F>(fut: F) -> tokio::task::JoinHandle<F::Output> where F: Future + Send + 'static, F::Output: Send + 'static`.
  - `session.rs`: `pub enum AuthState { Restoring, SignedOut { notice: Option<String> }, AwaitingDevice { user_code: String, verification_uri: String }, AwaitingRedirect { url: String }, Connecting, SignedIn { user: model::User } }`; `pub struct Session` (entidade GPUI) com `Session::new(deps: SessionDeps, cx: &mut Context<Self>) -> Session`; `pub struct SessionDeps { pub store: Arc<dyn SecretStore>, pub settings: Settings, pub endpoints: tidal::Endpoints, pub user_agent: String }`; métodos `state(&self) -> &AuthState`, `api(&self) -> Option<Arc<TidalApi>>`, `restore(&mut self, cx)`, `sign_in_device(&mut self, cx)`, `sign_in_pkce(&mut self, cx)` (abre a URL com `cx.open_url`), `submit_redirect(&mut self, input: String, cx)`, `cancel(&mut self, cx)`, `sign_out(&mut self, cx)`. Grant guardado no cofre na chave `"tidal-grant"` como JSON `{"version":1,"grant":…}`; refresh persiste via `PersistGrant`. Cada operação incrementa uma geração; resultado com geração antiga é descartado. Após obter o grant: `session()` se faltar país, `me()`, então `SignedIn`. Cofre falhando ao salvar: segue `SignedIn` e guarda `notice` "Não foi possível guardar o login no cofre do sistema; ele vale até fechar o app". Ao restaurar: grant rejeitado (`SignInExpired`) → apaga do cofre e `SignedOut`; rede fora → `SignedOut { notice: "Sem conexão com o TIDAL" }` mantendo o grant no cofre.
  - Serviço do cofre em produção: `KeyringStore::new("tidalgpui")`. `main.rs` cria `AppDirs::for_app("com", "tidalgpui", "TidalGPUI")`, carrega `Settings`, cria a entidade `Session` e chama `restore` antes de abrir a janela; passa a entidade para o `Shell`.
- [x] **Step 1: Testes que falham** (`#[gpui_kit::test]`, `MemoryStore`, `test_server` do `tidal`, `Endpoints` apontando para ele; a ponte usa o runtime real):
  - `restore_with_valid_grant_signs_in`; `restore_without_grant_is_signed_out`; `restore_rejected_grant_signs_out_and_deletes`.
  - `pkce_redirect_signs_in_and_saves_grant` (cofre contém `"tidal-grant"`).
  - `sign_in_without_keyring_keeps_session_in_memory` (store que sempre falha → `SignedIn` com `notice`).
  - `late_sign_in_after_cancel_is_dropped` (servidor atrasa o `/token`; `cancel`; ao responder, estado continua `SignedOut`).
  - `sign_out_deletes_grant_and_calls_logout`.
- [x] **Step 2–4:** FAIL → implementar → PASS (`cargo test -p tidalgpui session`).
- [x] **Step 5: Commits** `feat(app): runtime tokio para a rede` e `feat(app): sessão TIDAL com restauração e cofre`.

### Task 12: Tela de login e conta no topo (N3, Mistral Large 4)

**Files:** Create `crates/app/src/shell/login.rs`; Modify `shell/mod.rs`, `shell/top_bar.rs`.

**Interfaces:**
- Consumes: `Entity<Session>`, `AuthState` (T11); paleta `cx.tidal()`, `with_text_style`, `icon` (F0).
- Produces: `Shell::new` recebe `Entity<Session>` e observa a entidade (`cx.observe`). Fora de `SignedIn`, a área de conteúdo mostra `LoginView` (sidebar, top bar e player bar continuam). Em `SignedIn`, o avatar do top bar mostra a foto do usuário (`Image::url(100,100)` com `img()`) ou a inicial do nome sobre `image_placeholder`, com o nome no tooltip; o menu do avatar tem "Log out" (`Session::sign_out`).
- `LoginView` segue `labs/TidalFast/src/ui/login.rs` (leia o arquivo) e o visual do F0: coluna centrada de 320, título "Log in to TidalGPUI" em `HEADING_30`; botão pílula branco "Log in" (device); botão secundário "Log in with Max (hi-res)" (PKCE). Estados: `AwaitingDevice` mostra o código grande, o endereço, "Waiting for you to approve in your browser" e "Cancel"; `AwaitingRedirect` mostra "Paste the address from your browser", um `Input` do GPUI-KIT, "Continue" e "Cancel", e "Didn't open? Open the sign-in page again"; `Connecting` mostra "Connecting to TIDAL…" com `Spinner`; `notice` aparece em `TEXT_20` acima dos botões. Sem testes de layout; um teste de comportamento: `continue_submits_pasted_address` (digitar no input e clicar Continue chama `submit_redirect` com o texto).
- [x] **Step 1:** Teste de comportamento que falha. **Step 2–4:** implementar → PASS; `scripts/check.sh` → 0; `nix build .#default -L` → 0; `timeout 20 ./result/bin/tidalgpui; echo $?` → 124.
- [x] **Step 5: Commits** `feat(app): tela de login` e `feat(app): conta no top bar com logout`.

## Saída da F1 (verificação do épico)

- `scripts/check.sh` → 0; `cargo test -p desktop-platform -- --ignored` → 0 no KDE.
- Fumaça ao vivo (o autor faz o login no navegador uma vez): login PKCE e device funcionam; nome e foto aparecem; fechar e abrir o app restaura a sessão sem login; Log out volta à tela de login e apaga o cofre.
- Conferir no app se os pesos 500/600/700 da Hanken aparecem distintos (pendência da F0).
- Roteiro macOS/Windows: cofre (Keychain, Credential Manager) e login, em `docs/testing/f1-macos-windows.md`.
