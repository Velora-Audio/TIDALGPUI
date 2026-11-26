//! Login PKCE: o app abre a página do TIDAL no navegador, o usuário faz
//! login e cola o endereço final de volta (o redirect é uma página do
//! próprio TIDAL, então não dá para ouvir em loopback).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::auth::{AuthError, TidalGrant};
use crate::config::{ClientConfig, Endpoints};

/// Página de login do TIDAL no navegador.
pub const LOGIN_URL: &str = "https://login.tidal.com/authorize";
/// Para onde o TIDAL manda o navegador após o login PKCE.
pub const PKCE_REDIRECT_URI: &str = "https://tidal.com/android/login/auth";
/// Escopos que o app pede.
pub const SCOPES: &str = "r_usr w_usr w_sub";

/// Um login PKCE iniciado: abra `url` no navegador e cole o endereço final.
#[derive(Clone)]
pub struct PkceLogin {
    pub url: String,
    verifier: String,
    client_unique_key: String,
}

impl std::fmt::Debug for PkceLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A URL leva client_id, client_unique_key e o desafio; o verifier
        // nem aparece. Nada disso sai no Debug.
        f.debug_struct("PkceLogin").finish_non_exhaustive()
    }
}

/// Desafio S256 do verifier (RFC 7636).
fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Percent-encoding de um componente de query/form.
fn encode_component(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

/// Inicia o login PKCE: verifier aleatório de 32 bytes em base64url sem
/// padding, desafio S256, `client_unique_key` de 16 hex e a URL de
/// autorização.
pub fn pkce_begin(cfg: &ClientConfig) -> PkceLogin {
    let mut verifier_bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut verifier_bytes);
    let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let challenge = pkce_challenge(&verifier);
    let mut key_bytes = [0u8; 8];
    rand::rng().fill_bytes(&mut key_bytes);
    let client_unique_key = format!("{:016x}", u64::from_le_bytes(key_bytes));
    let url = format!(
        "{LOGIN_URL}?response_type=code&redirect_uri={}&client_id={}&lang=EN&appMode=android&client_unique_key={client_unique_key}&code_challenge={challenge}&code_challenge_method=S256&restrict_signup=true",
        encode_component(PKCE_REDIRECT_URI),
        encode_component(&cfg.client_id),
    );
    PkceLogin {
        url,
        verifier,
        client_unique_key,
    }
}

/// O código de autorização na URL colada (ou o código puro, copiado
/// sozinho).
pub fn parse_redirect(input: &str) -> Result<String, AuthError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(AuthError::NoCode);
    }
    if !input.contains('?') {
        // Código puro, copiado sozinho.
        if input.contains(['/', ':', ' ', '&', '=']) {
            return Err(AuthError::NoCode);
        }
        return Ok(input.to_string());
    }
    let query = input.split_once('?').map(|(_, q)| q).unwrap_or(input);
    let query = query.split('#').next().unwrap_or_default();
    let mut code = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "error" => {
                return Err(AuthError::Rejected(
                    "o login foi recusado no navegador".to_string(),
                ));
            }
            "code" if !value.is_empty() => code = Some(value.into_owned()),
            _ => {}
        }
    }
    code.ok_or(AuthError::NoCode)
}

