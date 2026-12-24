//! Conta last.fm: sessão e segredo da API no cofre do sistema (o
//! `SecretStore` injetado da sessão TIDAL), com toda leitura/escrita
//! fora das threads do runtime (`spawn_blocking`; o cofre pode bloquear).
//!
//! A chave pública vai no `settings.lastfm_key`; o segredo e a sessão
//! nunca saem do cofre e nunca aparecem em erro, log, `Debug` ou
//! `Display`.

use std::sync::Arc;
use std::time::Duration;

use desktop_platform::secrets::SecretStore;
use tidalgpui_lastfm::{LastFmClient, LastFmError, LastFmSessionData};

/// Entrada da sessão no cofre do sistema.
pub const SESSION_ENTRY: &str = "lastfm_session";
/// Entrada do segredo da API (só no cofre, nunca no settings).
const SECRET_ENTRY: &str = "lastfm_secret";

/// Guarda a sessão no cofre; `false` quando o cofre falhou.
pub fn save_session_in(store: &dyn SecretStore, session: &LastFmSessionData) -> bool {
    let json = serde_json::to_string(session).unwrap_or_default();
    if json.is_empty() {
        return false;
    }
    if store.save(SESSION_ENTRY, &json).is_err() {
        log::warn!("last.fm: não foi possível guardar a sessão");
        return false;
    }
    true
}

/// Lê a sessão do cofre; `None` quando ausente ou ilegível.
pub fn load_session_in(store: &dyn SecretStore) -> Option<LastFmSessionData> {
    let json = store.load(SESSION_ENTRY).ok()??;
    serde_json::from_str(&json).ok()
}

/// Apaga a sessão do cofre (apagar o que não existe é `Ok`).
pub fn clear_session_in(store: &dyn SecretStore) {
    if store.delete(SESSION_ENTRY).is_err() {
        log::warn!("last.fm: não foi possível apagar a sessão");
    }
}

/// Guarda o segredo da API no cofre; `false` quando o cofre falhou.
pub fn save_secret_in(store: &dyn SecretStore, secret: &str) -> bool {
    if secret.is_empty() {
        return false;
    }
    if store.save(SECRET_ENTRY, secret).is_err() {
        log::warn!("last.fm: não foi possível guardar o segredo");
        return false;
    }
    true
}

/// Lê o segredo da API do cofre; `None` quando ausente.
pub fn load_secret_in(store: &dyn SecretStore) -> Option<String> {
    store.load(SECRET_ENTRY).ok()?
}

/// Apaga o segredo da API do cofre.
pub fn clear_secret_in(store: &dyn SecretStore) {
    if store.delete(SECRET_ENTRY).is_err() {
        log::warn!("last.fm: não foi possível apagar o segredo");
    }
}

/// Lê a sessão do cofre fora das threads do runtime.
pub async fn load_session(store: Arc<dyn SecretStore>) -> Option<LastFmSessionData> {
    tokio::task::spawn_blocking(move || load_session_in(&*store))
        .await
        .ok()
        .flatten()
}

/// Guarda a sessão no cofre fora das threads do runtime.
pub async fn save_session(store: Arc<dyn SecretStore>, session: LastFmSessionData) -> bool {
    tokio::task::spawn_blocking(move || save_session_in(&*store, &session))
        .await
        .unwrap_or(false)
}

/// Apaga a sessão do cofre fora das threads do runtime.
pub async fn clear_session(store: Arc<dyn SecretStore>) {
    let _ = tokio::task::spawn_blocking(move || clear_session_in(&*store)).await;
}

/// Lê o segredo da API do cofre fora das threads do runtime.
pub async fn load_secret(store: Arc<dyn SecretStore>) -> Option<String> {
    tokio::task::spawn_blocking(move || load_secret_in(&*store))
        .await
        .ok()
        .flatten()
}

/// Guarda o segredo da API no cofre fora das threads do runtime.
pub async fn save_secret(store: Arc<dyn SecretStore>, secret: String) -> bool {
    tokio::task::spawn_blocking(move || save_secret_in(&*store, &secret))
        .await
        .unwrap_or(false)
}

/// Apaga o segredo da API do cofre fora das threads do runtime.
pub async fn clear_secret(store: Arc<dyn SecretStore>) {
    let _ = tokio::task::spawn_blocking(move || clear_secret_in(&*store)).await;
}

/// Monta o cliente com a chave do settings e o segredo do cofre;
/// `None` quando falta qualquer um dos dois. O player usa a variante
/// com o segredo já lido do cofre ([`client_from_parts_with_secret`]);
/// esta fica para os testes do cofre em memória.
#[allow(dead_code)] // só os testes do cofre usam
pub fn client_from_parts(key: &str, store: &dyn SecretStore) -> Option<LastFmClient> {
    client_from_parts_with_secret(key, load_secret_in(store))
}

