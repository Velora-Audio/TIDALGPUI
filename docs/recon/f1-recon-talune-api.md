> Origem: `/tmp/opencode/f1-recon-talune-api.md` — sessão `ses_de6e9a132ffeXOkoje0yXYPY8P` "Recriar TidalFast em GPUI-KIT com Rust" (orquestrador), escrito em 2026-11-26. Cópia integral; o original permanece em /tmp (volátil).
> Levantamento (recon) da fase F1 (conta e catálogo); alimentou o plano `../superpowers/plans/2026-11-26-f1-conta-catalogo.md`.

# Recon: `talune-api` → portability into in-process `tidalgpui-tidal`

Scope analyzed: `/home/gusmunix/Developer/Velora Audio/talune-core/crates/talune-api` (all of `src/`, 15,313 LOC total, 319 inline tests) plus only the `talune-protocol` items it imports (`/home/gusmunix/Developer/Velora Audio/talune-protocol/src/lib.rs`) and the sibling consumers that show how the crate is wired (`talune-engine-dispatch`, `talune-library`, `talune-cli`, `talune-playback`).

Crate deps (`crates/talune-api/Cargo.toml`): `anyhow, base64, dirs, rand, reqwest (workspace: 0.12, default-features=false, features=["json","rustls-tls"]), serde, serde_json, sha2, socket2, talune-protocol (path ../talune-protocol), thiserror, tokio, unicode-normalization, url, webbrowser`; optional `regex` behind feature `legacy-desktop-session`. `build.rs` only wires `TALUNE_LASTFM_API_KEY/SECRET` env reruns. No dev-dependencies; all tests are inline and use only workspace deps.

---

## 1. Module map

