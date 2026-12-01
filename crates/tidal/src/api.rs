//! O pipeline que toda chamada ao TIDAL atravessa: cabeçalhos (Bearer,
//! versão do cliente) e `countryCode`, no máximo 6 requisições simultâneas,
//! GET com até 3 tentativas em erro de rede, corpo truncado ou 5xx (recuo
//! 500 ms * 2^n), 429 esperando o `Retry-After` (teto 30 s) numa fila
//! comum, e 401 de token vencido custando um único refresh.
//!
//! O log carrega só método, caminho sem query, status e milissegundos.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::config::Endpoints;
use crate::error::ApiError;
use crate::tokens::Tokens;

/// A versão que os endpoints novos do TIDAL esperam (a do player web).
const CLIENT_VERSION: &str = "2025.7.16";
/// O idioma dos pedidos até o app escolher outro: o inglês, no formato
/// `ll_CC` que o TIDAL espera (como o player web manda).
pub(crate) const DEFAULT_LOCALE: &str = "en_US";
/// Requisições simultâneas no máximo (o cliente oficial usa 6).
const MAX_IN_FLIGHT: usize = 6;
/// Tentativas de um GET: a primeira mais duas retentativas.
const MAX_ATTEMPTS: u32 = 3;
/// Recuo da primeira retentativa; dobra a cada uma.
const FIRST_BACKOFF: Duration = Duration::from_millis(500);
/// Teto do `Retry-After`: o TIDAL pode pedir uma espera absurda.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(30);

/// Qual base a chamada usa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    V1,
    V2,
    OpenApi,
}

/// O cliente da API TIDAL, barato de compartilhar em `Arc<TidalApi>`: as
/// chamadas dividem o limite de 6 e a espera armada por um 429.
pub struct TidalApi {
    http: reqwest::Client,
    /// O cliente dos downloads (`download_range`): sem timeout total, só
    /// ociosidade por busca. Instalado pelo app com
    /// [`Self::set_download_client`]; sem ele o download cai no `http`
    /// (com os 30 s totais — serve para testes, não para faixas hi-res).
    download_http: RwLock<Option<reqwest::Client>>,
    ep: Endpoints,
    tokens: Arc<Tokens>,
    limiter: tokio::sync::Semaphore,
    /// Espera armada pelo último 429, comum a todas as requisições.
    cooldown: Mutex<Option<tokio::time::Instant>>,
    /// A guarda de modo offline: ligada, TODA requisição falha na hora com
    /// [`ApiError::Offline`] sem abrir socket. Liga/desliga em runtime (o
    /// ajuste do app + a detecção da sessão mandam).
    offline: AtomicBool,
    /// O idioma dos pedidos (`locale` no formato do TIDAL): começa no
    /// inglês e a troca de idioma do app o atualiza — vale na hora,
    /// pedido a pedido (ver [`Self::set_locale`]).
    locale: RwLock<String>,
    /// Os ids de favoritos lidos (ver `collection::FavoriteCache`).
    pub(crate) favorites: Mutex<crate::collection::FavoriteCache>,
}

impl TidalApi {
    pub fn new(http: reqwest::Client, ep: Endpoints, tokens: Arc<Tokens>) -> Self {
        Self {
            http,
            download_http: RwLock::new(None),
            ep,
            tokens,
            limiter: tokio::sync::Semaphore::new(MAX_IN_FLIGHT),
            cooldown: Mutex::new(None),
            offline: AtomicBool::new(false),
            locale: RwLock::new(DEFAULT_LOCALE.to_string()),
            favorites: Mutex::new(crate::collection::FavoriteCache::default()),
        }
    }

    /// Liga/desliga a guarda de modo offline (vale na hora, para a sessão
    /// inteira que divide este `TidalApi`).
    pub fn set_offline_mode(&self, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
    }

    /// A guarda de modo offline está ligada?
    pub fn is_offline(&self) -> bool {
        self.offline.load(Ordering::SeqCst)
    }

    /// Troca o idioma dos pedidos (`locale` no `ll_CC` do TIDAL, como
    /// `en_US` ou `pt_BR`): vale na hora para os próximos pedidos — a
    /// troca de idioma do app o chama e refaz as páginas em cache já no
    /// idioma novo.
    pub fn set_locale(&self, tag: &str) {
        *self.locale.write().expect("locale") = tag.to_string();
    }

    /// O idioma dos pedidos, no formato do TIDAL.
    pub(crate) fn locale(&self) -> String {
        self.locale.read().expect("locale").clone()
    }

    /// A recusa rápida da guarda: `Some(Offline)` quando ligada.
    pub(crate) fn refuse_if_offline(&self) -> Option<ApiError> {
        self.is_offline().then_some(ApiError::Offline)
    }

    /// Instala o cliente dos downloads (sem timeout total — ver
    /// `http::build_download_client`). O app chama uma vez por sessão.
    pub fn set_download_client(&self, client: reqwest::Client) {
        *self.download_http.write().expect("download client") = Some(client);
    }

    /// O cliente do próximo `download_range`: o dedicado, ou o da API.
    pub(crate) fn download_client(&self) -> reqwest::Client {
        self.download_http
            .read()
            .expect("download client")
            .clone()
            .unwrap_or_else(|| self.http.clone())
    }

