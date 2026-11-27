//! O grant vivo da sessão: access token com refresh único sob
//! concorrência, país da conta persistido e cada grant renovado entregue
//! ao callback de persistência (o cofre do sistema).
//!
//! O estado do grant fica num `Mutex` síncrono (`user_id`, `country_code`
//! e a persistência do país não esperam await); a renovação é serializada
//! por um `Mutex` do tokio que atravessa o `await` do POST `/token`: uma
//! rajada de 401 custa um único refresh, porque quem esperou reentra e o
//! token rejeitado já não é o atual.

use std::sync::Arc;
use std::sync::Mutex;

use crate::auth::{AuthError, TidalGrant, now_secs, refresh};
use crate::config::Endpoints;
use crate::error::ApiError;

/// Recebe cada grant novo (renovado ou com país novo) para ser guardado.
/// Síncrono de propósito: gravar no cofre não pode atrasar a resposta da
/// API. O grant carrega segredos: nunca o imprima.
pub type PersistGrant = Arc<dyn Fn(&TidalGrant) + Send + Sync>;

/// A sessão em uso, compartilhada entre as chamadas da API.
pub struct Tokens {
    http: reqwest::Client,
    ep: Endpoints,
    persist: PersistGrant,
    state: Mutex<Arc<TidalGrant>>,
    /// Serializa os refreshes: só um POST `/token` por vez.
    refresh_lock: tokio::sync::Mutex<()>,
}

impl Tokens {
    /// A sessão a partir de um grant válido.
    pub fn new(
        grant: TidalGrant,
        http: reqwest::Client,
        ep: Endpoints,
        persist: PersistGrant,
    ) -> Arc<Self> {
        Arc::new(Self {
            http,
            ep,
            persist,
            state: Mutex::new(Arc::new(grant)),
            refresh_lock: tokio::sync::Mutex::new(()),
        })
    }

    /// Um access token utilizável. `rejected` é um token que o TIDAL acaba
    /// de recusar como vencido: é renovado, a não ser que outro chamador
    /// já tenha renovado antes (o token atual difere do rejeitado). O
    /// grant vencendo em até 5 minutos também renova.
    pub async fn access_token(&self, rejected: Option<&str>) -> Result<String, ApiError> {
        // Um refresh por vez: quem espera reentra e reavalia o token, e o
        // de quem já renovou não é mais o rejeitado.
        let _single_flight = self.refresh_lock.lock().await;
        let current = self.grant();
        let refused = rejected.is_some_and(|token| token == current.access_token);
        if !refused && !current.needs_refresh(now_secs()) && !current.access_token.is_empty() {
            return Ok(current.access_token.clone());
        }
        let mut fresh = refresh(&self.http, &self.ep, &current)
            .await
            .map_err(auth_error)?;
        // O país pode ter mudado durante a viagem do refresh: vale o atual.
        let mut state = self.state.lock().expect("tokens state");
        if !state.country_code.is_empty() && state.country_code != current.country_code {
            fresh.country_code = state.country_code.clone();
        }
        *state = Arc::new(fresh.clone());
        drop(state);
        (self.persist)(&fresh);
        Ok(fresh.access_token)
    }

    /// A conta da sessão.
    pub fn user_id(&self) -> u64 {
        self.grant().user_id
    }

    /// O país da loja da conta, mandado em toda chamada de catálogo.
    pub fn country_code(&self) -> String {
        self.grant().country_code.clone()
    }

    /// Anota o país aprendido em `sessions` e o persiste.
    pub fn set_country_code(&self, cc: &str) {
        let updated = {
            let mut state = self.state.lock().expect("tokens state");
            if state.country_code == cc {
                return;
            }
            let mut grant = (**state).clone();
            grant.country_code = cc.to_string();
            *state = Arc::new(grant.clone());
            grant
        };
        (self.persist)(&updated);
    }

    /// O grant atual (barato: clona só o `Arc`).
    fn grant(&self) -> Arc<TidalGrant> {
        self.state.lock().expect("tokens state").clone()
    }

    /// Os endpoints da sessão: o coletor de eventos (`ec`) mora num host
    /// próprio, fora das bases da API.
    pub fn endpoints(&self) -> &Endpoints {
        &self.ep
    }

    /// O cliente HTTP da sessão (proxy e User-Agent do app): o coletor de
    /// eventos posta por ele.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// O client id OAuth do grant, para o cabeçalho `client-id` dos
    /// eventos. Nunca logar.
    pub fn client_id(&self) -> String {
        self.grant().client_id.clone()
    }
}