| file | lines | responsibility | key public API | deps (talune-protocol used) |
|---|---|---|---|---|
| `src/lib.rs` | 41 | module decls + flat re-exports | `pub use auth::{Auth, DeviceLogin, LoginCancel, LoginChallenge, LoginError, LoginEvent, LoginFlow, LoginManager, LoginState, LoginStatus, TokenSource, token_user_id}`; `catalog::{Catalog, CatalogError, CatalogSource}`; `config::Config`; `credential::{Candidates, Credential, Flow}`; `images::{ImageError, ImageService}`; `lastfm::{...}`; `manifest::{BtsManifest, PlaybackInfo}`; `quality::{from_playback_info, parse_quality, Ceiling}`; `search::{EntityKind, SearchEntry, SearchResults, Suggestion}`; `secret::SecretStore`; `store::StoredTokens`; `v1::{FavoriteError, MixSummary, PlaybackError, V1Client}`; `v2::V2Client`; `videos::{VideoError, VideoService}` | — |
| `src/config.rs` | 62 | TIDAL client config | `Config { client_id, client_secret: Option, redirect_uri, scopes, country, client_unique_key: Option }`; `Config::from_env()` (env `TIDAL_CLIENT_ID/SECRET/REDIRECT_URI/SCOPES/COUNTRY/CLIENT_UNIQUE_KEY`); consts `DEFAULT_CLIENT_ID="6BDSRdpK9hqEBTgU"` (:6), `DEFAULT_REDIRECT_URI="https://tidal.com/android/login/auth"` (:4), `DEFAULT_COUNTRY="BR"`, `DEFAULT_SCOPES="r_usr w_usr"` (:5,:7); `is_public_client()`, `masked_secret()` | none |
| `src/credential.rs` | 206 | multi-client candidate list from env JSON `TALUNE_CREDENTIALS` (:43) | `enum Flow { Pkce, Device, Session }`; `Credential { id, client_id, client_secret, flow, ceiling }`; `Candidates::resolve(&Config)`, `first/get/rotated(i)/config_for(...)` | none |
| `src/secret.rs` | 198 | secret storage trait + impls | `trait SecretStore { load/save/clear(&self, account) -> Result<Option<String>/()> }` (:7-11); `default_store()` → `KeychainStore` on macOS (shells out to `security` CLI, service "Talune", :21-71) else `FileStore` at `dirs::config_dir()/Talune/{account}.secret` chmod 0600 (:73-117); `file_store()`; `#[cfg(test)] memory::MemoryStore` | none |
| `src/store.rs` | 319 | token persistence (vault + legacy file migration) | `StoredTokens { access_token, refresh_token: Option, expires_at, token_type, scope, client_id }` + `is_expired()` (60s skew, :27-29); `now_secs()`; `token_path()` → `~/.config/Talune/tokens.json`; `load/save/clear_tokens_with(store)` + deprecated `load_tokens()` etc.; `TokenResponse` (OAuth token JSON, :179-186). `VaultTokens` **never persists `access_token` when a refresh token exists** (:66-81); legacy `tokens.json` migrated into vault then deleted (:100-142) | none |
| `src/auth.rs` | 1083 | core `Auth`: OAuth flows, token refresh, session lifecycle | `trait TokenSource { access_token(); refresh() -> Future<Result<String>> }` (:46-49); `struct Auth { http, config, store: Arc<dyn SecretStore>, session: Arc<RwLock<Option<StoredTokens>>>, refresh_lock: tokio Mutex, endpoints, token_path, polling, session_lost }`; `Auth::new(Config, Arc<dyn SecretStore>)` (:99); `login()` PKCE+loopback (:209-352); `login_external(redirect)` (:391); `login_device()` (:405); `refresh(&StoredTokens)` (:439); `client_credentials()` (:495); `logout(&StoredTokens)` (:501, POST `{api}/logout`); `valid_tokens()` (:533-570); `end_session()` (:410); `on_session_lost(handler)` (:140); `token_user_id(&str) -> Option<String>` (JWT `uid` decode, :591-599). URL consts :24-28 | none directly |
| `src/auth/device.rs` | 325 | OAuth device-code flow | `Auth::start_device_login() -> Result<DeviceLogin, LoginError>` (:162, POST `device_authorization`); `DeviceLogin::{challenge(), complete(&LoginCancel), poll()}` (:205-243); `enum LoginFlow { Device, External }` + `as_str/parse` (:47-68); `struct LoginChallenge { login_id, flow, user_code, verification_uri, verification_uri_complete, expires_in, interval }` (:70-79); `enum LoginError { Expired, Denied, Cancelled, Network(String), Internal(String) }` + `reason()` (:81-105); `struct LoginCancel` (watch channel, :107-137); poll classification `authorization_pending/slow_down/expired_token/access_denied`, transient = 429/5xx (:262-294) | none |
| `src/auth/external.rs` | 257 | PKCE "external" flow (paste redirect URL) | `Auth::start_external_login(redirect) -> Result<ExternalLogin, LoginError>` (:36); `ExternalLogin::{challenge(), deadline(), finish(callback_url)}` (:81-103); callback parsing/state check (:111-147) | none |
| `src/auth/manager.rs` | 304 | async login state machine + broadcast events (engine-facing) | `LoginManager::new(Auth)` (:57); `state() -> LoginState`, `status() -> LoginStatus`, `subscribe() -> broadcast::Receiver<LoginEvent>` (:77-101); `login(LoginFlow) -> Result<LoginChallenge, LoginError>` (:103); `complete_external(login_id, callback_url)` (:114); `cancel_login()` (:149); `logout()` (:161); `enum LoginEvent { Pending{login_id}, LoggedIn, LoggedOut, Failed{login_id,error} }` (:24-30); spawns device polling as tokio task (:217) | none |
| `src/auth/test_support.rs` | 232 | `#[cfg(test)]` in-process TCP `TestServer` + `Fixture` | — | none |
| `src/auth/device_tests.rs` / `external_tests.rs` / `manager_tests.rs` | 273 / 243 / 562 | tests: 18 / 12 / 25 | — | — |
| `src/v1.rs` | 1411 | v1 REST client (api.tidal.com/v1 + openapi trackManifests) + favorites | `V1Client::new(token, country)`, `with_base_url(...)` (validated, :226), `with_token_source(Arc<dyn TokenSource>)`, `with_openapi_base_url(...)`; `session_user_id()` (:274); endpoints: `search_tracks/search_all/autocomplete`, `favorite_tracks/albums/artists/playlists(user,limit,offset)`, `album_tracks`, `artist_top_tracks`, `playlist_tracks`, `track_radio`, `mixes`, `mix_tracks`, `lyrics(id)`, `track(id)`, `album(id)`, `playback_info(id, quality) -> Result<PlaybackInfo, PlaybackError>`, `track_manifests(id, formats)`, `add_favorite/remove_favorite(user, item_type, id)`; `enum PlaybackError { Preview, TierTooLow, NotEntitled, GeoBlocked, Unavailable, CredentialRevoked, RateLimited(Option<u64>), DrmUnavailable, Encrypted, Other(anyhow) }` + `reason() -> DenialReason` + `from_response(status, body)` (:17-72); `enum FavoriteError` (:81-136); `struct MixSummary` (:74-79); private `get_json` with 429/401 retry loop (:658-690) | `pub use talune_protocol::payloads::DenialReason` (:15); `talune_protocol::item_types::{PLAYLIST,TRACK,ALBUM,ARTIST,VIDEO}` (:700,738,868-871) |
| `src/v2.rs` | 320 | openapi.tidal.com/v2 JSON:API client + manifest DTOs | `V2Client::new(token, country)`; `search(query)` (`searchResults`), `user(id)`, `track(id)` (include albums,artists), `album_provider(id) -> Option<String>`, `manifest(id) -> ManifestDocument` (`trackManifests/{id}`); `ManifestDocument/ManifestData/ManifestAttributes/DrmData` (:17-48) with `into_playback_info()` (:50-94); `tier_for_formats(&[String]) -> String` (:96-108); private `get_json` — **no 429/401 retry here** (:198-216) | uses local `PlaybackError/PlaybackInfo` only |
| `src/catalog.rs` | 5426 (~3,220 impl + ~2,206 tests) | high-level catalog facade: pages/home/for_you/staff_picks/explore/mix/artist/album/playlist/video/credits/feed + cursor pagination + v1/v2 page normalization + image-id extraction + guest fallback | `Catalog::new(Auth)`, `with_source(CatalogSource)`; `home(&CatalogHomeParams)`, `artist/album/playlist/video(&CatalogDetailParams)`, `more(&CatalogMoreParams)`, `album_credits(&CatalogCreditsParams) -> AlbumCredits`, `explore(&CatalogExploreParams)`, `mixes(&SaveLaterListParams)`, `feed(&CollectionFeedParams) -> CollectionFeedResult` — all `Result<CatalogPage, CatalogError>`, each wrapped in `tokio::time::timeout(CALL_TIMEOUT=8s)`; `enum CatalogSource { Auto, Legacy, OpenApi }` (:58-74); `enum CatalogError { Unauthorized, NotFound, RateLimited(Option<u64>), InvalidRequest(&'static str), Internal(&'static str) }` with `code/retryable/retry_after_seconds/message` (:76-136); `token()` user-then-guest(client_credentials) (:441-476); `guest_available()` = client_secret present (:242); pub helpers `catalog_quality_tier`, `track_detail(&Value) -> Option<TrackDetail>`, `track_qualities`, `playlist_owner` (:1726, 1784, 1795, 1701); private `get_json/get_json_at` (:1416-1476) | `talune_protocol::payloads::{AlbumCredits, AlbumReview, CatalogCreditsParams, CatalogDetailParams, CatalogExploreParams, CatalogHomeParams, CatalogItem, CatalogMoreParams, CatalogPage, CatalogSection, CollectionFeedEntry, CollectionFeedParams, CollectionFeedResult, CreditContributor, CreditRole, ImageTemplate, Quality, SaveLaterListParams, TrackArtist, TrackCredits, TrackDetail}` (:10-15); consts `audiences, catalog_feeds, catalog_limits, item_types, quality_tiers, section_kinds, section_layouts` (:16-19); tests also use `image_limits::is_ticket` |
| `src/search.rs` | 786 | search result normalization + local ranking/correction | `enum EntityKind { Track, Album, Artist, Playlist }` + `label()`; `struct SearchEntry { kind, id, title, subtitle, popularity, image_id?, duration_ms?, quality?, explicit?, artist_id?, album_id? }` + `score(query)`; `struct SearchResults { tracks, albums, artists, playlists, top, total_*, images }` with `from_value`, `from_entries`, `retain_types`, `correction(query)` (Levenshtein ≤0.35); `struct Suggestion` + `from_value` | `payloads::ImageTemplate` (:112, 328-333); `search_types::{TRACKS,ALBUMS,ARTISTS,PLAYLISTS}` (:150-162) |
| `src/quality.rs` | 110 | quality ceiling bookkeeping | `struct Ceiling { declared, measured }` with `effective/clamp/observe/is_downgrade` (:3-54); `parse_quality(&str)`, `from_playback_info(Option<&str>)` | `payloads::Quality` (:1) |
| `src/manifest.rs` + `src/manifest_tests.rs` | 108 + 151 | playback manifest DTOs (local) | `PlaybackInfo { track_id?, audio_quality?, audio_mode?, manifest_mime_type?, manifest?(b64), license_url?, drm_data?, streaming_session_id?, asset_presentation? }` + `manifest_bytes/bts/is_dash/drm_protected/ensure_clear` (:10-65); `BtsManifest { mime_type?, codecs?, encryption_key?, encryption_type?, key_id?, urls }` + `encrypted/ensure_clear` (:71-108) | none (uses local PlaybackError) |
| `src/images.rs` | 1028 | image fetching + disk cache + ticket indirection | `enum ImageError { InvalidRequest, TicketExpired, NotFound, Rejected, RateLimited(Option<u64>), Upstream, Invalid }` with code/retryable/message (:32-81); `trait ImageFetcher { fetch(&self, url) -> FetchFuture }` (:91-93); `HttpImageFetcher` (https_only, redirect limited 5, browser UA, :95-107); `download_bytes(http, url, &DownloadPolicy)` (:118-174); `ImageCache` (dir, budget, LRU evict, sha256 names, :257-423); `ImageService::new(cache_dir)`, `with_parts(fetcher, tickets, cache)`, `get(&ImageGetParams) -> Result<ImageGetResult, ImageError>` (:462-499: ticket resolve OR template-id ladder from 1280 down, cache read/store) | `image_limits` (SIZES/MAX_SIZE/MAX_BYTES/is_ticket/is_template_id), `payloads::{ImageGetParams, ImageGetResult}` (:11-12) |
| `src/image_ticket.rs` | 308 | in-memory opaque ticket → signed-URL registry | `TicketRegistry::new(ttl, capacity)`, `issue/issue_at/resolve/resolve_at/len` (:84-152), `global()` OnceLock (:164-169), `ticket_for(url)`, `allowed_source_url(raw)` — https only, host allowlist `resources/images/image/sp-image.tidal.com` or `*.tidal.com`, no userinfo/port/fragment (:11-40); `TICKET_TTL=30min`, `MAX_TICKETS=512` (:8-9) | `image_limits::{TICKET_PREFIX, TICKET_HEX_LEN, is_ticket}` (:6, 155, 221) |
| `src/videos.rs` | 473 | video clip fetching + cache | `VideoService::new(cache_dir)`, `with_parts`, `cache_at(dir, budget)`, `get(&VideoGetParams) -> Result<VideoGetResult, VideoError>` — always `MAX_SIZE` (1280), URL `https://resources.tidal.com/videos/{id}/{size}x{size}.mp4` (:119-152); `is_allowed_video_url` (:25-38); `VIDEO_CACHE_BUDGET_BYTES = 50 GiB` (:13), `VIDEO_CACHE_DIR="video"` (:14); `pub type VideoError = ImageError` (:23) | `payloads::{VideoGetParams, VideoGetResult, ImageGetResult}`, `video_limits` (:5-6, 155) |
| `src/cover_cache.rs` | 170 | combined image+video cache stats/prune | `split_budget(max) -> (1/3 images, 2/3 videos)` (:16-19); `stats/prune/clear(images, videos, max)`; `CoverCacheUsage` | `image_limits::MAX_BYTES` in tests only (:92) |
| `src/lastfm.rs` | 787 | Last.fm scrobbling client (hand-rolled MD5) | `LastFmClient::new(key, secret)`, `from_env()` (`option_env!` + runtime `TALUNE_LASTFM_API_KEY/SECRET`, :207-229), `with_transport(Arc<dyn LastFmTransport>)`; `token()`, `session(token) -> LastFmSession`, `now_playing(session, &ScrobbleTrack)`, `scrobble(...)`, `scrobble_batch` (≤50, :315-329), `authorization_url(token)`, `signature(params)` (MD5, :248-258); `trait LastFmTransport`, `HttpLastFmTransport` (POST `https://ws.audioscrobbler.com/2.0/`, https_only, no redirect, :67-118); `trait BrowserOpener`, `SystemBrowser` (webbrowser crate); `LastFmSession { key, username }` persisted via `SecretStore` under account `"lastfm.session"` (:167-189); `should_scrobble(duration_ms, position_ms)` (≥30s and ≥ half or 240s cap, :382-384) | none |
| `src/desktop_session.rs` | 130 | **feature `legacy-desktop-session` only**: scrapes official TIDAL desktop IndexedDB leveldb files for JWTs (`at=INTERNAL|PARTNER`) | `find_desktop_token() -> Result<StoredTokens>` (:12-52), `locate_indexeddb()` (:90-130, macOS + config/data dirs) | none (uses `regex`) |