    /// Os tokens da sessão, para os endpoints da conta (`users/{id}`).
    pub(crate) fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    /// GET decodificado com as regras do TIDAL. `path` é relativo à base e
    /// não leva query; ela vem em `query` (o `countryCode` é acrescentado).
    pub async fn get_json<T: DeserializeOwned>(
        &self,
        base: Base,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, ApiError> {
        if let Some(refused) = self.refuse_if_offline() {
            return Err(refused);
        }
        let url = self.url(base, path);
        let bare = url.split('?').next().unwrap_or_default().to_string();
        let mut attempt = 1u32;
        let mut refreshed = false;
        loop {
            self.wait_cooldown().await;
            let permit = self
                .limiter
                .acquire()
                .await
                .map_err(|_| ApiError::NotSignedIn)?;
            let token = self.tokens.access_token(None).await?;
            let country = self.tokens.country_code();
            let started = tokio::time::Instant::now();
            let mut request = self
                .http
                .get(&url)
                .bearer_auth(&token)
                .header("x-tidal-client-version", CLIENT_VERSION);
            if !country.is_empty() {
                request = request.query(&[("countryCode", country.as_str())]);
            }
            let response = match request.query(query).send().await {
                Ok(response) => response,
                Err(error) => {
                    drop(permit);
                    if attempt < MAX_ATTEMPTS {
                        attempt += 1;
                        log::debug!("TIDAL GET {bare} sem resposta; tentativa {attempt}");
                        tokio::time::sleep(backoff(attempt - 1)).await;
                        continue;
                    }
                    return Err(ApiError::Network(error.without_url().to_string()));
                }
            };
            let status = response.status().as_u16();
            let headers = response.headers().clone();
            let body = match response.text().await {
                Ok(body) => body,
                Err(error) => {
                    // Cortado no meio: sem resposta, nunca uma vazia a
                    // desencaminhar.
                    drop(permit);
                    if attempt < MAX_ATTEMPTS {
                        attempt += 1;
                        log::debug!("TIDAL GET {bare} resposta cortada; tentativa {attempt}");
                        tokio::time::sleep(backoff(attempt - 1)).await;
                        continue;
                    }
                    return Err(ApiError::Network(error.without_url().to_string()));
                }
            };
            // Só método, caminho sem query, status e ms: nunca a query, o
            // corpo ou um cabeçalho.
            log::debug!(
                "TIDAL GET {bare} {status} {}ms",
                started.elapsed().as_millis()
            );
            match status {
                200..=299 => {
                    drop(permit);
                    match serde_json::from_str::<T>(&body) {
                        Ok(value) => return Ok(value),
                        // Corpo truncado ou embaralhado: como se nada
                        // tivesse chegado.
                        Err(_) if attempt < MAX_ATTEMPTS => {
                            attempt += 1;
                            tokio::time::sleep(backoff(attempt - 1)).await;
                            continue;
                        }
                        Err(error) => return Err(ApiError::Decode(error.to_string())),
                    }
                }
                401 => {
                    let error = ErrorBody::parse(&body);
                    if error.token_expired() || error.token_invalid() {
                        if refreshed {
                            return Err(ApiError::SignInExpired);
                        }
                        refreshed = true;
                        log::debug!("TIDAL GET {bare} 401 de token; renovando uma vez");
                        // O permit cobre o refresh: quem está atrás dele
                        // só sai da fila com o token já renovado.
                        self.tokens.access_token(Some(&token)).await?;
                        drop(permit);
                        continue;
                    }
                    return Err(ApiError::Status {
                        status,
                        sub_status: error.sub_status,
                        message: readable_message(
                            status,
                            error.sub_status,
                            error.user_message.as_deref(),
                        ),
                    });
                }
                429 => {
                    drop(permit);
                    // O recuo que o servidor pediu vale até depois das
                    // tentativas: quem recebe o erro o honra (a fila de
                    // downloads espera ele, não a escada fixa).
                    let retry_after = retry_after(&headers);
                    if attempt >= MAX_ATTEMPTS {
                        return Err(ApiError::RateLimited(retry_after));
                    }
                    attempt += 1;
                    let wait = retry_after.unwrap_or_else(|| backoff(attempt - 1));
                    log::debug!("TIDAL GET {bare} 429; esperando {wait:?}");
                    self.arm_cooldown(wait);
                    continue;
                }
                500..=599 => {
                    drop(permit);
                    if attempt < MAX_ATTEMPTS {
                        attempt += 1;
                        tokio::time::sleep(backoff(attempt - 1)).await;
                        continue;
                    }
                    let error = ErrorBody::parse(&body);
                    return Err(status_error(status, &error));
                }
                _ => {
                    let error = ErrorBody::parse(&body);
                    return Err(status_error(status, &error));
                }
            }
        }
    }

    /// Baixa os bytes de uma URL assinada do pipeline de stream (BTS),
    /// pelo mesmo cliente HTTP da sessão (proxy e User-Agent do app).
    ///
    /// A URL carrega token na query: nunca logada. Sem retentativa — quem
    /// classifica transitório/definitivo e retenta é o motor.
    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>, ApiError> {
        if let Some(refused) = self.refuse_if_offline() {
            return Err(refused);
        }
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|error| ApiError::Network(error.without_url().to_string()))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|error| ApiError::Network(error.without_url().to_string()))?;
        if !status.is_success() {
            return Err(ApiError::Status {
                status: status.as_u16(),
                sub_status: None,
                message: format!("o stream respondeu HTTP {}", status.as_u16()),
            });
        }
        Ok(bytes.to_vec())
    }

    /// A URL completa de uma chamada.
    fn url(&self, base: Base, path: &str) -> String {
        let base_url = match base {
            Base::V1 => &self.ep.v1,
            Base::V2 => &self.ep.v2,
            Base::OpenApi => &self.ep.openapi,
        };
        format!(
            "{}/{}",
            base_url.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }

    /// Espera a fila armada por um 429 (comum a todas as requisições).
    async fn wait_cooldown(&self) {
        loop {
            let wait = self.cooldown_remaining();
            if wait.is_zero() {
                return;
            }
            tokio::time::sleep(wait).await;
        }
    }

    /// Quanto falta da espera armada.
    fn cooldown_remaining(&self) -> Duration {
        let cooldown = self.cooldown.lock().expect("cooldown");
        match *cooldown {
            Some(until) => {
                let now = tokio::time::Instant::now();
                if until > now {
                    until - now
                } else {
                    Duration::ZERO
                }
            }
            None => Duration::ZERO,
        }
    }

    /// Arma a espera: vale para todas as requisições deste `TidalApi`.
    fn arm_cooldown(&self, wait: Duration) {
        let until = tokio::time::Instant::now() + wait;
        let mut cooldown = self.cooldown.lock().expect("cooldown");
        *cooldown = Some((*cooldown).map_or(until, |current| current.max(until)));
    }
    /// GET como o `get_json`, mas devolve também o cabeçalho `ETag` da
    /// resposta — a leitura da versão de uma playlist precisa dele.
    pub(crate) async fn get_json_etag<T: DeserializeOwned>(
        &self,
        base: Base,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<(T, Option<String>), ApiError> {
        let mut attempt = 1u32;
        loop {
            let reply = self
                .send_raw(
                    reqwest::Method::GET,
                    base,
                    path,
                    query,
                    &[],
                    None,
                    MAX_ATTEMPTS,
                )
                .await?;
            // Corpo truncado ou embaralhado: como se nada tivesse chegado.
            match serde_json::from_str::<T>(&reply.body) {
                Ok(value) => return Ok((value, reply.etag)),
                Err(error) => {
                    if attempt < MAX_ATTEMPTS {
                        attempt += 1;
                        tokio::time::sleep(backoff(attempt - 1)).await;
                        continue;
                    }
                    return Err(ApiError::Decode(error.to_string()));
                }
            }
        }
    }

    /// Uma mutação (POST/PATCH/DELETE) com corpo de formulário ou JSON:API
    /// e cabeçalhos extras (ex. `If-None-Match`). Mesma disciplina do
    /// `get_json`: semáforo de 6, cooldown de 429, um refresh de token,
    /// retentativas em rede/5xx. Um 412 sai como
    /// `ApiError::Status { status: 412, .. }` para o chamador repetir.
    pub(crate) async fn send_write(
        &self,
        method: reqwest::Method,
        base: Base,
        path: &str,
        query: &[(&str, String)],
        headers: &[(&str, String)],
        body: Option<WriteBody>,
    ) -> Result<RawReply, ApiError> {
        self.send_raw(method, base, path, query, headers, body, MAX_ATTEMPTS)
            .await
    }

    /// Um `POST` de criação: o mesmo pipeline, mas sem reenviar por rede ou
    /// 5xx — o TIDAL pode ter criado antes de a resposta se perder, e quem
    /// chama é que confere. O 401 de token e o 429 (nada foi feito) seguem
    /// como nas outras.
    pub(crate) async fn send_create(
        &self,
        base: Base,
        path: &str,
        body: WriteBody,
    ) -> Result<RawReply, ApiError> {
        self.send_raw(reqwest::Method::POST, base, path, &[], &[], Some(body), 1)
            .await
    }

    /// O pipeline das chamadas com corpo (e do GET que devolve o ETag):
    /// igual ao do `get_json`, só que devolve a resposta 2xx crua.
    #[allow(clippy::too_many_arguments)]
    async fn send_raw(
        &self,
        method: reqwest::Method,
        base: Base,
        path: &str,
        query: &[(&str, String)],
        headers: &[(&str, String)],
        body: Option<WriteBody>,
        // Tentativas em erro de rede ou 5xx.
        resends: u32,
    ) -> Result<RawReply, ApiError> {
        if let Some(refused) = self.refuse_if_offline() {
            return Err(refused);
        }
        let url = self.url(base, path);
        let bare = url.split('?').next().unwrap_or_default().to_string();
        let mut attempt = 1u32;
        let mut refreshed = false;
        loop {
            self.wait_cooldown().await;
            let permit = self
                .limiter
                .acquire()
                .await
                .map_err(|_| ApiError::NotSignedIn)?;
            let token = self.tokens.access_token(None).await?;
            let country = self.tokens.country_code();
            let started = tokio::time::Instant::now();
            let mut request = self
                .http
                .request(method.clone(), &url)
                .bearer_auth(&token)
                .header("x-tidal-client-version", CLIENT_VERSION);
            if !country.is_empty() {
                request = request.query(&[("countryCode", country.as_str())]);
            }
            for (name, value) in headers {
                request = request.header(*name, value.as_str());
            }
            match &body {
                Some(WriteBody::Form(form)) => request = request.form(form),
                Some(WriteBody::JsonApi(document)) => {
                    request = request
                        .header(reqwest::header::CONTENT_TYPE, "application/vnd.api+json")
                        .body(document.to_string());
                }
                None => {}
            }
            let response = match request.query(query).send().await {
                Ok(response) => response,
                Err(error) => {
                    drop(permit);
                    if attempt < resends {
                        attempt += 1;
                        log::debug!("TIDAL {method} {bare} sem resposta; tentativa {attempt}");
                        tokio::time::sleep(backoff(attempt - 1)).await;
                        continue;
                    }
                    return Err(ApiError::Network(error.without_url().to_string()));
                }
            };
            let status = response.status().as_u16();
            let reply_headers = response.headers().clone();
            let body_text = match response.text().await {
                Ok(body) => body,
                Err(error) => {
                    drop(permit);
                    if attempt < resends {
                        attempt += 1;
                        log::debug!("TIDAL {method} {bare} resposta cortada; tentativa {attempt}");
                        tokio::time::sleep(backoff(attempt - 1)).await;
                        continue;
                    }
                    return Err(ApiError::Network(error.without_url().to_string()));
                }
            };
            // Só método, caminho sem query, status e ms: nunca a query, o
            // corpo ou um cabeçalho.
            log::debug!(
                "TIDAL {method} {bare} {status} {}ms",
                started.elapsed().as_millis()
            );
            match status {
                200..=299 => {
                    drop(permit);
                    return Ok(RawReply {
                        etag: reply_headers
                            .get(reqwest::header::ETAG)
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_string),
                        body: body_text,
                    });
                }
                401 => {
                    let error = ErrorBody::parse(&body_text);
                    if error.token_expired() || error.token_invalid() {
                        if refreshed {
                            return Err(ApiError::SignInExpired);
                        }
                        refreshed = true;
                        log::debug!("TIDAL {method} {bare} 401 de token; renovando uma vez");
                        self.tokens.access_token(Some(&token)).await?;
                        drop(permit);
                        continue;
                    }
                    return Err(status_error(status, &error));
                }
                429 => {
                    drop(permit);
                    // O recuo que o servidor pediu vale até depois das
                    // tentativas (ver o GET acima).
                    let retry_after = retry_after(&reply_headers);
                    if attempt >= MAX_ATTEMPTS {
                        return Err(ApiError::RateLimited(retry_after));
                    }
                    attempt += 1;
                    let wait = retry_after.unwrap_or_else(|| backoff(attempt - 1));
                    log::debug!("TIDAL {method} {bare} 429; esperando {wait:?}");
                    self.arm_cooldown(wait);
                    continue;
                }
                500..=599 => {
                    drop(permit);
                    if attempt < resends {
                        attempt += 1;
                        tokio::time::sleep(backoff(attempt - 1)).await;
                        continue;
                    }
                    let error = ErrorBody::parse(&body_text);
                    return Err(status_error(status, &error));
                }
                _ => {
                    let error = ErrorBody::parse(&body_text);
                    return Err(status_error(status, &error));
                }
            }
        }
    }

    /// Envia bytes a uma URL de upload assinada: sem token, e a URL (que
    /// leva a assinatura na query) nunca é logada.
    pub(crate) async fn put_signed(
        &self,
        url: &str,
        method: &str,
        headers: &[(String, String)],
        content_type: &str,
        bytes: &[u8],
    ) -> Result<(), ApiError> {
        if let Some(refused) = self.refuse_if_offline() {
            return Err(refused);
        }
        let method = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|_| ApiError::Decode("o método do link de upload".into()))?;
        let mut request = self
            .http
            .request(method, url)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(bytes.to_vec());
        for (name, value) in headers {
            request = request.header(name.as_str(), value.as_str());
        }
        let response = request
            .send()
            .await
            .map_err(|error| ApiError::Network(error.without_url().to_string()))?;
        let status = response.status().as_u16();
        log::debug!("TIDAL upload respondeu {status}");
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(ApiError::Status {
                status,
                sub_status: None,
                message: format!("o upload respondeu HTTP {status}"),
            })
        }
    }
}

