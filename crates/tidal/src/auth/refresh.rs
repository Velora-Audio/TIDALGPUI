//! Refresh do grant e logout no TIDAL.

use crate::auth::{AuthError, SCOPES, TidalGrant, now_secs, post_token};
use crate::config::{ClientConfig, Endpoints};

/// Renova o access token do grant com o mesmo client_id (e secret, se
/// houver) que o mintou. 429/`slow_down` viram `Unreachable` para o grant
/// ser mantido: um endpoint ocupado não diz nada sobre a sessão.
pub async fn refresh(
    http: &reqwest::Client,
    ep: &Endpoints,
    grant: &TidalGrant,
) -> Result<TidalGrant, AuthError> {
    let cfg = ClientConfig {
        flow: grant.flow,
        client_id: grant.client_id.clone(),
        client_secret: grant.client_secret.clone(),
    };
    let mut form: Vec<(&str, String)> = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", grant.refresh_token.clone()),
        ("scope", SCOPES.to_string()),
        ("client_id", cfg.client_id.clone()),
    ];
    if !cfg.client_secret.is_empty() {
        form.push(("client_secret", cfg.client_secret.clone()));
    }
    if !grant.client_unique_key.is_empty() {
        form.push(("client_unique_key", grant.client_unique_key.clone()));
    }
    let resp = match post_token(http, &format!("{}/token", ep.auth), &form).await {
        Ok(resp) => resp,
        Err(AuthError::RateLimited) | Err(AuthError::Slow) => {
            return Err(AuthError::Unreachable(
                "o endpoint de token está ocupado".to_string(),
            ));
        }
        Err(error) => return Err(error),
    };
    Ok(TidalGrant::from_response(
        Some(grant),
        &cfg,
        resp,
        now_secs(),
    ))
}

/// Encerra a sessão no TIDAL (`POST {v1}/logout` com Bearer). Esforço
/// melhor: erros são ignorados, o grant local é apagado de qualquer jeito.
pub async fn logout(http: &reqwest::Client, ep: &Endpoints, access_token: &str) {
    let _ = http
        .post(format!("{}/logout", ep.v1))
        .bearer_auth(access_token)
        .send()
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Flow;
    use crate::test_server::{ScriptedResponse, TestServer};

    fn grant() -> TidalGrant {
        TidalGrant {
            flow: Flow::Device,
            client_id: "dev-client".into(),
            client_secret: "dev-secret".into(),
            access_token: "old-access".into(),
            refresh_token: "old-refresh".into(),
            expires_at: 1,
            user_id: 42,
            country_code: "BR".into(),
            client_unique_key: String::new(),
            scope: "r_usr".into(),
        }
    }

    fn auth_endpoints(server: &TestServer) -> Endpoints {
        Endpoints {
            auth: format!("{}/oauth2", server.base_url()),
            ..Endpoints::default()
        }
    }

    #[tokio::test]
    async fn refresh_keeps_refresh_token_when_omitted() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(
                200,
                r#"{"access_token":"new-access","expires_in":3600,"user_id":42,"user":{"countryCode":"BR"}}"#,
            ),
        );
        let next = refresh(&reqwest::Client::new(), &auth_endpoints(&server), &grant())
            .await
            .expect("refresh");
        assert_eq!(next.access_token, "new-access");
        assert_eq!(next.refresh_token, "old-refresh");
        assert_eq!(next.user_id, 42);
        assert_eq!(next.country_code, "BR");
        assert_eq!(next.scope, "r_usr");
        assert_eq!(next.client_id, "dev-client");
        assert!(next.expires_at > 3_000);
        assert!(next.valid());

        let requests = server.requests_to("POST", "/oauth2/token");
        assert_eq!(requests.len(), 1);
        let body = requests[0].body_text();
        assert!(body.contains("grant_type=refresh_token"), "{body}");
        assert!(body.contains("refresh_token=old-refresh"), "{body}");
        assert!(body.contains("client_id=dev-client"), "{body}");
        assert!(body.contains("client_secret=dev-secret"), "{body}");
    }

    #[tokio::test]
    async fn refresh_invalid_grant_is_rejected() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(
                400,
                r#"{"status":400,"error":"invalid_grant","error_description":"revogado"}"#,
            ),
        );
        let error = refresh(&reqwest::Client::new(), &auth_endpoints(&server), &grant())
            .await
            .err()
            .expect("invalid_grant");
        assert_eq!(
            error,
            AuthError::Rejected("a sessão expirou ou foi revogada".to_string())
        );
    }

    #[tokio::test]
    async fn refresh_busy_keeps_grant() {
        for (status, body) in [
            (429u16, "{}".to_string()),
            (400, r#"{"error":"slow_down"}"#.to_string()),
        ] {
            let server = TestServer::start().await;
            server.on(
                "POST",
                "/oauth2/token",
                ScriptedResponse::json(status, &body),
            );
            let error = refresh(&reqwest::Client::new(), &auth_endpoints(&server), &grant())
                .await
                .err()
                .expect("ocupado");
            assert!(
                matches!(error, AuthError::Unreachable(_)),
                "HTTP {status}: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn logout_posts_bearer_and_ignores_errors() {
        let server = TestServer::start().await;
        server.on("POST", "/v1/logout", ScriptedResponse::json(200, "{}"));
        let ep = Endpoints {
            v1: format!("{}/v1", server.base_url()),
            ..Endpoints::default()
        };
        logout(&reqwest::Client::new(), &ep, "token-de-teste").await;
        let requests = server.requests_to("POST", "/v1/logout");
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].header("authorization"),
            Some("Bearer token-de-teste")
        );

        // Erro do servidor não pode panicar nem falhar.
        let failing = TestServer::start().await;
        failing.on("POST", "/v1/logout", ScriptedResponse::json(500, "boom"));
        let ep = Endpoints {
            v1: format!("{}/v1", failing.base_url()),
            ..Endpoints::default()
        };
        logout(&reqwest::Client::new(), &ep, "token-de-teste").await;
        assert_eq!(failing.requests_to("POST", "/v1/logout").len(), 1);
    }
}