/// Troca o código colado por um grant, enviando o verifier e sem secret
/// (cliente público).
pub async fn pkce_finish(
    http: &reqwest::Client,
    ep: &Endpoints,
    cfg: &ClientConfig,
    login: &PkceLogin,
    code: &str,
) -> Result<TidalGrant, AuthError> {
    let form: [(&str, String); 7] = [
        ("code", code.to_string()),
        ("grant_type", "authorization_code".to_string()),
        ("redirect_uri", PKCE_REDIRECT_URI.to_string()),
        ("scope", SCOPES.to_string()),
        ("code_verifier", login.verifier.clone()),
        ("client_unique_key", login.client_unique_key.clone()),
        ("client_id", cfg.client_id.clone()),
    ];
    let resp = super::post_token(http, &format!("{}/token", ep.auth), &form).await?;
    let mut grant = TidalGrant::from_response(None, cfg, resp, super::now_secs());
    grant.client_unique_key = login.client_unique_key.clone();
    Ok(grant)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Flow;
    use crate::test_server::{ScriptedResponse, TestServer};

    fn cfg() -> ClientConfig {
        ClientConfig {
            flow: Flow::Pkce,
            client_id: "pkce-client".into(),
            client_secret: String::new(),
        }
    }

    #[test]
    fn pkce_challenge_matches_rfc7636() {
        // Vetor do apêndice B da RFC 7636.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn pkce_url_has_challenge_and_no_scope() {
        let login = pkce_begin(&cfg());
        assert!(
            login.url.starts_with(
                "https://login.tidal.com/authorize?response_type=code&redirect_uri=https%3A%2F%2Ftidal.com%2Fandroid%2Flogin%2Fauth&client_id=pkce-client&"
            ),
            "{}",
            login.url
        );
        assert!(
            login.url.contains("lang=EN&appMode=android"),
            "{}",
            login.url
        );
        assert!(
            login
                .url
                .contains(&format!("client_unique_key={}", login.client_unique_key)),
            "{}",
            login.url
        );
        assert_eq!(login.client_unique_key.len(), 16);
        assert!(
            login.url.contains(&format!(
                "code_challenge={}",
                pkce_challenge(&login.verifier)
            )),
            "{}",
            login.url
        );
        assert!(
            login.url.contains("code_challenge_method=S256"),
            "{}",
            login.url
        );
        assert!(login.url.contains("restrict_signup=true"), "{}", login.url);
        assert!(!login.url.contains("scope"), "{}", login.url);
        assert_eq!(login.verifier.len(), 43);
        assert!(
            login
                .verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
    }

    #[test]
    fn parse_redirect_extracts_code() {
        assert_eq!(
            parse_redirect("https://tidal.com/android/login/auth?code=abc%2Fdef&state=na").unwrap(),
            "abc/def"
        );
        assert_eq!(
            parse_redirect("https://tidal.com/android/login/auth?state=na&code=x+y").unwrap(),
            "x y"
        );
    }

    #[test]
    fn parse_redirect_accepts_bare_code() {
        assert_eq!(parse_redirect("  rawcode123  ").unwrap(), "rawcode123");
    }

    #[test]
    fn parse_redirect_error_is_rejected() {
        assert!(matches!(
            parse_redirect("https://tidal.com/android/login/auth?error=access_denied"),
            Err(AuthError::Rejected(_))
        ));
    }

    #[test]
    fn parse_redirect_empty_is_no_code() {
        assert_eq!(parse_redirect(""), Err(AuthError::NoCode));
        assert_eq!(parse_redirect("   "), Err(AuthError::NoCode));
        assert_eq!(
            parse_redirect("https://tidal.com/android/login/auth"),
            Err(AuthError::NoCode)
        );
    }

    #[tokio::test]
    async fn pkce_finish_posts_verifier_without_secret() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(
                200,
                r#"{"access_token":"pkce-access","refresh_token":"pkce-refresh","expires_in":3600,"token_type":"Bearer","scope":"r_usr w_usr w_sub","user_id":42,"user":{"userId":42,"countryCode":"BR"}}"#,
            ),
        );
        let ep = Endpoints {
            auth: format!("{}/oauth2", server.base_url()),
            ..Endpoints::default()
        };
        let cfg = cfg();
        let login = pkce_begin(&cfg);
        let grant = pkce_finish(&reqwest::Client::new(), &ep, &cfg, &login, "o-codigo")
            .await
            .expect("grant");
        assert_eq!(grant.access_token, "pkce-access");
        assert_eq!(grant.refresh_token, "pkce-refresh");
        assert_eq!(grant.user_id, 42);
        assert_eq!(grant.country_code, "BR");
        assert_eq!(grant.client_unique_key, login.client_unique_key);
        assert!(grant.valid());

        let requests = server.requests_to("POST", "/oauth2/token");
        assert_eq!(requests.len(), 1);
        let body = requests[0].body_text();
        assert!(body.contains("code=o-codigo"), "{body}");
        assert!(body.contains("grant_type=authorization_code"), "{body}");
        assert!(
            body.contains("redirect_uri=https%3A%2F%2Ftidal.com%2Fandroid%2Flogin%2Fauth"),
            "{body}"
        );
        assert!(body.contains("scope=r_usr+w_usr+w_sub"), "{body}");
        assert!(
            body.contains(&format!("code_verifier={}", login.verifier)),
            "{body}"
        );
        assert!(
            body.contains(&format!("client_unique_key={}", login.client_unique_key)),
            "{body}"
        );
        assert!(body.contains("client_id=pkce-client"), "{body}");
        assert!(!body.contains("client_secret"), "{body}");
    }
}