/// A resposta crua de uma chamada 2xx: o `ETag` (quando o TIDAL manda) e o
/// corpo. Nunca carrega cabeçalhos de token.
pub(crate) struct RawReply {
    pub etag: Option<String>,
    pub body: String,
}

/// O corpo de uma mutação: formulário (`application/x-www-form-urlencoded`)
/// ou documento JSON:API (`application/vnd.api+json`).
pub(crate) enum WriteBody {
    Form(Vec<(String, String)>),
    JsonApi(serde_json::Value),
}

/// Recuo exponencial: 500 ms * 2^(n-1), `n` a tentativa seguinte.
fn backoff(attempt: u32) -> Duration {
    FIRST_BACKOFF * 2u32.pow(attempt.saturating_sub(1))
}

/// O `Retry-After` que o TIDAL mandou (segundos), com o teto: `None`
/// quando ele não disse nada que dê para ler.
pub(crate) fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .map(|wait| wait.min(MAX_RETRY_AFTER))
}

/// O erro `Status` com a mensagem legível do corpo.
fn status_error(status: u16, error: &ErrorBody) -> ApiError {
    ApiError::Status {
        status,
        sub_status: error.sub_status,
        message: readable_message(status, error.sub_status, error.user_message.as_deref()),
    }
}

/// Mensagem legível para o corpo de erro do TIDAL
/// (`{status, subStatus, userMessage}`): o subStatus conhecido primeiro,
/// depois o status conhecido, o `userMessage` e, por fim, o status puro.
fn readable_message(status: u16, sub_status: Option<u32>, user_message: Option<&str>) -> String {
    let known = match sub_status {
        Some(4010) => Some("você alcançou o limite mensal de streaming do TIDAL"),
        Some(4032 | 4035) => Some("o TIDAL não oferece isso no país da sua conexão"),
        Some(4033) => Some("sua assinatura do TIDAL não inclui isso"),
        Some(4005) => Some("isso não está disponível no TIDAL agora"),
        _ => match status {
            404 => Some("o TIDAL não encontrou isso"),
            403 => Some("o TIDAL não permite isso"),
            _ => None,
        },
    };
    if let Some(known) = known {
        return known.to_string();
    }
    if let Some(message) = user_message.map(str::trim).filter(|text| !text.is_empty()) {
        return message.to_string();
    }
    format!("TIDAL respondeu HTTP {status}")
}

