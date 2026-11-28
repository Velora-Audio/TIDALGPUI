//! O transporte do produtor de eventos do TIDAL (play report): o coletor
//! `ec.tidal.com` fala SQS `SendMessageBatch` como um form POST — um lote
//! de até dez eventos por requisição.
//!
//! O token viaja DENTRO de cada evento (no atributo `Headers` do form), e
//! não só no cabeçalho `Authorization`: por isso o form é montado pela
//! closure `build`, que recebe o token na hora do envio — e um 401 de token
//! vencido renova uma vez e monta o form de novo com o token novo. Nada
//! daqui loga o form, o token ou a URL completa: só método, caminho fixo,
//! status e milissegundos.

use std::time::Duration;

use crate::api::TidalApi;
use crate::error::ApiError;

/// Tempo-limite de um lote no coletor.
const TIMEOUT: Duration = Duration::from_secs(10);
/// O caminho do lote relativo ao host `ec` dos endpoints. Fixo, sem query:
/// é o que pode aparecer no log.
const EVENT_BATCH_PATH: &str = "api/event-batch";

/// O que o coletor de eventos respondeu: qualquer status vira resposta
/// para o chamador julgar (o corpo é XML SQS) — só erro de rede é erro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventReply {
    pub status: u16,
    pub body: String,
}

/// O 401 é de token (venceu ou não vale) e não de disponibilidade: os
/// mesmos subStatus que o pipeline do `get_json` reconhece (4005 continua
/// sendo disponibilidade). Duplicado aqui de propósito para este módulo
/// não depender do particular do `api.rs`.
fn token_rejected(body: &str) -> bool {
    #[derive(Default, serde::Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Rejection {
        sub_status: Option<u32>,
        user_message: Option<String>,
    }
    let rejection: Rejection = serde_json::from_str(body).unwrap_or_default();
    matches!(
        rejection.sub_status,
        Some(11001 | 11002 | 11003 | 11004 | 11005 | 1001)
    ) || rejection
        .user_message
        .as_deref()
        .is_some_and(|message| message.starts_with("The token has expired"))
}

impl TidalApi {
    /// A conta da sessão: os eventos são por conta e só saem com o token
    /// da conta em que foram tocados.
    pub fn user_id(&self) -> u64 {
        self.tokens().user_id()
    }

    /// O client id OAuth do grant da sessão, para o cabeçalho `client-id`
    /// dos eventos. Nunca logar.
    pub fn client_id(&self) -> String {
        self.tokens().client_id()
    }

    /// Posta um lote de eventos no coletor (`{ec}/api/event-batch`), como
    /// form. `build` recebe o access token e devolve os campos do form —
    /// é ela que coloca o token no atributo `Headers` de cada entrada, sem
    /// que este método (nem o log) veja o form. Um 401 de token vencido
    /// renova o token uma única vez (pelo pipeline existente dos tokens) e
    /// repete o POST com o form refeito.
    pub async fn post_event_batch(
        &self,
        build: impl Fn(&str) -> Vec<(String, String)> + Send,
    ) -> Result<EventReply, ApiError> {
        if let Some(refused) = self.refuse_if_offline() {
            return Err(refused);
        }
        let tokens = self.tokens();
        let url = format!(
            "{}/{}",
            tokens.endpoints().ec.trim_end_matches('/'),
            EVENT_BATCH_PATH
        );
        let mut refreshed = false;
        loop {
            let token = tokens.access_token(None).await?;
            // O form só existe dentro deste laço: o token nunca sai dele.
            let form = build(&token);
            let started = tokio::time::Instant::now();
            let response = tokens
                .http()
                .post(&url)
                .bearer_auth(&token)
                .form(&form)
                .timeout(TIMEOUT)
                .send()
                .await
                .map_err(|error| ApiError::Network(error.without_url().to_string()))?;
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            // Só método, caminho fixo, status e ms: nunca a URL completa
            // nem o corpo (o form carrega o token).
            log::debug!(
                "TIDAL POST /{EVENT_BATCH_PATH} {status} {}ms",
                started.elapsed().as_millis()
            );
            if status == 401 && !refreshed && token_rejected(&body) {
                refreshed = true;
                log::debug!("TIDAL POST /{EVENT_BATCH_PATH} 401 de token; renovando uma vez");
                tokens.access_token(Some(&token)).await?;
                continue;
            }
            return Ok(EventReply { status, body });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    const EXPIRED: &str = r#"{"status":401,"subStatus":11002,"userMessage":"The token has expired. (Expired on time)"}"#;
    const TOKEN_BODY: &str = r#"{"access_token":"new-access","expires_in":3600,"user_id":42,"user":{"countryCode":"BR"}}"#;
    const SQS_OK: &str = r#"<SendMessageBatchResponse xmlns="http://queue.amazonaws.com/doc/2012-11-05/"><SendMessageBatchResult><SendMessageBatchResultEntry><Id>e1</Id><MessageId>m</MessageId></SendMessageBatchResultEntry></SendMessageBatchResult></SendMessageBatchResponse>"#;

    fn form(token: &str) -> Vec<(String, String)> {
        vec![
            (
                "SendMessageBatchRequestEntry.1.Id".to_string(),
                "e1".to_string(),
            ),
            (
                "SendMessageBatchRequestEntry.1.MessageBody".to_string(),
                r#"{"uuid":"e1"}"#.to_string(),
            ),
            (
                "SendMessageBatchRequestEntry.1.MessageAttribute.2.Name".to_string(),
                "Headers".to_string(),
            ),
            (
                "SendMessageBatchRequestEntry.1.MessageAttribute.2.Value.StringValue".to_string(),
                format!(r#"{{"authorization":"{token}"}}"#),
            ),
        ]
    }

    #[tokio::test]
    async fn the_batch_goes_as_form_with_bearer_and_the_token_inside_the_entry() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/ec/api/event-batch",
            ScriptedResponse::json(200, SQS_OK),
        );
        let (_tokens, api) = testing::api(&server);

        let reply = api.post_event_batch(form).await.expect("lote aceito");
        assert_eq!(reply.status, 200);
        assert!(reply.body.contains("SendMessageBatchResultEntry"));

        let posts = server.requests_to("POST", "/ec/api/event-batch");
        assert_eq!(posts.len(), 1);
        let request = &posts[0];
        assert_eq!(request.header("authorization"), Some("Bearer stale-access"));
        assert_eq!(
            request.header("content-type"),
            Some("application/x-www-form-urlencoded")
        );
        let body = request.body_text();
        // Os campos do form chegam url-encoded; o token vai dentro do
        // atributo Headers da entrada, como os SDKs do TIDAL fazem.
        assert!(
            body.contains("SendMessageBatchRequestEntry.1.Id=e1"),
            "{body}"
        );
        assert!(
            body.contains("authorization%22%3A%22stale-access"),
            "token dentro do atributo Headers: {body}"
        );
        assert_eq!(api.user_id(), testing::FIXTURE_USER_ID);
        assert_eq!(api.client_id(), "dev-client");
    }

    #[tokio::test]
    async fn an_expired_401_refreshes_once_and_rebuilds_the_form_with_the_new_token() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/ec/api/event-batch",
            ScriptedResponse::json(401, EXPIRED),
        );
        server.on(
            "POST",
            "/ec/api/event-batch",
            ScriptedResponse::json(200, SQS_OK),
        );
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let (_tokens, api) = testing::api(&server);

