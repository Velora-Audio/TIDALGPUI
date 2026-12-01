//! Erros da API do TIDAL: estados de sessão, limite de requisições e a
//! resposta de erro convertida em mensagem legível. Nenhuma variante
//! carrega o corpo bruto da resposta, o access token nem segredos.

use std::time::Duration;

/// Falha de uma chamada à API do TIDAL.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    /// Não há sessão: nunca houve grant.
    #[error("sem sessão do TIDAL; faça login")]
    NotSignedIn,
    /// O grant não vale mais; só um novo login resolve.
    #[error("a sessão do TIDAL expirou; faça login de novo")]
    SignInExpired,
    /// O TIDAL respondeu 429 até esgotar as tentativas. O recuo que o
    /// servidor pediu (`Retry-After`), quando ele o disse — a fila de
    /// downloads o honra em vez da escada fixa.
    #[error("o TIDAL está limitando as requisições; aguarde um pouco")]
    RateLimited(Option<Duration>),
    /// O TIDAL respondeu um erro; `message` é legível, sem o corpo bruto.
    #[error("{message}")]
    Status {
        status: u16,
        sub_status: Option<u32>,
        message: String,
    },
    /// A rede falhou (DNS, conexão recusada, resposta cortada no meio).
    #[error("erro de rede: {0}")]
    Network(String),
    /// O modo offline está ligado: nenhuma requisição sai (nem socket é
    /// aberto) — a sessão resolve do que está guardado.
    #[error("Offline mode is on")]
    Offline,
    /// A resposta não decodificou como o tipo esperado.
    #[error("resposta ilegível: {0}")]
    Decode(String),
    /// O manifesto veio protegido (DRM): recusado ANTES de qualquer
    /// download; nunca há descriptografia.
    #[error("a faixa é protegida e não pode ser tocada")]
    StreamProtected,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_reads_well_and_carries_no_secrets() {
        let secret = "segredo-de-teste";
        for error in [
            ApiError::NotSignedIn,
            ApiError::SignInExpired,
            ApiError::RateLimited(None),
            ApiError::Network("conexão recusada".into()),
            ApiError::Offline,
            ApiError::Decode("EOF while parsing".into()),
            ApiError::StreamProtected,
            ApiError::Status {
                status: 404,
                sub_status: None,
                message: "o TIDAL não encontrou isso".into(),
            },
        ] {
            let text = error.to_string();
            assert!(!text.contains(secret), "{text}");
            assert!(!text.contains("token"), "{text}");
            assert!(!text.is_empty());
        }
        // O Debug do enum é derivado: `Status` mostra status e subStatus,
        // nunca o corpo.
        let debug = format!(
            "{:?}",
            ApiError::Status {
                status: 401,
                sub_status: Some(4005),
                message: "mensagem".into()
            }
        );
        assert!(debug.contains("4005"), "{debug}");
    }
}