---

## 2. Auth

**Flows** (all in `src/auth.rs` + `src/auth/`):
- **PKCE with loopback redirect** — `Auth::login()` (auth.rs:209-352): builds S256 challenge, binds a raw `socket2` TCP listener on the loopback addr derived from `config.redirect_uri` (must be http loopback, :601-615), opens browser via `webbrowser`, parses the callback manually (state checked twice, :308-347), exchanges code at `https://auth.tidal.com/v1/oauth2/token` with `code_verifier` (:354-375). CLI-oriented (prints URL to stdout, :251-253).
- **PKCE "external" (paste-URL)** — `start_external_login(redirect)` (external.rs:36-79) + `ExternalLogin::finish(callback_url)` (:90-103); `Auth::login_external` wraps it with stdin paste (:391-403).
- **Device code** — `start_device_login()` (device.rs:162-202) POSTs `https://auth.tidal.com/v1/oauth2/device_authorization` (`grant_type` const `urn:ietf:params:oauth:grant-type:device_code`, auth.rs:28); `DeviceLogin::poll` loops with interval (min 1s) + slow_down +5s, cancel watch, deadline; classifies `authorization_pending/slow_down/expired_token/access_denied` and transient 429/5xx (device.rs:220-294). `Auth::login_device()` = start + complete (:405-408).
- **Refresh** — `refresh(&StoredTokens)` (:439-493): single-flight via `tokio::sync::Mutex` (:91, :440); skips if in-memory session is fresh and newer (:445-453); **fails closed** (clears store + emits `session_lost`) when no refresh token, when `client_id` differs from config, or when token endpoint answers 400/401 `invalid_grant` (:61-63, :454-461, :473-488); preserves old refresh token if response omits one (:489-491). `valid_tokens()` (:533-570) is the main entry: memory → store → refresh.
- **Client credentials** — `client_credentials()` (:495-499), used by `Catalog` for guest browsing (catalog.rs:462-476) — only when `client_secret` is set (`guest_available`, catalog.rs:242-244).
- **Logout** — POST `{api_base}/logout` with Bearer, then clear vault+memory (:501-514); `end_session()` (:410-420).

