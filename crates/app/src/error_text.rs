//! O que a interface diz de um erro do `tidal`: o `Display` dele é para o
//! log (em português); a tela usa o catálogo.

use tidalgpui_tidal::auth::AuthError;
use tidalgpui_tidal::error::ApiError;

use crate::messages;

/// Como começam as mensagens que o `tidal` monta quando não conhece o status
/// e o TIDAL não mandou explicação.
const BARE_STATUS: [&str; 3] = [
    "TIDAL respondeu",
    "o stream respondeu",
    "o upload respondeu",
];

/// O aviso de uma falha da API.
pub fn api_error_text(error: &ApiError) -> String {
    let message = match error {
        ApiError::NotSignedIn => messages::ERROR_NOT_SIGNED_IN,
        ApiError::SignInExpired => messages::ERROR_SIGN_IN_EXPIRED,
        ApiError::RateLimited(_) => messages::ERROR_RATE_LIMITED,
        ApiError::Network(_) => messages::ERROR_NETWORK,
        ApiError::Offline => messages::ERROR_OFFLINE,
        ApiError::Decode(_) => messages::ERROR_DECODE,
        ApiError::StreamProtected => messages::ERROR_PROTECTED,
        // A mesma precedência do `tidal`: o subStatus, o status, o texto que
        // o TIDAL mandou e, por fim, o status puro.
        ApiError::Status {
            status,
            sub_status,
            message,
        } => {
            let bare = BARE_STATUS.iter().any(|start| message.starts_with(start));
            match (sub_status, status) {
                (Some(4010), _) => messages::ERROR_MONTHLY_LIMIT,
                (Some(4032 | 4035), _) => messages::ERROR_COUNTRY,
                (Some(4033), _) => messages::ERROR_SUBSCRIPTION,
                (Some(4005), _) => messages::ERROR_UNAVAILABLE,
                _ if bare => return messages::ERROR_STATUS.fill(&[("status", status)]),
                (_, 404) => messages::ERROR_NOT_FOUND,
                (_, 403) => messages::ERROR_FORBIDDEN,
                _ => return message.clone(),
            }
        }
    };
    message.text().to_string()
}

/// O aviso de uma falha do login.
pub fn auth_error_text(error: &AuthError) -> String {
    match error {
        AuthError::Pending => messages::AUTH_PENDING,
        AuthError::Slow => messages::AUTH_SLOW,
        AuthError::Expired => messages::AUTH_EXPIRED,
        AuthError::Rejected(_) => messages::AUTH_REJECTED,
        AuthError::RateLimited => messages::AUTH_RATE_LIMITED,
        AuthError::Unreachable(_) => messages::NO_CONNECTION,
        AuthError::Cancelled => messages::AUTH_CANCELLED,
        AuthError::NoCode => messages::AUTH_NO_CODE,
    }
    .text()
    .to_string()
}
