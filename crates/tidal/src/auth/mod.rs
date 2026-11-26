//! Login OAuth no TIDAL: device code (RFC 8628), PKCE (o usuário cola a
//! URL de retorno), refresh do grant e logout.
//!
//! Nada aqui imprime segredos: [`TidalGrant`] não implementa `Debug` e os
//! erros carregam só classificações, nunca o corpo do endpoint de token.

mod device;
mod error;
mod grant;
mod pkce;
mod refresh;

pub use device::{DeviceCode, device_poll, device_start};
pub use error::{AuthError, classify};
pub use grant::{TidalGrant, TokenResponse, TokenUser};
pub use pkce::{
    LOGIN_URL, PKCE_REDIRECT_URI, PkceLogin, SCOPES, parse_redirect, pkce_begin, pkce_finish,
};
pub use refresh::{logout, refresh};

use std::time::{SystemTime, UNIX_EPOCH};

/// Unix segundos agora.
pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

/// POST de form no endpoint de token. Na resposta de erro, devolve a
/// classificação sem devolver o corpo (que pode conter segredos).
pub(crate) async fn post_token(
    http: &reqwest::Client,
    url: &str,
    form: &[(&str, String)],
) -> Result<TokenResponse, AuthError> {
    let response = http
        .post(url)
        .form(form)
        .send()
        .await
        .map_err(|error| AuthError::Unreachable(error.without_url().to_string()))?;
    let status = response.status().as_u16();
    let text = response.text().await.unwrap_or_default();
    if (200..300).contains(&status) {
        return serde_json::from_str(&text)
            .map_err(|_| AuthError::Unreachable("resposta de token ilegível".to_string()));
    }
    Err(classify(status, error::error_code(&text).as_deref()))
}