**Client id/secret**: hard-coded public default `DEFAULT_CLIENT_ID = "6BDSRdpK9hqEBTgU"` (config.rs:6 — the TIDAL desktop/Android public client), `DEFAULT_REDIRECT_URI = "https://tidal.com/android/login/auth"` (:4), scopes `"r_usr w_usr"`, country `"BR"`. Overridable via env `TIDAL_CLIENT_ID`, `TIDAL_CLIENT_SECRET`, `TIDAL_REDIRECT_URI`, `TIDAL_SCOPES`, `TIDAL_COUNTRY`, `TIDAL_CLIENT_UNIQUE_KEY` (`Config::from_env`, config.rs:20-42). Multi-client rotation via env JSON `TALUNE_CREDENTIALS` (`Candidates`, credential.rs:43-91). With no secret, token requests send `client_id` in the form; with secret, HTTP Basic auth (auth.rs:379-386, device.rs:168-170, 252-255).

**Token storage**: `SecretStore` trait (secret.rs:7-11); `default_store()` = macOS Keychain via `security` CLI (service "Talune") or `FileStore` at `$XDG_CONFIG_HOME/Talune/{account}.secret` with unix 0600 (secret.rs:13-19, 73-117). Account key `"tokens"` (store.rs:44). `VaultTokens` deliberately drops the access token from disk whenever a refresh token exists (store.rs:66-81) — tests assert the raw stored JSON never contains the access token (auth.rs:864-866, 913-915). Legacy `~/.config/Talune/tokens.json` is migrated into the vault and removed (store.rs:100-161). Last.fm session stored under account `"lastfm.session"` (lastfm.rs:17, 174-188).

**Error handling**: `Auth` methods return `anyhow::Result`; `TokenEndpointError { status, body }` (auth.rs:53-58) is downcast to detect `invalid_grant`; `LoginError` enum with `reason()` strings (device.rs:81-105) for the interactive flows; `LoginManager` surfaces `LoginEvent::Failed{login_id, error}` via `broadcast` channel (manager.rs:24-30, 255-257). Errors are scrubbed of tokens/URLs (`error.without_url()`, tests assert no "http"/"token" in messages, e.g. v1.rs:1044-1045, images.rs:999-1013).