/// O corpo de erro do TIDAL: `{status, subStatus, userMessage}`.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ErrorBody {
    sub_status: Option<u32>,
    user_message: Option<String>,
}

impl ErrorBody {
    fn parse(body: &str) -> Self {
        serde_json::from_str(body).unwrap_or_default()
    }

    /// O access token venceu. Nunca todo 401: 4005 é um erro de
    /// disponibilidade que acontece de vir com 401.
    fn token_expired(&self) -> bool {
        matches!(self.sub_status, Some(11002 | 11003))
            || self
                .user_message
                .as_deref()
                .is_some_and(|message| message.starts_with("The token has expired"))
    }

    /// O token não vale de jeito nenhum (revogado, de outro client).
    fn token_invalid(&self) -> bool {
        matches!(self.sub_status, Some(11001 | 11004 | 11005 | 1001))
    }
}

/// Sessão de teste compartilhada pelos endpoints do crate (`account.rs`,
/// `catalog.rs`, …): um grant válido por uma hora do usuário das fixtures
/// e uma API apontada para o servidor local, com persistência nula.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::auth::{TidalGrant, now_secs};
    use crate::config::Flow;
    use crate::http::{HttpConfig, ProxyConfig, build_client};
    use crate::test_server::{RecordedRequest, TestServer};
    use crate::tokens::{PersistGrant, Tokens};

    /// O usuário das fixtures: `me()` pede `users/{este id}`.
    pub(crate) const FIXTURE_USER_ID: u64 = 12_345_678;

    /// Grant válido por uma hora, do usuário das fixtures.
    pub(crate) fn grant() -> TidalGrant {
        TidalGrant {
            flow: Flow::Device,
            client_id: "dev-client".into(),
            client_secret: "dev-secret".into(),
            access_token: "stale-access".into(),
            refresh_token: "dev-refresh".into(),
            expires_at: now_secs() + 3600,
            user_id: FIXTURE_USER_ID,
            country_code: "BR".into(),
            client_unique_key: String::new(),
            scope: "r_usr".into(),
        }
    }

    /// A API de teste e os tokens dela (para conferir o país aprendido).
    pub(crate) fn api(server: &TestServer) -> (Arc<Tokens>, Arc<TidalApi>) {
        let http = build_client(&HttpConfig {
            proxy: ProxyConfig::Off,
            user_agent: "TidalGPUI-test/0.1".into(),
        })
        .expect("client");
        let download = crate::http::build_download_client(&HttpConfig {
            proxy: ProxyConfig::Off,
            user_agent: "TidalGPUI-test/0.1".into(),
        })
        .expect("download client");
        let base = server.base_url();
        let ep = Endpoints {
            auth: format!("{base}/oauth2"),
            v1: format!("{base}/v1"),
            v2: format!("{base}/v2"),
            openapi: format!("{base}/v2"),
            ec: format!("{base}/ec"),
        };
        let persist: PersistGrant = Arc::new(|_: &TidalGrant| {});
        let tokens = Tokens::new(grant(), http.clone(), ep.clone(), persist);
        let api = Arc::new(TidalApi::new(http, ep, tokens.clone()));
        api.set_download_client(download);
        (tokens, api)
    }

    /// Os GETs de um caminho (a query vem junto no registro).
    pub(crate) fn gets_to(server: &TestServer, prefix: &str) -> Vec<RecordedRequest> {
        server
            .requests()
            .into_iter()
            .filter(|request| request.method == "GET" && request.path.starts_with(prefix))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{TidalGrant, now_secs};
    use crate::config::Flow;
    use crate::http::{HttpConfig, ProxyConfig, build_client};
    use crate::test_server::{RecordedRequest, ScriptedResponse, TestServer};
    use crate::tokens::{PersistGrant, Tokens};
    use serde_json::Value;

    const EXPIRED: &str = r#"{"status":401,"subStatus":11002,"userMessage":"The token has expired. (Expired on time)"}"#;
    const NOT_READY: &str =
        r#"{"status":401,"subStatus":4005,"userMessage":"Asset is not ready for playback"}"#;
    const TOKEN_BODY: &str = r#"{"access_token":"new-access","expires_in":3600,"user_id":42,"user":{"countryCode":"BR"}}"#;
    const ANSWER: &str = r#"{"ok":true}"#;

    /// Grant válido por uma hora: nada de refresh antecipado.
    fn grant() -> TidalGrant {
        TidalGrant {
            flow: Flow::Device,
            client_id: "dev-client".into(),
            client_secret: "dev-secret".into(),
            access_token: "stale-access".into(),
            refresh_token: "dev-refresh".into(),
            expires_at: now_secs() + 3600,
            user_id: 42,
            country_code: "BR".into(),
            client_unique_key: String::new(),
            scope: "r_usr".into(),
        }
    }

    fn http() -> reqwest::Client {
        build_client(&HttpConfig {
            proxy: ProxyConfig::Off,
            user_agent: "TidalGPUI-test/0.1".into(),
        })
        .expect("client")
    }

    fn endpoints(server: &TestServer) -> Endpoints {
        let base = server.base_url();
        Endpoints {
            auth: format!("{base}/oauth2"),
            v1: format!("{base}/v1"),
            ..Endpoints::default()
        }
    }

    fn api(server: &TestServer) -> Arc<TidalApi> {
        let http = http();
        let ep = endpoints(server);
        let persist: PersistGrant = Arc::new(|_: &TidalGrant| {});
        let tokens = Tokens::new(grant(), http.clone(), ep.clone(), persist);
        Arc::new(TidalApi::new(http, ep, tokens))
    }

    /// Os GETs de um caminho (a query vem junto no registro).
    fn gets_to(server: &TestServer, prefix: &str) -> Vec<RecordedRequest> {
        server
            .requests()
            .into_iter()
            .filter(|request| request.method == "GET" && request.path.starts_with(prefix))
            .collect()
    }

    #[test]
    fn tidal_api_is_send_and_sync_and_cheap_to_share() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TidalApi>();
        assert_send_sync::<Arc<TidalApi>>();
        assert_send_sync::<Tokens>();
    }

    #[test]
    fn expiry_classification_follows_sub_status_and_message() {
        assert!(ErrorBody::parse(EXPIRED).token_expired());
        assert!(
            ErrorBody::parse(
                r#"{"status":401,"userMessage":"The token has expired. (Expired on time)"}"#
            )
            .token_expired()
        );
        assert!(ErrorBody::parse(r#"{"status":401,"subStatus":11003}"#).token_expired());
        assert!(ErrorBody::parse(r#"{"status":401,"subStatus":11001}"#).token_invalid());
        assert!(ErrorBody::parse(r#"{"status":401,"subStatus":1001}"#).token_invalid());
        // 4005 é disponibilidade, não sessão.
        let not_ready = ErrorBody::parse(NOT_READY);
        assert!(!not_ready.token_expired());
        assert!(!not_ready.token_invalid());
    }

    #[test]
    fn status_messages_are_readable_by_sub_status() {
        let message = |sub: Option<u32>| readable_message(403, sub, None);
        assert!(message(Some(4010)).contains("limite mensal"));
        assert!(message(Some(4032)).contains("país"));
        assert!(message(Some(4035)).contains("país"));
        assert!(message(Some(4033)).contains("assinatura"));
        assert!(readable_message(401, Some(4005), None).contains("disponível"));
        assert!(readable_message(404, None, None).contains("não encontrou"));
        assert!(readable_message(403, None, None).contains("não permite"));
        // O subStatus ganha do userMessage.
        assert!(readable_message(403, Some(4010), Some("outra coisa")).contains("limite mensal"));
        assert_eq!(
            readable_message(418, None, Some("sou um bule")),
            "sou um bule"
        );
        assert_eq!(
            readable_message(400, None, Some("   ")),
            "TIDAL respondeu HTTP 400"
        );
        assert_eq!(
            readable_message(500, None, None),
            "TIDAL respondeu HTTP 500"
        );
    }

    #[tokio::test]
    async fn requests_carry_bearer_version_and_country() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/ping", ScriptedResponse::json(200, ANSWER));
        let api = api(&server);
        let answer: Value = api
            .get_json(Base::V1, "ping", &[("limit", "5".to_string())])
            .await
            .expect("ping");
        assert_eq!(answer["ok"], Value::Bool(true));

        let gets = gets_to(&server, "/v1/ping");
        assert_eq!(gets.len(), 1, "uma requisição");
        let request = &gets[0];
        assert_eq!(request.header("authorization"), Some("Bearer stale-access"));
        assert_eq!(request.header("x-tidal-client-version"), Some("2025.7.16"));
        assert_eq!(request.header("user-agent"), Some("TidalGPUI-test/0.1"));
        assert!(
            request.path.starts_with("/v1/ping?"),
            "query no lugar: {}",
            request.path
        );
        assert!(request.path.contains("countryCode=BR"), "{}", request.path);
        assert!(request.path.contains("limit=5"), "{}", request.path);
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_of_401s_costs_one_refresh() {
        let server = TestServer::start().await;
        // O semáforo deixa 6 saírem com o token vencido; o resto espera a
        // renovação e já sai com o token novo.
        for _ in 0..6 {
            server.on(
                "GET",
                "/v1/burst",
                ScriptedResponse::json(401, EXPIRED).with_delay(Duration::from_millis(50)),
            );
        }
        server.on("GET", "/v1/burst", ScriptedResponse::json(200, ANSWER));
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let api = api(&server);

        let mut handles = Vec::new();
        for _ in 0..10 {
            let api = api.clone();
            handles.push(tokio::spawn(async move {
                api.get_json::<Value>(Base::V1, "burst", &[]).await
            }));
        }
        for handle in handles {
            handle.await.expect("task").expect("todos terminam com 200");
        }

        // Um único POST /token para as dez requisições rejeitadas.
        assert_eq!(
            server.requests_to("POST", "/oauth2/token").len(),
            1,
            "rajada de 401 deve custar um refresh"
        );
        let gets = gets_to(&server, "/v1/burst");
        let stale = gets
            .iter()
            .filter(|request| request.header("authorization") == Some("Bearer stale-access"))
            .count();
        let fresh = gets
            .iter()
            .filter(|request| request.header("authorization") == Some("Bearer new-access"))
            .count();
        assert_eq!(stale, 6, "só as 6 do semáforo saíram com o token velho");
        assert_eq!(fresh, 10, "todas terminaram com o token novo");
    }

    #[tokio::test]
    async fn availability_401_is_not_expiry() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/track", ScriptedResponse::json(401, NOT_READY));
        let api = api(&server);
        let error = api
            .get_json::<Value>(Base::V1, "track", &[])
            .await
            .expect_err("disponibilidade");
        assert!(
            matches!(
                error,
                ApiError::Status {
                    status: 401,
                    sub_status: Some(4005),
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(error.to_string().contains("disponível"), "{error}");
        // Nada de refresh, nada de retentativa.
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 0);
        assert_eq!(gets_to(&server, "/v1/track").len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn rate_limit_waits_retry_after_then_gives_up() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/limited",
            ScriptedResponse::json(429, "{}").with_header("Retry-After", "2"),
        );
        let api = api(&server);
        let start = tokio::time::Instant::now();
        let error = api
            .get_json::<Value>(Base::V1, "limited", &[])
            .await
            .expect_err("429 para sempre");
        assert_eq!(error, ApiError::RateLimited(Some(Duration::from_secs(2))));
        assert!(
            start.elapsed() >= Duration::from_secs(4),
            "duas esperas de 2 s: {:?}",
            start.elapsed()
        );
        assert_eq!(gets_to(&server, "/v1/limited").len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_has_a_thirty_second_cap() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/capped",
            ScriptedResponse::json(429, "{}").with_header("Retry-After", "3600"),
        );
        let api = api(&server);
        let start = tokio::time::Instant::now();
        let error = api
            .get_json::<Value>(Base::V1, "capped", &[])
            .await
            .expect_err("429");
        assert_eq!(error, ApiError::RateLimited(Some(Duration::from_secs(30))));
        assert!(
            start.elapsed() >= Duration::from_secs(60),
            "duas esperas de 30 s no máximo: {:?}",
            start.elapsed()
        );
        assert!(start.elapsed() < Duration::from_secs(120));
    }

    #[tokio::test(start_paused = true)]
    async fn get_retries_5xx_then_succeeds() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/flaky", ScriptedResponse::json(500, "{}"));
        server.on("GET", "/v1/flaky", ScriptedResponse::json(200, ANSWER));
        let api = api(&server);
        let start = tokio::time::Instant::now();
        let answer: Value = api
            .get_json(Base::V1, "flaky", &[])
            .await
            .expect("na segunda");
        assert_eq!(answer["ok"], Value::Bool(true));
        assert!(
            start.elapsed() >= Duration::from_millis(500),
            "recuo da primeira retentativa: {:?}",
            start.elapsed()
        );
        assert_eq!(gets_to(&server, "/v1/flaky").len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn truncated_json_is_retried_once() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/cut",
            ScriptedResponse::json(200, r#"{"ok":tru"#),
        );
        server.on("GET", "/v1/cut", ScriptedResponse::json(200, ANSWER));
        let api = api(&server);
        let answer: Value = api
            .get_json(Base::V1, "cut", &[])
            .await
            .expect("o corpo inteiro chega na segunda");
        assert_eq!(answer["ok"], Value::Bool(true));
        assert_eq!(gets_to(&server, "/v1/cut").len(), 2);
    }

    #[tokio::test]
    async fn an_expired_401_refreshes_once_and_retries() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/thing", ScriptedResponse::json(401, EXPIRED));
        server.on("GET", "/v1/thing", ScriptedResponse::json(200, ANSWER));
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let api = api(&server);
        let answer: Value = api
            .get_json(Base::V1, "thing", &[])
            .await
            .expect("renovou e repetiu");
        assert_eq!(answer["ok"], Value::Bool(true));
        let gets = gets_to(&server, "/v1/thing");
        assert_eq!(gets.len(), 2);
        assert_eq!(gets[0].header("authorization"), Some("Bearer stale-access"));
        assert_eq!(gets[1].header("authorization"), Some("Bearer new-access"));
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[tokio::test]
    async fn a_second_expiry_after_the_refresh_is_sign_in_expired() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/stuck", ScriptedResponse::json(401, EXPIRED));
        server.on("GET", "/v1/stuck", ScriptedResponse::json(401, EXPIRED));
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let api = api(&server);
        let error = api
            .get_json::<Value>(Base::V1, "stuck", &[])
            .await
            .expect_err("vencido de novo");
        assert_eq!(error, ApiError::SignInExpired);
        assert_eq!(gets_to(&server, "/v1/stuck").len(), 2);
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[tokio::test]
    async fn expired_401_with_rejected_refresh_is_sign_in_expired() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/gone", ScriptedResponse::json(401, EXPIRED));
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, r#"{"status":400,"error":"invalid_grant"}"#),
        );
        let api = api(&server);
        let error = api
            .get_json::<Value>(Base::V1, "gone", &[])
            .await
            .expect_err("refresh recusado");
        assert_eq!(error, ApiError::SignInExpired);
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn network_errors_back_off_and_give_up() {
        // Porta sem nada: recusado na hora, três tentativas com recuo.
        let ep = Endpoints {
            v1: "http://127.0.0.1:1/v1".into(),
            ..Endpoints::default()
        };
        let http = http();
        let persist: PersistGrant = Arc::new(|_: &TidalGrant| {});
        let tokens = Tokens::new(grant(), http.clone(), ep.clone(), persist);
        let api = TidalApi::new(http, ep, tokens);
        let start = tokio::time::Instant::now();
        let error = api
            .get_json::<Value>(Base::V1, "sessions", &[])
            .await
            .expect_err("rede fora");
        assert!(matches!(error, ApiError::Network(_)), "{error:?}");
        assert!(
            start.elapsed() >= Duration::from_millis(1500),
            "recuo 500 ms + 1000 ms: {:?}",
            start.elapsed()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_cooldown_armed_by_one_request_is_waited_by_the_others() {
        let server = TestServer::start().await;
        // A lenta leva um 429 de 5 s; a instável um 500 comum.
        server.on(
            "GET",
            "/v1/slow",
            ScriptedResponse::json(429, "{}").with_header("Retry-After", "5"),
        );
        server.on("GET", "/v1/slow", ScriptedResponse::json(200, ANSWER));
        server.on("GET", "/v1/flaky", ScriptedResponse::json(500, "{}"));
        server.on("GET", "/v1/flaky", ScriptedResponse::json(200, ANSWER));
        let api = api(&server);
        let start = tokio::time::Instant::now();
        let (slow, flaky) = tokio::join!(
            api.get_json::<Value>(Base::V1, "slow", &[]),
            api.get_json::<Value>(Base::V1, "flaky", &[]),
        );
        slow.expect("a lenta passa depois da espera");
        flaky.expect("a instável passa depois da espera");
        // Sem a fila comum, a instável teria repetido em 500 ms.
        assert!(
            start.elapsed() >= Duration::from_secs(5),
            "a espera de um vale para todos: {:?}",
            start.elapsed()
        );
        assert_eq!(gets_to(&server, "/v1/slow").len(), 2);
        assert_eq!(gets_to(&server, "/v1/flaky").len(), 2);
    }

    /// A guarda de modo offline: ligada, TODA requisição falha na hora com
    /// `Offline` sem abrir socket; desligada, a API volta a falar.
    #[tokio::test]
    async fn offline_mode_refuses_every_request_until_turned_off() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/ping", ScriptedResponse::json(200, ANSWER));
        let api = api(&server);

        api.set_offline_mode(true);
        assert!(api.is_offline(), "a guarda liga");
        for _ in 0..2 {
            let error = api
                .get_json::<Value>(Base::V1, "ping", &[])
                .await
                .expect_err("com a guarda ligada nada sai");
            assert_eq!(error, ApiError::Offline, "{error:?}");
            assert!(error.to_string().contains("Offline"), "{error}");
        }
        // O GET, a escrita e os bytes do stream recusam sem socket.
        let write = api
            .send_write(reqwest::Method::POST, Base::V1, "ping", &[], &[], None)
            .await;
        assert!(
            matches!(write, Err(ApiError::Offline)),
            "a escrita também recusa"
        );
        let stream = api
            .get_bytes(&format!("{}/stream/a.mp4", server.base_url()))
            .await
            .expect_err("o stream também recusa");
        assert_eq!(stream, ApiError::Offline);
        assert!(
            server.requests().is_empty(),
            "nenhum socket com a guarda ligada: {:?}",
            server.requests()
        );

        api.set_offline_mode(false);
        assert!(!api.is_offline(), "a guarda desliga");
        let answer: Value = api
            .get_json(Base::V1, "ping", &[])
            .await
            .expect("desligada, a API volta a falar");
        assert_eq!(answer["ok"], Value::Bool(true));
        assert_eq!(gets_to(&server, "/v1/ping").len(), 1);
    }
}
