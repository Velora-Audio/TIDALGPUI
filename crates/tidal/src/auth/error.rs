//! Classificação dos erros do endpoint OAuth (tidal-api.md §1). As
//! mensagens nunca carregam o corpo da resposta nem segredos.

/// Erro de login/refresh/logout.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// O dispositivo ainda não foi aprovado; continue sondando.
    #[error("a autorização ainda está pendente")]
    Pending,
    /// Sonde rápido demais; desacelere.
    #[error("vá mais devagar; tente de novo em instantes")]
    Slow,
    /// O código expirou antes da aprovação.
    #[error("o código de login expirou; comece de novo")]
    Expired,
    /// O TIDAL recusou; só um novo login resolve.
    #[error("recusado: {0}")]
    Rejected(String),
    /// HTTP 429: muitas tentativas.
    #[error("muitas tentativas; aguarde um pouco e tente de novo")]
    RateLimited,
    /// Rede/endpoint falhou; um grant guardado pode continuar válido.
    #[error("TIDAL inacessível: {0}")]
    Unreachable(String),
    /// Login cancelado pelo usuário.
    #[error("login cancelado")]
    Cancelled,
    /// A URL colada não traz um código.
    #[error(
        "esse endereço não tem código de login; cole o endereço inteiro que o TIDAL mostrou depois do login"
    )]
    NoCode,
}

/// Classifica uma resposta de erro do endpoint OAuth pelo status e pelo
/// campo `error` do corpo, se houver (tidal-api.md §1).
pub fn classify(status: u16, error: Option<&str>) -> AuthError {
    if status == 429 {
        return AuthError::RateLimited;
    }
    match error {
        Some("authorization_pending") => return AuthError::Pending,
        Some("slow_down") => return AuthError::Slow,
        Some("expired_token") => return AuthError::Expired,
        Some("invalid_grant") => {
            return AuthError::Rejected("a sessão expirou ou foi revogada".to_string());
        }
        Some("invalid_client" | "unauthorized_client") => {
            return AuthError::Rejected(
                "confira o client id do TIDAL nas configurações".to_string(),
            );
        }
        Some("access_denied") => return AuthError::Rejected("o login foi recusado".to_string()),
        _ => {}
    }
    match status {
        // 408 e 5xx (e qualquer coisa fora de 4xx) não dizem nada sobre o
        // grant: endpoint inacessível.
        408 => AuthError::Unreachable(format!("HTTP {status}")),
        400..=499 => AuthError::Rejected("faça login novamente".to_string()),
        _ => AuthError::Unreachable(format!("HTTP {status}")),
    }
}

/// O campo `error` de um corpo JSON de erro, se houver.
pub(crate) fn error_code(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("error")
                .and_then(|e| e.as_str())
                .map(str::to_owned)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_maps_oauth_errors() {
        assert_eq!(
            classify(400, Some("authorization_pending")),
            AuthError::Pending
        );
        assert_eq!(classify(400, Some("slow_down")), AuthError::Slow);
        assert_eq!(classify(400, Some("expired_token")), AuthError::Expired);
        assert_eq!(
            classify(400, Some("invalid_grant")),
            AuthError::Rejected("a sessão expirou ou foi revogada".to_string())
        );
        assert_eq!(
            classify(401, Some("invalid_client")),
            AuthError::Rejected("confira o client id do TIDAL nas configurações".to_string())
        );
        assert_eq!(
            classify(400, Some("unauthorized_client")),
            AuthError::Rejected("confira o client id do TIDAL nas configurações".to_string())
        );
        assert!(matches!(
            classify(400, Some("access_denied")),
            AuthError::Rejected(_)
        ));
        assert_eq!(classify(429, None), AuthError::RateLimited);
        assert_eq!(classify(429, Some("slow_down")), AuthError::RateLimited);
        assert!(matches!(classify(408, None), AuthError::Unreachable(_)));
        assert!(matches!(classify(500, None), AuthError::Unreachable(_)));
        assert!(matches!(
            classify(503, Some("x")),
            AuthError::Unreachable(_)
        ));
        // Outro 4xx é recusa.
        assert!(matches!(classify(404, None), AuthError::Rejected(_)));
        assert!(matches!(
            classify(400, Some("invalid_request")),
            AuthError::Rejected(_)
        ));
    }

    #[test]
    fn error_code_reads_the_json_error_field() {
        assert_eq!(
            error_code(r#"{"status":400,"error":"invalid_grant","error_description":"x"}"#)
                .as_deref(),
            Some("invalid_grant")
        );
        assert_eq!(error_code("não é json"), None);
        assert_eq!(error_code(r#"{"error":42}"#), None);
    }

    #[test]
    fn error_messages_carry_no_secrets() {
        let error = classify(400, Some("invalid_grant"));
        let text = error.to_string();
        assert!(!text.contains("error_description"), "{text}");
        assert!(!text.contains("token"), "{text}");
    }
}