Key signatures:
```rust
pub trait TokenSource: Send + Sync {
    fn access_token(&self) -> String;
    fn refresh(&self) -> Pin<Box<dyn Future<Output = Result<String>> + Send + '_>>;
}                                                        // auth.rs:46-49
pub struct Auth { /* http, config, store, session, refresh_lock, endpoints, token_path, polling, session_lost */ }
impl Auth {
    pub fn new(config: Config, store: Arc<dyn SecretStore>) -> Self;            // auth.rs:99
    pub async fn login(&self) -> Result<StoredTokens>;                          // :209 PKCE loopback
    pub async fn login_external(&self, redirect: &str) -> Result<StoredTokens>; // :391
    pub async fn login_device(&self) -> Result<StoredTokens>;                   // :405
    pub async fn refresh(&self, tokens: &StoredTokens) -> Result<StoredTokens>;// :439
    pub async fn client_credentials(&self) -> Result<StoredTokens>;             // :495
    pub async fn valid_tokens(&self) -> Result<StoredTokens>;                  // :533
    pub async fn logout(&self, tokens: &StoredTokens) -> Result<()>;           // :501
    pub async fn end_session(&self) -> Result<()>;                              // :410
    pub fn on_session_lost(&self, handler: Arc<dyn Fn() + Send + Sync>);        // :140
}
pub trait SecretStore: Send + Sync {
    fn load(&self, account: &str) -> Result<Option<String>>;
    fn save(&self, account: &str, value: &str) -> Result<()>;
    fn clear(&self, account: &str) -> Result<()>;
}                                                        // secret.rs:7-11
pub struct StoredTokens { pub access_token: String, pub refresh_token: Option<String>,
    pub expires_at: u64, pub token_type: String, pub scope: Option<String>, pub client_id: String } // store.rs:8-16
```

---

## 3. HTTP layer

- **reqwest** 0.12, `default-features = false, features = ["json", "rustls-tls"]` (workspace Cargo.toml:26). Each struct builds its own client (no shared pool):
  - `Auth`: timeout 30s, connect 10s (auth.rs:100-104)
  - `V1Client`: timeout 30s, connect 10s (v1.rs:236-240); `V2Client`: same (v2.rs:112-116)
  - `Catalog`: client timeout 8s + connect 5s, plus per-request `.timeout(REQUEST_TIMEOUT=8s)` (catalog.rs:208-212, 1448)
  - images/videos: `build_http_client` — `https_only(true)`, redirect limited(5), browser UA string, connect 10s, total 20s images / 30s videos (images.rs:95-107, videos.rs:15)
  - Last.fm: `https_only(true)`, redirect none, connect 10s, total 20s (lastfm.rs:72-82)
- **Base URLs**: `https://api.tidal.com/v1` (auth.rs:26, v1.rs:10, catalog.rs:21); `https://openapi.tidal.com/v2` (v1.rs:11, v2.rs:8, catalog.rs:22 — `V1Client` derives `base_v2` by stripping `/v1`, v1.rs:242-245); auth endpoints `https://login.tidal.com/authorize`, `https://auth.tidal.com/v1/oauth2/token`, `.../device_authorization` (auth.rs:24-27); images `https://resources.tidal.com/images/{id}/{size}x{size}.jpg` (catalog.rs:23, images.rs:20); videos `https://resources.tidal.com/videos/{id}/{size}x{size}.mp4` (videos.rs:18); Last.fm `https://ws.audioscrobbler.com/2.0/` (lastfm.rs:15). Test-only overrides: `V1Client::with_base_url` / `with_openapi_base_url` go through `normalize_base` which enforces https (or loopback http) and rejects userinfo/query/fragment (v1.rs:193-219); `Auth::with_endpoints` `#[cfg(test)]` (auth.rs:118-134).
- **Headers**: `Authorization: Bearer <token>` on every API call; `Accept: application/json` for v1, `application/vnd.api+json` for openapi (v1.rs:622, catalog.rs:1439-1443); `x-tidal-client-version: 2026.10.31` on JSON:API calls (catalog.rs:40, 1452-1456); `User-Agent: "Talune/0.1 (Windows)"` for API (v1.rs:669, 833; v2.rs:206; catalog.rs:1451) and `"Talune/0.1"` for playbackinfo (v1.rs:558, 623); browser UA for image/video downloads (images.rs:95-96).
- **Country/locale**: `countryCode` query param on every v1/v2 call (country from `Config.country`, default BR, overridable per-request in catalog params); `locale` default `pt-BR` (catalog.rs:28); `deviceType` BROWSER or DESKTOP (catalog.rs:33, 1353).
- **Rate limiting / retries**: 429 → sleep `Retry-After` (capped: 10s in v1.rs:13, 30s in catalog.rs:37 and images.rs:19), max 3 attempts (`MAX_PLAYBACK_ATTEMPTS`, v1.rs:12) in `get_json`, `playback_info`, `track_manifests`, `send_favorite_request` (v1.rs:568-575, 633-640, 676-680, 844-848). 401 → call `TokenSource::refresh()` once and retry (v1.rs:576-579, 681-684, 849-852); refresh failure returns the original error without leaking tokens (v1.rs:1283-1297 tests). **`V2Client::get_json` and `Catalog::get_json_at` have NO 429/401 retry** (v2.rs:198-216, catalog.rs:1457-1476).
- **Proxy**: no explicit proxy configuration anywhere (grep for proxy = 0 hits); reqwest's default env-var system-proxy behavior is not disabled.

