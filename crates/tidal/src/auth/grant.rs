//! O grant do TIDAL e a resposta do endpoint de token.

use serde::{Deserialize, Serialize};

use crate::config::{ClientConfig, Flow};

/// O grant do TIDAL, serializado só dentro do cofre do sistema.
/// Deliberadamente sem `Debug`: carrega tokens utilizáveis.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TidalGrant {
    pub flow: Flow,
    pub client_id: String,
    /// Secret do client_id na hora do login, preciso no refresh. Vazio no
    /// fluxo PKCE (cliente público).
    #[serde(default)]
    pub client_secret: String,
    pub access_token: String,
    pub refresh_token: String,
    /// Unix segundos; 0 quando o TIDAL não disse.
    pub expires_at: u64,
    pub user_id: u64,
    /// País da loja da conta, mandado em toda requisição de catálogo.
    #[serde(default)]
    pub country_code: String,
    /// O `client_unique_key` do PKCE, guardado para o refresh.
    #[serde(default)]
    pub client_unique_key: String,
    #[serde(default)]
    pub scope: String,
}

impl TidalGrant {
    /// Grant utilizável: client, refresh token e usuário presentes.
    pub fn valid(&self) -> bool {
        !self.client_id.is_empty() && !self.refresh_token.is_empty() && self.user_id != 0
    }

    /// Refresh antecipado: 5 minutos antes de vencer.
    pub fn needs_refresh(&self, now: u64) -> bool {
        now + 300 >= self.expires_at
    }

    /// Grant a partir de uma resposta de token. A resposta de refresh
    /// costuma omitir refresh token, user e scope; `prev` repõe os
    /// anteriores.
    pub fn from_response(
        prev: Option<&TidalGrant>,
        cfg: &ClientConfig,
        resp: TokenResponse,
        now: u64,
    ) -> TidalGrant {
        let refresh_token = resp
            .refresh_token
            .filter(|token| !token.is_empty())
            .or_else(|| prev.map(|grant| grant.refresh_token.clone()))
            .unwrap_or_default();
        let user_id = resp
            .user_id
            .or(resp.user.as_ref().and_then(|user| user.user_id))
            .or_else(|| prev.map(|grant| grant.user_id))
            .unwrap_or(0);
        let country_code = resp
            .user
            .as_ref()
            .and_then(|user| user.country_code.clone())
            .filter(|code| !code.is_empty())
            .or_else(|| prev.map(|grant| grant.country_code.clone()))
            .unwrap_or_default();
        TidalGrant {
            flow: cfg.flow,
            client_id: cfg.client_id.clone(),
            client_secret: cfg.client_secret.clone(),
            access_token: resp.access_token,
            refresh_token,
            expires_at: resp.expires_in.map_or(0, |seconds| now + seconds),
            user_id,
            country_code,
            client_unique_key: prev
                .map(|grant| grant.client_unique_key.clone())
                .unwrap_or_default(),
            scope: resp
                .scope
                .or_else(|| prev.map(|grant| grant.scope.clone()))
                .unwrap_or_default(),
        }
    }
}

/// Resposta do endpoint de token (`auth.tidal.com/v1/oauth2/token`).
/// Sem `Debug` de propósito: carrega access/refresh token.
#[derive(Clone, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub user_id: Option<u64>,
    #[serde(default)]
    pub user: Option<TokenUser>,
}

/// O objeto `user` dentro da resposta de token. Sem `Debug`: no TIDAL real
/// traz e-mail e afins.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUser {
    #[serde(default)]
    pub user_id: Option<u64>,
    #[serde(default)]
    pub country_code: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant() -> TidalGrant {
        TidalGrant {
            flow: Flow::Device,
            client_id: "c".into(),
            client_secret: "s".into(),
            access_token: "a".into(),
            refresh_token: "r".into(),
            expires_at: 1000,
            user_id: 7,
            country_code: "BR".into(),
            client_unique_key: "k".into(),
            scope: "r_usr".into(),
        }
    }

    fn cfg() -> ClientConfig {
        ClientConfig {
            flow: Flow::Device,
            client_id: "c".into(),
            client_secret: "s".into(),
        }
    }

    #[test]
    fn valid_requires_client_refresh_token_and_user() {
        assert!(grant().valid());
        let mut no_client = grant();
        no_client.client_id.clear();
        assert!(!no_client.valid());
        let mut no_refresh = grant();
        no_refresh.refresh_token.clear();
        assert!(!no_refresh.valid());
        let mut no_user = grant();
        no_user.user_id = 0;
        assert!(!no_user.valid());
    }

    #[test]
    fn needs_refresh_uses_a_five_minute_margin() {
        let grant = grant();
        assert!(!grant.needs_refresh(699)); // 699 + 300 < 1000
        assert!(grant.needs_refresh(700)); // 700 + 300 >= 1000
        assert!(grant.needs_refresh(5000));
    }

    #[test]
    fn from_response_keeps_previous_fields_when_omitted() {
        let prev = grant();
        let resp: TokenResponse =
            serde_json::from_str(r#"{"access_token":"a2","expires_in":3600}"#).unwrap();
        let next = TidalGrant::from_response(Some(&prev), &cfg(), resp, 10_000);
        assert_eq!(next.access_token, "a2");
        assert_eq!(next.refresh_token, "r");
        assert_eq!(next.user_id, 7);
        assert_eq!(next.country_code, "BR");
        assert_eq!(next.scope, "r_usr");
        assert_eq!(next.client_unique_key, "k");
        assert_eq!(next.expires_at, 13_600);
        assert_eq!(next.flow, Flow::Device);
        assert_eq!(next.client_id, "c");
        assert_eq!(next.client_secret, "s");
    }

    #[test]
    fn from_response_reads_the_user_object() {
        let pkce_cfg = ClientConfig {
            flow: Flow::Pkce,
            client_id: "p".into(),
            client_secret: String::new(),
        };
        let resp: TokenResponse = serde_json::from_str(
            r#"{"access_token":"a","refresh_token":"r2","expires_in":60,"scope":"r_usr w_usr w_sub","user":{"userId":42,"countryCode":"NO"}}"#,
        )
        .unwrap();
        let grant = TidalGrant::from_response(None, &pkce_cfg, resp, 1_000);
        assert_eq!(grant.user_id, 42);
        assert_eq!(grant.country_code, "NO");
        assert_eq!(grant.refresh_token, "r2");
        assert_eq!(grant.scope, "r_usr w_usr w_sub");
        assert_eq!(grant.expires_at, 1_060);
        assert_eq!(grant.flow, Flow::Pkce);
        assert!(grant.valid());
    }

    #[test]
    fn a_top_level_user_id_also_counts() {
        let resp: TokenResponse =
            serde_json::from_str(r#"{"access_token":"a","refresh_token":"r","user_id":9}"#)
                .unwrap();
        let grant = TidalGrant::from_response(None, &cfg(), resp, 0);
        assert_eq!(grant.user_id, 9);
    }
}