/// Monta o cliente com a chave e o segredo já lido do cofre.
pub fn client_from_parts_with_secret(key: &str, secret: Option<String>) -> Option<LastFmClient> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    let secret = secret?;
    if secret.is_empty() {
        return None;
    }
    Some(LastFmClient::new(key, secret))
}

/// Passo 1 do login: pede o token e devolve `(token, url)` para o
/// usuário autorizar no navegador.
pub async fn begin_login(client: &LastFmClient) -> Result<(String, String), LastFmError> {
    let token = client.get_token().await?;
    let url = client.auth_page(&token);
    Ok((token, url))
}

/// Passo 2 do login: espera o usuário autorizar o token (sonda a cada
/// 5 s; o chamador limita o total — 300 s). O erro 14 ("token ainda
/// não autorizado") não é erro: é só esperar mais.
pub async fn wait_session(
    client: &LastFmClient,
    token: &str,
) -> Result<LastFmSessionData, LastFmError> {
    wait_session_with_poll(client, token, Duration::from_secs(5)).await
}

/// O laço do passo 2 com o intervalo de sonda dado (os testes usam
/// milissegundos; produção, 5 s via [`wait_session`]).
async fn wait_session_with_poll(
    client: &LastFmClient,
    token: &str,
    poll: Duration,
) -> Result<LastFmSessionData, LastFmError> {
    loop {
        match client.get_session(token).await {
            Ok(session) => return Ok(session),
            Err(LastFmError::Api { code: 14, .. }) => {}
            Err(outro) => return Err(outro),
        }
        tokio::time::sleep(poll).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use desktop_platform::secrets::MemoryStore;

    #[test]
    fn session_roundtrip_in_memory_store() {
        let store = MemoryStore::default();
        assert!(load_session_in(&store).is_none());
        let session = LastFmSessionData::new("ouvinte", "sessao-abc");
        assert!(save_session_in(&store, &session));
        assert_eq!(load_session_in(&store), Some(session));
        clear_session_in(&store);
        assert!(load_session_in(&store).is_none());
        // Limpar de novo é Ok.
        clear_session_in(&store);
    }

    #[test]
    fn secret_roundtrip_in_memory_store() {
        let store = MemoryStore::default();
        assert!(load_secret_in(&store).is_none());
        assert!(!save_secret_in(&store, ""));
        assert!(save_secret_in(&store, "segredo-abc"));
        assert_eq!(load_secret_in(&store).as_deref(), Some("segredo-abc"));
        clear_secret_in(&store);
        assert!(load_secret_in(&store).is_none());
    }

    #[test]
    fn client_needs_key_and_secret() {
        let store = MemoryStore::default();
        assert!(client_from_parts("", &store).is_none());
        assert!(client_from_parts("chave", &store).is_none());
        assert!(save_secret_in(&store, "segredo"));
        assert!(client_from_parts("", &store).is_none());
        assert!(client_from_parts("chave", &store).is_some());
    }

    #[test]
    fn corrupt_session_json_yields_none() {
        let store = MemoryStore::default();
        store.save(SESSION_ENTRY, "{isto nao e json}").unwrap();
        assert!(load_session_in(&store).is_none());
    }

    /// Servidor HTTP mínimo em 127.0.0.1: responde o roteiro
    /// `(status, corpo)` na ordem (o último se repete).
    async fn roteiro(base: Vec<(&str, &str)>) -> String {
        use std::collections::VecDeque;
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let fila: Arc<Mutex<VecDeque<(String, String)>>> = Arc::new(Mutex::new(
            base.into_iter()
                .map(|(status, corpo)| (status.to_string(), corpo.to_string()))
                .collect(),
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let fila = fila.clone();
                tokio::spawn(async move {
                    let mut pedido = vec![0u8; 65536];
                    let _ = socket.read(&mut pedido).await;
                    let (status, corpo) = fila.lock().unwrap().pop_front().unwrap_or_else(|| {
                        (
                            "200 OK".to_string(),
                            r#"{"session":{"name":"ouvinte","key":"sess-1"}}"#.to_string(),
                        )
                    });
                    let resposta = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{corpo}",
                        corpo.len()
                    );
                    let _ = socket.write_all(resposta.as_bytes()).await;
                });
            }
        });
        url
    }

    /// O erro 14 (token ainda não autorizado, com status 403) não é
    /// erro: o poll sonda de novo e pega a sessão quando ela chega.
    #[tokio::test]
    async fn wait_session_polls_past_error_14() {
        let base = roteiro(vec![
            (
                "403 Forbidden",
                r#"{"error":14,"message":"Token not authorized yet"}"#,
            ),
            ("200 OK", r#"{"session":{"name":"ouvinte","key":"sess-1"}}"#),
        ])
        .await;
        let client = LastFmClient::new("chave-de-teste", "segredo-de-teste").with_base_url(base);
        let session = wait_session_with_poll(&client, "tok-1", Duration::from_millis(1))
            .await
            .unwrap();
        assert_eq!(session.name, "ouvinte");
        assert_eq!(session.session_key(), "sess-1");
    }
}