---

## 4. Catalog coverage (function → endpoint)

`V1Client` (base `https://api.tidal.com/v1`, v1.rs):
| fn | endpoint |
|---|---|
| `search_tracks(query, limit)` :304 | GET `search/tracks` |
| `search_all(query, limit)` :316 | GET `search` (types=tracks,albums,artists,playlists) |
| `autocomplete(query, limit)` :331 | GET `search/autocomplete` |
| `favorite_tracks/albums/artists/playlists(user, limit, offset)` :345-395 | GET `users/{user}/favorites/{tracks,albums,artists,playlists}` |
| `album_tracks(id, limit, offset)` :397 | GET `albums/{id}/tracks` |
| `artist_top_tracks(id, ...)` :409 | GET `artists/{id}/toptracks` |
| `playlist_tracks(uuid, ...)` :421 | GET `playlists/{uuid}/tracks` |
| `track_radio(id, limit)` :433 | GET `tracks/{id}/radio` |
| `mixes()` :446 | GET `pages/my_collection_my_mixes` (deviceType=BROWSER) |
| `mix_tracks(mix_id)` :483 | GET `pages/mix?mixId=` |
| `lyrics(id)` :514 | GET `tracks/{id}/lyrics` |
| `track(id)` :522 / `album(id)` :530 | GET `tracks/{id}` / `albums/{id}` |
| `playback_info(id, quality)` :538 | GET `tracks/{id}/playbackinfopostpaywall` (audioquality, playbackmode=STREAM, assetpresentation=FULL) |
| `track_manifests(id, formats)` :602 | GET openapi `trackManifests/{id}` (manifestType=MPEG_DASH, uriScheme=DATA, usage=PLAYBACK, formats=…) |
| `add_favorite(user, item_type, id)` :694 | POST `users/{user}/favorites/{segment}` form `trackId/albumId/...` (plural fallback); playlists: PUT v2 `favorites/mixes/add?mixIds=` (30-hex mix ids) or PUT v2 `my-collection/playlists/folders/add-favorites?folderId=root&uuids=` |
| `remove_favorite(...)` :732 | DELETE `users/{user}/favorites/{segment}/{id}`; playlists: PUT v2 `favorites/mixes/remove` or `.../folders/remove?trns=trn:playlist:{id}` |

`V2Client` (base `https://openapi.tidal.com/v2`, v2.rs): `search` → GET `searchResults` :124; `user` → `users/{id}` :138; `track` → `tracks/{id}?include=albums,artists` :146; `album_provider` → `albums/{id}?include=providers` :157; `manifest` → `trackManifests/{id}` (uriScheme=HTTPS) :181.

`Catalog` (catalog.rs; v1 base + openapi base, JSON:API where noted):
| fn | endpoints |
|---|---|
| `home(&CatalogHomeParams)` :261 | `pages/for_you` (BROWSER/DESKTOP, 3s timeout) else `pages/home`; fallback openapi `dynamicPages?filter[pageType]=HOME_FREE/HOME_STATIC&include=modules`; editorial feed → `pages/staff_picks`; uploads feed → unsupported error :484-486 |
| `explore(&CatalogExploreParams)` :347 | `pages/explore` + up to 2 `pages/explore_*` links from PAGE_LINKS modules (:1192-1200) |
| `artist(&CatalogDetailParams)` :278 | `artists/{id}`, `artists/{id}/toptracks`, `artists/{id}/albums?filter=ALBUMS/EPSANDSINGLES/COMPILATIONS`, `artists/{id}/videos`, openapi `artists/{id}/relationships/similarArtists` (cursor-paged, ≤50) |
| `album(&CatalogDetailParams)` :294 | `albums/{id}`, `albums/{id}/tracks` |
| `playlist(&CatalogDetailParams)` :310 | `playlists/{id}`, `playlists/{id}/tracks`; 30-hex mix ids → `pages/mix?mixId=` (:860-902) |
| `more(&CatalogMoreParams)` :326 | cursor (base64url JSON, `v:1`, :183-204) → `pages/data/...` (path allowlisted :1045, 1525-1529) or detail album/playlist/artist-discography (:1000-1033) |
| `album_credits(&CatalogCreditsParams)` :337 | `albums/{id}/review`, `albums/{id}/credits`, paged `albums/{id}/items/credits?limit=100&offset=` (≤1000 tracks) (:1125-1180) |
| `video(&CatalogDetailParams)` :362 | `videos/{id}`, openapi `videos/{id}/relationships/suggestedVideos`, fallback `artists/{artist_id}/videos` (:1211-1294) |
| `mixes(&SaveLaterListParams)` :378 | `pages/my_collection_my_mixes` or cursor `more_inner` |
| `feed(&CollectionFeedParams)` :405 | openapi `feed/activities` (deviceType=BROWSER) |

Images (`images.rs`): template ladder `resources.tidal.com/images/{id}/{size}x{size}.jpg` from 1280 down (`fetch_template`, :508-525; requested `size` is only validated, not used for fetching — always fetches max and caches, tests :697-729); signed `images.tidal.com` URLs only via in-memory tickets (`image_ticket.rs`). Videos (`videos.rs`): single `resources.tidal.com/videos/{id}/1280x1280.mp4` (:119-152).

