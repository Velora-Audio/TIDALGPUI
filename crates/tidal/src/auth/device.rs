//! Login por device code (RFC 8628): o TIDAL devolve um código que o
//! usuário digita em outro aparelho; este cliente sonda o endpoint de
//! token até a aprovação, expiração ou cancelamento.
//!
//! O `device_code` é um segredo: fica num campo privado e nunca sai no
//! `Debug`.

use std::time::Duration;

use tokio::sync::watch;

use crate::auth::error::error_code;
use crate::auth::{AuthError, SCOPES, TidalGrant, classify, now_secs, post_token};
use crate::config::{ClientConfig, Endpoints};

/// Interval de sonda padrão quando o TIDAL não diz (segundos).
const DEFAULT_INTERVAL: u64 = 2;
/// Interval mínimo de sonda (segundos).
const MIN_INTERVAL: u64 = 1;
/// Validade padrão do código (segundos).
const DEFAULT_EXPIRES_IN: u64 = 300;
/// Quanto a sonda desacelera após `slow_down`/429 (segundos, RFC 8628 §3.5).
const SLOW_DOWN_STEP: u64 = 5;
/// `grant_type` do fluxo de device code (RFC 8628).
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// Um login por device code iniciado: mostre `user_code` e abra
/// `verification_uri_complete`.
#[derive(Clone)]
pub struct DeviceCode {
    pub user_code: String,
    /// Com esquema, pronto para abrir.
    pub verification_uri: String,
    /// Com esquema e o código preenchido, pronto para abrir.
    pub verification_uri_complete: String,
    /// Segredo enviado na sonda; nunca sai no `Debug`.
    device_code: String,
    /// Validade do código em segundos.
    pub expires_in: u64,
    /// Intervalo de sonda pedido pelo TIDAL, em segundos.
    pub interval: u64,
}

impl std::fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCode")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("verification_uri_complete", &self.verification_uri_complete)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// Resposta de `{auth}/device_authorization`.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceAuthorization {
    device_code: String,
    user_code: String,
    #[serde(default)]
    verification_uri: String,
    #[serde(default)]
    verification_uri_complete: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    interval: Option<u64>,
}

/// URI sem esquema ganha `https://`.
fn with_scheme(uri: &str) -> String {
    if uri.is_empty() || uri.starts_with("http://") || uri.starts_with("https://") {
        uri.to_string()
    } else {
        format!("https://{uri}")
    }
}

/// Pede um código de dispositivo a `{auth}/device_authorization`. O
/// `client_secret` não vai: o início do fluxo é público e alguns
/// clientes o rejeitam.
pub async fn device_start(
    http: &reqwest::Client,
    ep: &Endpoints,
    cfg: &ClientConfig,
) -> Result<DeviceCode, AuthError> {
    let form: [(&str, String); 2] = [
        ("client_id", cfg.client_id.clone()),
        ("scope", SCOPES.to_string()),
    ];
    let response = http
        .post(format!("{}/device_authorization", ep.auth))
        .form(&form)
        .send()
        .await
        .map_err(|error| AuthError::Unreachable(error.without_url().to_string()))?;
    let status = response.status().as_u16();
    let text = response.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(classify(status, error_code(&text).as_deref()));
    }
    let answer: DeviceAuthorization = serde_json::from_str(&text).map_err(|_| {
        AuthError::Unreachable("resposta de device authorization ilegível".to_string())
    })?;
    let verification_uri = with_scheme(&answer.verification_uri);
    let verification_uri_complete = if answer.verification_uri_complete.is_empty() {
        format!(
            "{}/{}",
            verification_uri.trim_end_matches('/'),
            answer.user_code
        )
    } else {
        with_scheme(&answer.verification_uri_complete)
    };
    Ok(DeviceCode {
        user_code: answer.user_code,
        verification_uri,
        verification_uri_complete,
        device_code: answer.device_code,
        expires_in: answer.expires_in.unwrap_or(DEFAULT_EXPIRES_IN),
        interval: answer
            .interval
            .unwrap_or(DEFAULT_INTERVAL)
            .max(MIN_INTERVAL),
    })
}

/// Resolve quando `cancel` vira `true` ou o remetente é descartado.
async fn wait_cancelled(cancel: &mut watch::Receiver<bool>) {
    let _ = cancel.wait_for(|cancelled| *cancelled).await;
}