        let reply = api.post_event_batch(form).await.expect("depois do refresh");
        assert_eq!(reply.status, 200);

        let posts = server.requests_to("POST", "/ec/api/event-batch");
        assert_eq!(posts.len(), 2, "o lote repetido com o token novo");
        assert_eq!(
            posts[0].header("authorization"),
            Some("Bearer stale-access")
        );
        assert_eq!(posts[1].header("authorization"), Some("Bearer new-access"));
        // O form foi refeito: o atributo Headers carrega o token novo.
        assert!(
            posts[1].body_text().contains("new-access"),
            "form refeito com o token renovado"
        );
        assert_eq!(
            server.requests_to("POST", "/oauth2/token").len(),
            1,
            "um único refresh"
        );
    }

    #[tokio::test]
    async fn a_401_that_is_not_the_token_comes_back_as_a_reply_without_refresh() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/ec/api/event-batch",
            ScriptedResponse::json(401, r#"{"status":401,"subStatus":4005}"#),
        );
        let (_tokens, api) = testing::api(&server);

        let reply = api
            .post_event_batch(form)
            .await
            .expect("resposta, não erro");
        assert_eq!(reply.status, 401);
        assert_eq!(server.requests_to("POST", "/ec/api/event-batch").len(), 1);
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 0);
    }

    #[tokio::test]
    async fn a_second_401_after_the_refresh_comes_back_as_a_reply_not_an_error() {
        // Como no TidalFast: qualquer resposta (até 401) é do chamador
        // julgar; só o refresh recusado vira `SignInExpired`.
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/ec/api/event-batch",
            ScriptedResponse::json(401, EXPIRED),
        );
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, TOKEN_BODY),
        );
        let (_tokens, api) = testing::api(&server);

        let reply = api
            .post_event_batch(form)
            .await
            .expect("o segundo 401 volta como resposta");
        assert_eq!(reply.status, 401);
        assert_eq!(server.requests_to("POST", "/ec/api/event-batch").len(), 2);
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }

    #[tokio::test]
    async fn a_rejected_refresh_is_sign_in_expired() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/ec/api/event-batch",
            ScriptedResponse::json(401, EXPIRED),
        );
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(400, r#"{"status":400,"error":"invalid_grant"}"#),
        );
        let (_tokens, api) = testing::api(&server);

        let error = api
            .post_event_batch(form)
            .await
            .expect_err("refresh recusado");
        assert_eq!(error, ApiError::SignInExpired);
        assert_eq!(server.requests_to("POST", "/ec/api/event-batch").len(), 1);
        assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    }
}