Not present: track-level credits endpoint (only album credits), user profile beyond `V2Client::user`, recommendations/radio beyond `tracks/{id}/radio` + mixes, any lyrics parsing (raw `Value` from `tracks/{id}/lyrics`), no `pages/data/` arbitrary paths outside cursor validation.

---

## 5. Models

- **Shared wire/domain model lives in `talune-protocol`** (`talune-protocol/src/lib.rs`), all plain serde structs with `#[serde(default, skip_serializing_if = "Option::is_none")]` on optionals: `payloads::CatalogItem` (:1132-1217, `#[serde(rename="type")] item_type`), `CatalogSection` (:1625-1681), `CatalogPage` (:1713-1756), `ImageTemplate` (:1683-1711), `Quality` (string-backed enum via `from/into String`, :882-980), `DenialReason` (:982-1033), params/results `CatalogHomeParams` (:1758), `CatalogExploreParams` (:1772), `CatalogDetailParams` (:1807), `CatalogMoreParams` (:1818), `CatalogCreditsParams` (:1825), `AlbumReview/CreditContributor/CreditRole/TrackCredits/AlbumCredits` (:1830-1861), `TrackDetail/TrackArtist` (:1907-1936), `CollectionFeed*` (:1513-1526), `SaveLaterListParams` (:1483), `ImageGetParams/Result`, `VideoGetParams/Result` (:1542-1570); const modules `item_types` (:808), `audiences` (:859), `section_kinds` (:830), `section_layouts` (:852), `catalog_feeds` (:676), `catalog_limits` (:569), `quality_tiers` (:534), `search_types` (:750), `image_limits` (:577-606 incl. `is_ticket`/`is_template_id`), `video_limits` (:608-620). There is also a wire framing layer (`Message/Request/Response/Event/Hello`, `PROTOCOL_MAJOR/MINOR`, `MAX_FRAME_BYTES`, :5-269) that talune-api does **not** use.
- **Local to talune-api**: `PlaybackInfo`/`BtsManifest` (manifest.rs, camelCase serde), `ManifestDocument/ManifestData/ManifestAttributes/DrmData` (v2.rs, camelCase), `SearchEntry/SearchResults/Suggestion/EntityKind` (search.rs), `MixSummary`, `StoredTokens/TokenResponse/VaultTokens`, `Cursor` (catalog.rs:183-204, versioned `v: u8` — protocol-flavored but self-contained), all the error enums (`PlaybackError`, `FavoriteError`, `CatalogError`, `ImageError`, `LoginError`, `LastFmError`), `Config/Credential/Candidates`.
- **Raw API DTOs**: none typed — every v1/v2 response except manifests is parsed as `serde_json::Value` and mapped by hand-written fns in catalog.rs/search.rs (`item_from_v1`, `map_items`, `track_detail`, `normalize_v1_page`, `normalize_v2_page`, `activity_feed`, `credit_roles`, …). Serde style: default snake_case field names; `#[serde(rename_all = "camelCase")]` where the API is camelCase (manifest.rs:9, v2.rs:29, device.rs:33); `Option` fields skipped when `None`.

---

## 6. Tests

- **319 inline tests** (`#[test]`/`#[tokio::test]`), zero dev-dependencies, no fixture files, no network access:
  - raw TCP mock HTTP servers built in-test: `auth.rs:812-838` (`server(body)`), `v1.rs:894-913` (`server(responses)`) and `v1.rs:1077-1099` (`recording_server` capturing requests), `auth/test_support.rs:37-118` (`TestServer` with scripted `/device`+`/token` replies and request recording).
  - trait fakes: `MemoryStore` (secret.rs:119-182), `Scripted`/`Ladder` `ImageFetcher` (images.rs:563-646), `FakeTransport` `LastFmTransport` (lastfm.rs:478-525), `MockTokenSource`/`FailingTokenSource`/`LiveTokenSource` (v1.rs:1113-1313), `Auth::with_endpoints/with_token_path/with_polling` `#[cfg(test)]` hooks (auth.rs:118-134).
  - temp-dir scratch with Drop cleanup for cache tests (images.rs:543-561, cover_cache.rs:79-105, auth.rs:655-678).
  - heavy security assertions: stored vault never contains access token (auth.rs:864-866), error strings never contain tokens/URLs/hosts (v1.rs:1044-1045, 1191-1193, 1260-1263, images.rs:999-1013), signed mix URLs never serialized into items (catalog.rs:3871-3900), allowlist rejections (image_ticket.rs:182-209, catalog.rs:3887-3900).
- Run with `cargo test -p talune-api` inside `/home/gusmunix/Developer/Velora Audio/talune-core` (rust-toolchain.toml present at workspace root).

---

## 7. Coupling to remove for the `tidalgpui-tidal` port