/// Sonda `{auth}/token` até o usuário aprovar `code`, o código expirar
/// ou `cancel` virar `true`. `authorization_pending` continua; `slow_down`
/// e 429 somam 5 s ao intervalo; rede fora tenta de novo até o prazo.
pub async fn device_poll(
    http: &reqwest::Client,
    ep: &Endpoints,
    cfg: &ClientConfig,
    code: &DeviceCode,
    mut cancel: watch::Receiver<bool>,
) -> Result<TidalGrant, AuthError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(code.expires_in);
    let mut interval = Duration::from_secs(code.interval.max(MIN_INTERVAL));
    let url = format!("{}/token", ep.auth);
    let form: [(&str, String); 4] = [
        ("grant_type", DEVICE_GRANT.to_string()),
        ("device_code", code.device_code.clone()),
        ("scope", SCOPES.to_string()),
        ("client_id", cfg.client_id.clone()),
    ];
    let mut form: Vec<(&str, String)> = form.to_vec();
    if !cfg.client_secret.is_empty() {
        form.push(("client_secret", cfg.client_secret.clone()));
    }
    loop {
        if *cancel.borrow() {
            return Err(AuthError::Cancelled);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AuthError::Expired);
        }
        tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel) => return Err(AuthError::Cancelled),
            _ = tokio::time::sleep(interval) => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AuthError::Expired);
        }
        let polled = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel) => return Err(AuthError::Cancelled),
            polled = post_token(http, &url, &form) => polled,
        };
        match polled {
            Ok(resp) => return Ok(TidalGrant::from_response(None, cfg, resp, now_secs())),
            // AINDA não aprovado; rede fora não diz nada sobre o código:
            // tenta de novo na próxima rodada.
            Err(AuthError::Pending) | Err(AuthError::Unreachable(_)) => {}
            // RFC 8628 §3.5: desacelera 5 s; 429 também.
            Err(AuthError::Slow) | Err(AuthError::RateLimited) => {
                interval += Duration::from_secs(SLOW_DOWN_STEP);
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Flow;
    use crate::test_server::{ScriptedResponse, TestServer};

    const DEVICE_BODY: &str = r#"{"deviceCode":"fixture-device-code","userCode":"ABCD-1234","verificationUri":"https://link.tidal.com/ABCD-1234","verificationUriComplete":"https://link.tidal.com/ABCD-1234?flow=device","expiresIn":300,"interval":1}"#;
    const TOKEN_BODY: &str = r#"{"access_token":"dev-access","refresh_token":"dev-refresh","expires_in":3600,"scope":"r_usr w_usr w_sub","user_id":42,"user":{"userId":42,"countryCode":"BR"}}"#;
    const PENDING_BODY: &str = r#"{"status":400,"error":"authorization_pending"}"#;

    fn cfg() -> ClientConfig {
        ClientConfig {
            flow: Flow::Device,
            client_id: "dev-client".into(),
            client_secret: "dev-secret".into(),
        }
    }

    fn auth_endpoints(server: &TestServer) -> Endpoints {
        Endpoints {
            auth: format!("{}/oauth2", server.base_url()),
            ..Endpoints::default()
        }
    }

    fn code(device_code: &str, expires_in: u64, interval: u64) -> DeviceCode {
        DeviceCode {
            user_code: "ABCD-1234".into(),
            verification_uri: "https://link.tidal.com/ABCD-1234".into(),
            verification_uri_complete: "https://link.tidal.com/ABCD-1234?flow=device".into(),
            device_code: device_code.into(),
            expires_in,
            interval,
        }
    }

    #[tokio::test]
    async fn device_start_omits_secret() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/device_authorization",
            ScriptedResponse::json(200, DEVICE_BODY),
        );
        let device = device_start(&reqwest::Client::new(), &auth_endpoints(&server), &cfg())
            .await
            .expect("device_start");
        assert_eq!(device.user_code, "ABCD-1234");
        assert_eq!(device.verification_uri, "https://link.tidal.com/ABCD-1234");
        assert_eq!(
            device.verification_uri_complete,
            "https://link.tidal.com/ABCD-1234?flow=device"
        );
        assert_eq!(device.expires_in, 300);
        assert_eq!(device.interval, 1);

        let requests = server.requests_to("POST", "/oauth2/device_authorization");
        assert_eq!(requests.len(), 1);
        let body = requests[0].body_text();
        assert!(body.contains("client_id=dev-client"), "{body}");
        assert!(body.contains("scope=r_usr+w_usr+w_sub"), "{body}");
        assert!(!body.contains("client_secret"), "{body}");
        assert!(!body.contains("dev-secret"), "{body}");

        // O Debug não pode mostrar o device_code.
        let debug = format!("{device:?}");
        assert!(!debug.contains("fixture-device-code"), "{debug}");
        assert!(debug.contains("ABCD-1234"), "{debug}");
    }

    #[tokio::test]
    async fn device_uri_gets_scheme() {
        let server = TestServer::start().await;
        // Sem esquema, sem interval e sem expires_in.
        server.on(
            "POST",
            "/oauth2/device_authorization",
            ScriptedResponse::json(
                200,
                r#"{"deviceCode":"dc-1","userCode":"WXYZ","verificationUri":"link.tidal.com/WXYZ"}"#,
            ),
        );
        // Interval 0 vira o mínimo 1.
        server.on(
            "POST",
            "/oauth2/device_authorization",
            ScriptedResponse::json(
                200,
                r#"{"deviceCode":"dc-2","userCode":"WXYZ","verificationUri":"link.tidal.com/WXYZ","interval":0}"#,
            ),
        );
        let ep = auth_endpoints(&server);
        let http = reqwest::Client::new();
        let cfg = cfg();

        let first = device_start(&http, &ep, &cfg).await.expect("primeiro");
        assert_eq!(first.verification_uri, "https://link.tidal.com/WXYZ");
        // Sem verification_uri_complete, cai no uri + user_code.
        assert_eq!(
            first.verification_uri_complete,
            "https://link.tidal.com/WXYZ/WXYZ"
        );
        assert_eq!(first.interval, DEFAULT_INTERVAL);
        assert_eq!(first.expires_in, DEFAULT_EXPIRES_IN);

        let second = device_start(&http, &ep, &cfg).await.expect("segundo");
        assert_eq!(second.interval, MIN_INTERVAL);
        assert_eq!(second.expires_in, DEFAULT_EXPIRES_IN);
    }

    #[tokio::test(start_paused = true)]
    async fn device_poll_waits_through_pending() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, PENDING_BODY),
        );
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, PENDING_BODY),
        );
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let device = code("fixture-device-code", 300, 1);
        let (_tx, rx) = watch::channel(false);
        let grant = device_poll(
            &reqwest::Client::new(),
            &auth_endpoints(&server),
            &cfg(),
            &device,
            rx,
        )
        .await
        .expect("grant");
        assert_eq!(grant.access_token, "dev-access");
        assert_eq!(grant.refresh_token, "dev-refresh");
        assert_eq!(grant.user_id, 42);
        assert_eq!(grant.country_code, "BR");
        assert_eq!(grant.flow, Flow::Device);
        assert!(grant.valid());

        let requests = server.requests_to("POST", "/oauth2/token");
        assert_eq!(requests.len(), 3);
        for request in &requests {
            let body = request.body_text();
            assert!(
                body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"),
                "{body}"
            );
            assert!(body.contains("device_code=fixture-device-code"), "{body}");
            assert!(body.contains("client_id=dev-client"), "{body}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn device_poll_slow_down_backs_off() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, r#"{"error":"slow_down"}"#),
        );
        server.on("POST", "/oauth2/token", ScriptedResponse::json(429, "{}"));
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let device = code("fixture-device-code", 300, 1);
        let (_tx, rx) = watch::channel(false);
        let start = tokio::time::Instant::now();
        let grant = device_poll(
            &reqwest::Client::new(),
            &auth_endpoints(&server),
            &cfg(),
            &device,
            rx,
        )
        .await
        .expect("grant");
        let elapsed = start.elapsed();
        assert_eq!(grant.access_token, "dev-access");
        // Intervalo inicial 1 s; slow_down soma 5 s e o 429 soma mais 5 s:
        // as sondas saem em t=1, t=7 e t=18.
        assert!(
            elapsed >= Duration::from_secs(17),
            "sem backoff: {elapsed:?}"
        );
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn device_poll_cancel_stops() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, PENDING_BODY),
        );
        let device = code("fixture-device-code", 300, 30);
        let (tx, rx) = watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tx.send_replace(true);
        });
        let error = device_poll(
            &reqwest::Client::new(),
            &auth_endpoints(&server),
            &cfg(),
            &device,
            rx,
        )
        .await
        .err()
        .expect("cancelado");
        assert_eq!(error, AuthError::Cancelled);
        // Cancelou durante a primeira espera: nenhuma sonda saiu.
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn device_poll_expired_stops() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, r#"{"error":"expired_token"}"#),
        );
        let device = code("fixture-device-code", 300, 1);
        let (_tx, rx) = watch::channel(false);
        let error = device_poll(
            &reqwest::Client::new(),
            &auth_endpoints(&server),
            &cfg(),
            &device,
            rx,
        )
        .await
        .err()
        .expect("expirado");
        assert_eq!(error, AuthError::Expired);
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn device_poll_deadline_expires_without_more_polls() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, PENDING_BODY),
        );
        // expires_in 2, interval 1: sonda em t=1; em t=2 o prazo acabou.
        let device = code("fixture-device-code", 2, 1);
        let (_tx, rx) = watch::channel(false);
        let error = device_poll(
            &reqwest::Client::new(),
            &auth_endpoints(&server),
            &cfg(),
            &device,
            rx,
        )
        .await
        .err()
        .expect("prazo");
        assert_eq!(error, AuthError::Expired);
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn device_poll_retries_network_until_the_deadline() {
        // Servidor que não existe: rede fora, tenta de novo até o prazo.
        let ep = Endpoints {
            auth: "http://127.0.0.1:1/oauth2".to_string(),
            ..Endpoints::default()
        };
        let device = code("fixture-device-code", 3, 1);
        let (_tx, rx) = watch::channel(false);
        let error = device_poll(&reqwest::Client::new(), &ep, &cfg(), &device, rx)
            .await
            .err()
            .expect("prazo");
        assert_eq!(error, AuthError::Expired);
    }
}
