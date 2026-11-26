//! Os endpoints da conta: a sessão (`v1/sessions`), o usuário logado
//! (`v1/users/{id}`) e a assinatura (`v1/users/{id}/subscription`), cada
//! um convertendo o JSON do TIDAL para os tipos do `model`.

use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

/// Quem está logado, segundo o `v1/sessions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub user_id: u64,
    pub country_code: String,
}

impl TidalApi {
    /// A sessão do token: o usuário e o país da loja. O país aprendido
    /// aqui anota a sessão e persiste.
    pub async fn session(&self) -> Result<SessionInfo, ApiError> {
        let dto: dto::account::SessionDto = self.get_json(Base::V1, "sessions", &[]).await?;
        let info = dto.into_info();
        if !info.country_code.is_empty() {
            self.tokens().set_country_code(&info.country_code);
        }
        Ok(info)
    }

    /// O usuário logado: nome, foto e país da conta.
    pub async fn me(&self) -> Result<model::User, ApiError> {
        let id = self.tokens().user_id();
        let dto: dto::account::UserDto =
            self.get_json(Base::V1, &format!("users/{id}"), &[]).await?;
        Ok(dto.into_user(&self.tokens().country_code()))
    }

    /// A assinatura do usuário logado.
    pub async fn subscription(&self) -> Result<model::Subscription, ApiError> {
        let id = self.tokens().user_id();
        let dto: dto::account::SubscriptionDto = self
            .get_json(Base::V1, &format!("users/{id}/subscription"), &[])
            .await?;
        Ok(dto.into_subscription())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    const SESSIONS: &str = include_str!("../tests/fixtures/sessions.json");
    const USER: &str = include_str!("../tests/fixtures/user.json");
    const SUBSCRIPTION: &str = include_str!("../tests/fixtures/subscription.json");

    #[tokio::test]
    async fn session_fixture_parses() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/sessions", ScriptedResponse::json(200, SESSIONS));
        let (tokens, api) = testing::api(&server);
        let session = api.session().await.expect("sessão");
        assert_eq!(session.user_id, 12_345_678, "userId da fixture");
        assert_eq!(session.country_code, "NO", "countryCode da fixture");
        // O país aprendido em `sessions` anota a sessão.
        assert_eq!(tokens.country_code(), "NO");
        assert_eq!(testing::gets_to(&server, "/v1/sessions").len(), 1);
    }

    #[tokio::test]
    async fn me_fixture_maps_to_user() {
        let server = TestServer::start().await;
        let path = format!("/v1/users/{}", testing::FIXTURE_USER_ID);
        server.on("GET", &path, ScriptedResponse::json(200, USER));
        let (_tokens, api) = testing::api(&server);
        let me = api.me().await.expect("usuário");
        assert_eq!(
            me,
            model::User {
                id: model::UserId(12_345_678),
                name: "Ada Lovelace".into(),
                picture: Some(model::Image("0f0f0f0f-1111-2222-3333-444444444444".into())),
                country_code: "NO".into(),
            }
        );
        assert_eq!(testing::gets_to(&server, &path).len(), 1);
    }

    #[tokio::test]
    async fn subscription_fixture_maps() {
        let server = TestServer::start().await;
        let path = format!("/v1/users/{}/subscription", testing::FIXTURE_USER_ID);
        server.on("GET", &path, ScriptedResponse::json(200, SUBSCRIPTION));
        let (_tokens, api) = testing::api(&server);
        let subscription = api.subscription().await.expect("assinatura");
        assert_eq!(subscription.kind, "HIFI");
        assert_eq!(subscription.status, "ACTIVE");
        assert_eq!(
            subscription.valid_until.as_deref(),
            Some("2026-11-01T00:00:00.000+0000")
        );
        assert_eq!(
            subscription.highest_quality,
            Some(model::AudioQuality::HiResLossless)
        );
        assert_eq!(testing::gets_to(&server, &path).len(), 1);
    }
}