/// Só o fora-de-rede mantém a sessão viva (o endpoint ocupado não diz nada
/// sobre o grant); todo outro resultado do refresh pede login de novo.
fn auth_error(error: AuthError) -> ApiError {
    match error {
        AuthError::Unreachable(why) => ApiError::Network(why),
        _ => ApiError::SignInExpired,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Flow;
    use crate::test_server::{ScriptedResponse, TestServer};
    use std::time::Duration;

    const TOKEN_BODY: &str = r#"{"access_token":"new-access","expires_in":3600,"user_id":42,"user":{"countryCode":"BR"}}"#;

    fn grant(access: &str, expires_at: u64) -> TidalGrant {
        TidalGrant {
            flow: Flow::Device,
            client_id: "dev-client".into(),
            client_secret: "dev-secret".into(),
            access_token: access.into(),
            refresh_token: "dev-refresh".into(),
            expires_at,
            user_id: 42,
            country_code: "BR".into(),
            client_unique_key: String::new(),
            scope: "r_usr".into(),
        }
    }

    /// Validade longe: nada de refresh antecipado.
    fn far() -> u64 {
        now_secs() + 3600
    }

    fn http() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("client")
    }

    fn endpoints(server: &TestServer) -> Endpoints {
        Endpoints {
            auth: format!("{}/oauth2", server.base_url()),
            ..Endpoints::default()
        }
    }

    /// Persistência de teste: guarda cada grant entregue.
    fn recorded() -> (Arc<Mutex<Vec<TidalGrant>>>, PersistGrant) {
        let saved = Arc::new(Mutex::new(Vec::new()));
        let writer = saved.clone();
        let persist: PersistGrant =
            Arc::new(move |grant: &TidalGrant| writer.lock().expect("saved").push(grant.clone()));
        (saved, persist)
    }

    #[tokio::test]
    async fn refreshed_grant_is_persisted() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let (saved, persist) = recorded();
        // expires_at 1: vencido, o primeiro access_token já renova.
        let tokens = Tokens::new(grant("stale", 1), http(), endpoints(&server), persist);
        let token = tokens.access_token(None).await.expect("token");
        assert_eq!(token, "new-access");
        assert_eq!(tokens.user_id(), 42);

        let saved = saved.lock().expect("saved");
        assert_eq!(saved.len(), 1, "um grant persistido por refresh");
        assert_eq!(saved[0].access_token, "new-access");
        // A resposta omitiu o refresh token: o anterior fica.
        assert_eq!(saved[0].refresh_token, "dev-refresh");
        assert_eq!(saved[0].country_code, "BR");
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[tokio::test]
    async fn refresh_rejected_becomes_sign_in_expired() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, r#"{"status":400,"error":"invalid_grant"}"#),
        );
        let (_saved, persist) = recorded();
        let tokens = Tokens::new(grant("stale", far()), http(), endpoints(&server), persist);
        let error = tokens
            .access_token(Some("stale"))
            .await
            .expect_err("invalid_grant");
        assert_eq!(error, ApiError::SignInExpired);
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[tokio::test]
    async fn a_fresh_grant_returns_its_token_without_requests() {
        let server = TestServer::start().await;
        let (_saved, persist) = recorded();
        let tokens = Tokens::new(grant("live", far()), http(), endpoints(&server), persist);
        // Nem o token vencido de outra sessão dispara refresh: não é o atual.
        assert_eq!(tokens.access_token(None).await.expect("atual"), "live");
        assert_eq!(
            tokens.access_token(Some("outro")).await.expect("atual"),
            "live"
        );
        assert_eq!(tokens.country_code(), "BR");
        assert!(server.requests().is_empty(), "nenhuma requisição");
    }

    #[tokio::test]
    async fn concurrent_rejections_cost_one_refresh() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let (_saved, persist) = recorded();
        let tokens = Tokens::new(grant("stale", far()), http(), endpoints(&server), persist);
        let mut handles = Vec::new();
        for _ in 0..10 {
            let tokens = tokens.clone();
            handles.push(tokio::spawn(async move {
                tokens.access_token(Some("stale")).await
            }));
        }
        for handle in handles {
            assert_eq!(handle.await.expect("task").expect("token"), "new-access");
        }
        // Um só POST /token para as dez rejeições do mesmo token.
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[test]
    fn country_code_updates_persist() {
        let (saved, persist) = recorded();
        let tokens = Tokens::new(grant("live", far()), http(), Endpoints::default(), persist);
        assert_eq!(tokens.country_code(), "BR");
        tokens.set_country_code("NO");
        assert_eq!(tokens.country_code(), "NO");
        {
            let saved = saved.lock().expect("saved");
            assert_eq!(saved.len(), 1, "o país novo persiste");
            assert_eq!(saved[0].country_code, "NO");
        }
        // De novo o mesmo país: nada novo a guardar.
        tokens.set_country_code("NO");
        assert_eq!(saved.lock().expect("saved").len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_country_set_during_a_refresh_survives_it() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY).with_delay(Duration::from_millis(100)),
        );
        let (saved, persist) = recorded();
        // Refresh demorado (grant vencido) com o país mudando no meio.
        let tokens = Tokens::new(grant("stale", 1), http(), endpoints(&server), persist);
        let refreshing = {
            let tokens = tokens.clone();
            tokio::spawn(async move { tokens.access_token(None).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        tokens.set_country_code("NO");
        assert_eq!(
            refreshing.await.expect("task").expect("token"),
            "new-access"
        );
        assert_eq!(tokens.country_code(), "NO");
        let saved = saved.lock().expect("saved");
        let last = saved.last().expect("grant do refresh");
        assert_eq!(last.country_code, "NO");
        assert_eq!(last.access_token, "new-access");
    }

    #[tokio::test]
    async fn busy_token_endpoint_keeps_the_grant_and_recovers() {
        let server = TestServer::start().await;
        // Ocupado, depois atende.
        server.on("POST", "/oauth2/token", ScriptedResponse::json(429, "{}"));
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let (_saved, persist) = recorded();
        let tokens = Tokens::new(grant("stale", 1), http(), endpoints(&server), persist);
        // 429 no /token vira rede fora: o grant fica como estava.
        let error = tokens.access_token(None).await.expect_err("ocupado");
        assert!(matches!(error, ApiError::Network(_)), "{error:?}");
        // E a sessão não morreu por isso: a próxima tentativa renova.
        assert_eq!(
            tokens.access_token(None).await.expect("token"),
            "new-access"
        );
    }
}