1. **`talune-protocol` dependency** — the only external crate coupling. Used for: domain types listed in §5 (`payloads::*`), const string modules, and `image_limits`/`video_limits` validators. Port = copy those type/const definitions into a local `model`/`limits` module inside `tidalgpui-tidal` (they are pure data + tiny fns; the wire `Message` layer can be dropped entirely). Touch points: v1.rs:15,700,738,868-871; search.rs:112,150-162,328-333; quality.rs:1; images.rs:11-12; image_ticket.rs:6; videos.rs:5-6,155; cover_cache.rs:92 (test); catalog.rs:10-19 (+ test-only `image_limits::is_ticket` at 3849, 3923, 3990, 4223, 4266, 4283, 5096). `PlaybackError::reason()` returns protocol `DenialReason` — replace with a local enum.
2. **Engine-dispatch / IPC-facing surface**: `LoginManager` + `LoginEvent` broadcast + `TokenSource` trait exist to feed `talune-engine-dispatch/src/auth.rs` (maps them to protocol methods `auth.login/complete/logout/status`, `auth.changed` events). In-process port: keep `Auth` + device/external flows; `LoginManager` can be kept or replaced by a simple `tokio::sync::watch` state + callback; `TokenSource` can become an `Arc<dyn Fn() -> ...>` or just call `Auth::valid_tokens()` directly.
3. **Feature-gated `desktop_session.rs`** (`legacy-desktop-session`, `regex` dep) — scrapes official TIDAL desktop IndexedDB; drop entirely for the new crate.
4. **CLI-isms in `Auth::login()`** — stdout prints + `webbrowser::open` + manual loopback HTTP server (auth.rs:251-341). For a desktop GUI prefer device flow (`LoginManager::login(LoginFlow::Device)`) or external flow with an embedded webview; keep the loopback listener only if needed.
5. **Platform/branding**: macOS-only Keychain via shelling out to `security` (secret.rs:21-71) — for a cross-platform desktop app swap in the `keyring` crate behind the same `SecretStore` trait; hard-coded `"Talune/0.1 (Windows)"` UA strings (v1.rs:669,833, v2.rs:206, catalog.rs:1451) and Portuguese user-facing error strings throughout; hard-coded TIDAL client id `6BDSRdpK9hqEBTgU` + redirect `https://tidal.com/android/login/auth` (config.rs:4-6) — make configurable/embedded per-app.
6. **No sqlite, no IPC, no Windows-only code in this crate** (grep confirms: sqlite/rusqlite/cfg(windows) = 0 hits). sqlite lives in sibling `talune-library`, not here.
7. **Workspace inheritance**: `version/edition/license.workspace = true` and all deps from `[workspace.dependencies]` — the port must inline its own Cargo.toml deps (anyhow, base64, dirs, rand, reqwest 0.12 rustls, serde, serde_json, sha2, socket2, thiserror, tokio, unicode-normalization, url, webbrowser; drop `regex` unless keeping desktop_session).
8. Cursor format (`Cursor { v: 1, ... }`, base64url, 2048 cap, `pages/data/` prefix allowlist, catalog.rs:1506-1539) is self-contained versioning, not protocol — can keep as-is or simplify.

---

## 8. Quality assessment

**Solid**
- Auth lifecycle is genuinely careful: single-flight refresh, fail-closed on `invalid_grant`/wrong `client_id`/expired-without-refresh, access token never persisted when refreshable, session-lost callback, logout revokes remotely + clears vault (auth.rs:439-570, store.rs:66-93; tests auth.rs:706-1053, manager_tests.rs).
- Defensive URL/path handling everywhere: loopback-only redirect enforcement (auth.rs:601-615), user-segment sanitization against path injection (v1.rs:138-151; test v1.rs:1342-1375), base-URL validation (v1.rs:193-219), image host allowlist + ticket indirection so signed URLs never leave the process (image_ticket.rs:18-40; catalog.rs:3871-3900 tests), cursor validation (catalog.rs:1513-1539).
- Uniform 429 (Retry-After capped, ≤3 attempts) + one-shot 401→refresh→retry in `V1Client`; DRM is refused outright (`ensure_clear`, `DrmUnavailable`/`Encrypted`, no OLD_AES path — manifest.rs:58-64, 101-107, v1.rs:1050-1075 tests).
- 319 tests with in-process mock servers/fakes; error messages asserted free of tokens/URLs.
- Last.fm client is self-contained (own MD5, verified against RFC vectors, lastfm.rs:538-547) with signature and secret-never-sent tests (:549-578).

**Weak / incomplete**
- Most endpoints return `serde_json::Value` — no typed DTOs; parsing logic is a 5.4k-line `catalog.rs` monolith (≈40% of it tests). Maintenance and porting cost is high.
- `V2Client::get_json` and `Catalog::get_json_at` lack the 429/401 retry/refresh logic that `V1Client` has (v2.rs:198-216, catalog.rs:1457-1476) — inconsistent resilience.
- Guest browsing requires a `client_secret` (`guest_available`, catalog.rs:242-244); "uploads" feed unsupported (catalog.rs:484-486); image `size` param validated but ignored (fetches 1280 always, images.rs:508-525); `VIDEO_CACHE_BUDGET_BYTES = 50 GiB` (videos.rs:13) looks like a typo-scale default.
- `Auth::login()` is interactive-CLI-shaped (stdout + loopback socket + webbrowser, auth.rs:251-341); each client struct builds its own reqwest client (no shared pool); no proxy configuration; macOS keychain via `security` subprocess is fragile off-macOS.
- `desktop_session.rs` (feature-gated) reads another app's IndexedDB files with a regex — fragile and ethically grey; exclude from port.
- Portuguese-only error strings and `Talune` branding hard-coded; `CLIENT_VERSION "2026.10.31"` hard-coded (catalog.rs:40).

**Porting verdict**: everything except `desktop_session` is portable. Core work = (a) inline the ~20 protocol payload types + const modules as a local model module, (b) drop `LoginManager`'s broadcast in favor of in-process state/callbacks (or keep it — it is self-contained), (c) rebrand UA/strings and make client id/redirect configurable, (d) optionally give `V2Client`/`Catalog` the same 429/401 handling as `V1Client`, (e) replace macOS-`security` store with `keyring` behind the unchanged `SecretStore` trait.
