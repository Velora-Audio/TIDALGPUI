//! Cliente last.fm: autenticação web + scrobble.
//!
//! O app Svelte nunca teve chave e o TidalFast não tem scrobble; este
//! crate cobre `auth.getToken/getSession`, `track.updateNowPlaying` e
//! `track.scrobble` com fila local (cap 200, lote 50, retry exponencial).
//!
//! Regra de ouro: o segredo (`secret`) nunca viaja na rede e nunca
//! aparece em erro, log, `Debug` ou `Display`.

use std::fmt;
use std::path::{Path, PathBuf};

/// URL base pública da API last.fm (os testes apontam para 127.0.0.1).
pub const API_URL: &str = "https://ws.audioscrobbler.com/2.0/";
/// Página que o usuário autoriza: `?api_key=..&token=..`.
pub const AUTH_PAGE: &str = "https://www.last.fm/api/auth/";
/// Teto da fila local de scrobbles pendentes.
pub const QUEUE_CAP: usize = 200;
/// Tamanho do lote de cada `track.scrobble`.
pub const SCROBBLE_BATCH: usize = 50;

/// Segredo embrulhado: o `Debug` mostra só o tamanho, nunca o valor.
#[derive(Clone)]
struct Secret(String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secret")
            .field("len", &self.0.len())
            .finish_non_exhaustive()
    }
}

/// Cliente da API last.fm (chave + segredo da conta API do usuário).
#[derive(Clone)]
pub struct LastFmClient {
    key: String,
    secret: Secret,
    http: reqwest::Client,
    base_url: String,
}

impl fmt::Debug for LastFmClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LastFmClient")
            .field("key_len", &self.key.len())
            .field("secret", &self.secret)
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

/// Erro do last.fm. Nenhuma variante carrega chave, segredo, sessão ou
/// token: só o código/mensagem que o serviço devolveu.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LastFmError {
    /// A rede falhou (sem URL, sem corpo: pode carregar credencial).
    #[error("rede do last.fm falhou")]
    Network,
    /// A API respondeu `{"error":N,"message":".."}`.
    #[error("last.fm recusou (código {code}): {message}")]
    Api { code: i64, message: String },
    /// Resposta 200 com corpo inesperado.
    #[error("resposta inesperada do last.fm")]
    Unexpected,
}

impl LastFmClient {
    /// Cria o cliente com a chave e o segredo da API do usuário.
    pub fn new(key: impl Into<String>, secret: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            secret: Secret(secret.into()),
            http: reqwest::Client::new(),
            base_url: API_URL.to_string(),
        }
    }

    /// Base alternativa (os testes apontam para 127.0.0.1).
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Cliente HTTP injetado (proxy/contagem do app); o padrão é o do
    /// `reqwest` sem proxy explícito.
    pub fn with_http(mut self, http: reqwest::Client) -> Self {
        self.http = http;
        self
    }

    /// A assinatura `api_sig`: parâmetros em ordem alfabética de nome,
    /// concatenados `nome+valor` sem separador, mais o segredo no fim,
    /// tudo em md5 hexadecimal. O segredo nunca sai daqui.
    pub fn api_sig(&self, params: &[(&str, &str)]) -> String {
        let mut ordenados: Vec<(&str, &str)> = params.to_vec();
        ordenados.sort_by(|a, b| a.0.cmp(b.0));
        let mut base = String::new();
        for (nome, valor) in ordenados {
            base.push_str(nome);
            base.push_str(valor);
        }
        base.push_str(&self.secret.0);
        use md5::Digest;
        format!("{:x}", md5::Md5::digest(base.as_bytes()))
    }

    /// `auth.getToken`: o passo 1 do login (o passo 2 é o usuário abrir
    /// a `auth_page` com este token).
    pub async fn get_token(&self) -> Result<String, LastFmError> {
        let params = [("api_key", self.key.as_str()), ("method", "auth.getToken")];
        let sig = self.api_sig(&params);
        let resposta = self.post(&params, &sig).await?;
        resposta
            .get("token")
            .and_then(|t| t.as_str())
            .map(str::to_string)
            .ok_or(LastFmError::Unexpected)
    }

    /// A página que o usuário autoriza com o token do `get_token`.
    pub fn auth_page(&self, token: &str) -> String {
        format!("{AUTH_PAGE}?api_key={}&token={token}", self.key)
    }

    /// `auth.getSession`: troca o token autorizado pela sessão (`name`
    /// de exibição + `key` para assinar os scrobbles).
    pub async fn get_session(&self, token: &str) -> Result<LastFmSessionData, LastFmError> {
        let params = [
            ("api_key", self.key.as_str()),
            ("method", "auth.getSession"),
            ("token", token),
        ];
        let sig = self.api_sig(&params);
        let resposta = self.post(&params, &sig).await?;
        let sessao = resposta.get("session").ok_or(LastFmError::Unexpected)?;
        let name = sessao
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or(LastFmError::Unexpected)?;
        let key = sessao
            .get("key")
            .and_then(|k| k.as_str())
            .ok_or(LastFmError::Unexpected)?;
        Ok(LastFmSessionData {
            name: name.to_string(),
            session_key: key.to_string(),
        })
    }

    /// `track.updateNowPlaying`: avisa o que começou a tocar.
    pub async fn update_now_playing(
        &self,
        session_key: &str,
        track: &TrackMeta,
    ) -> Result<(), LastFmError> {
        let album = track.album.as_deref().unwrap_or("");
        let params = [
            ("api_key", self.key.as_str()),
            ("artist", track.artist.as_str()),
            ("method", "track.updateNowPlaying"),
            ("sk", session_key),
            ("track", track.title.as_str()),
            ("album", album),
        ];
        let sig = self.api_sig(&params);
        let _ = self.post(&params, &sig).await?;
        Ok(())
    }

    /// `track.scrobble` em lote (até `SCROBBLE_BATCH` por chamada).
    pub async fn scrobble_batch(
        &self,
        session_key: &str,
        batch: &[PendingScrobble],
    ) -> Result<(), LastFmError> {
        let mut campos: Vec<(String, String)> = vec![
            ("api_key".into(), self.key.clone()),
            ("method".into(), "track.scrobble".into()),
            ("sk".into(), session_key.to_string()),
        ];
        for (i, item) in batch.iter().take(SCROBBLE_BATCH).enumerate() {
            campos.push((format!("artist[{i}]"), item.artist.clone()));
            campos.push((format!("track[{i}]"), item.title.clone()));
            campos.push((format!("timestamp[{i}]"), item.timestamp.to_string()));
            if let Some(album) = &item.album {
                campos.push((format!("album[{i}]"), album.clone()));
            }
        }
        let refs: Vec<(&str, &str)> = campos
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let sig = self.api_sig(&refs);
        let _ = self.post(&refs, &sig).await?;
        Ok(())
    }

    /// POST com `api_sig`: o segredo nunca entra nos campos enviados.
    /// O corpo é lido ANTES do status: a API devolve
    /// `{"error":N,...}` também com status não-2xx (ex.: 403 com o
    /// erro 14 do `auth.getSession`), e esse código precisa chegar ao
    /// chamador — descartar o corpo viraria tudo `Network`. Sem corpo
    /// de erro legível, não-2xx é `Network`.
    async fn post(
        &self,
        params: &[(&str, &str)],
        sig: &str,
    ) -> Result<serde_json::Value, LastFmError> {
        let mut form = params.to_vec();
        form.push(("api_sig", sig));
        form.push(("format", "json"));
        let response = self
            .http
            .post(&self.base_url)
            .form(&form)
            .send()
            .await
            .map_err(|_| LastFmError::Network)?;
        let success = response.status().is_success();
        let parsed: Option<serde_json::Value> = response.json().await.ok();
        if let Some(value) = &parsed {
            check_error(value)?;
        }
        if !success {
            return Err(LastFmError::Network);
        }
        parsed.ok_or(LastFmError::Unexpected)
    }
}

/// Devolve o erro da API quando o corpo traz `{"error":N,...}`.
fn check_error(resposta: &serde_json::Value) -> Result<(), LastFmError> {
    if let Some(code) = resposta.get("error").and_then(|e| e.as_i64()) {
        let message = resposta
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        return Err(LastFmError::Api { code, message });
    }
    Ok(())
}

/// A sessão logada: nome de exibição + chave que assina os scrobbles.
/// O `Debug` omite a chave (ela vale como senha).
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LastFmSessionData {
    pub name: String,
    #[serde(rename = "key")]
    session_key: String,
}

impl fmt::Debug for LastFmSessionData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LastFmSessionData")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl LastFmSessionData {
    /// Cria a sessão vinda do `auth.getSession`.
    pub fn new(name: impl Into<String>, session_key: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            session_key: session_key.into(),
        }
    }

    /// A chave que assina `updateNowPlaying`/`scrobble`.
    pub fn session_key(&self) -> &str {
        &self.session_key
    }
}

/// Metadados mínimos de uma faixa para o scrobble.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackMeta {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
}

impl TrackMeta {
    /// Vale para o scrobble só com artista e título não vazios.
    pub fn has_metadata(&self) -> bool {
        !self.artist.trim().is_empty() && !self.title.trim().is_empty()
    }
}

/// Se a faixa tocada até `played_secs` já vale um scrobble: metade ou
/// 4 min (o que vier primeiro); faixa de 30 s ou menos nunca vale.
pub fn should_scrobble(played_secs: u64, duration_secs: u64) -> bool {
    if duration_secs <= 30 {
        return false;
    }
    if played_secs >= 240 {
        return true;
    }
    played_secs.saturating_mul(2) >= duration_secs
}

/// Armação do scrobble da faixa atual: arma uma vez por faixa no
/// `QueueChanged` (carimbo = início) e nunca sem metadados.
#[derive(Debug, Default, Clone)]
pub struct ScrobbleArm {
    armed_id: Option<u64>,
    armed_at_ms: Option<i64>,
    now_playing_sent: bool,
    scrobbled: bool,
}

impl ScrobbleArm {
    /// Arma a faixa `id` quando ela tem metadados e ainda não está
    /// armada; devolve `true` só na armação nova.
    pub fn on_track(&mut self, id: u64, has_metadata: bool, now_ms: i64) -> bool {
        if !has_metadata {
            return false;
        }
        if self.armed_id == Some(id) {
            return false;
        }
        self.armed_id = Some(id);
        self.armed_at_ms = Some(now_ms);
        self.now_playing_sent = false;
        self.scrobbled = false;
        true
    }

    /// Desarma (troca de faixa, logout): nada mais é enviado.
    pub fn disarm(&mut self) {
        *self = Self::default();
    }

    /// A faixa armada e o carimbo do início, se houver.
    pub fn armed(&self) -> Option<(u64, i64)> {
        Some((self.armed_id?, self.armed_at_ms?))
    }

    /// Marca o `updateNowPlaying` como enviado; devolve `true` só na
    /// primeira vez (o poll de 250 ms chama a cada tick).
    pub fn mark_now_playing(&mut self) -> bool {
        if self.armed_id.is_none() || self.now_playing_sent {
            return false;
        }
        self.now_playing_sent = true;
        true
    }

    /// Marca o scrobble como enfileirado; devolve `true` só na vez.
    pub fn mark_scrobbled(&mut self) -> bool {
        if self.armed_id.is_none() || self.scrobbled {
            return false;
        }
        self.scrobbled = true;
        true
    }
}

/// Um scrobble à espera de rede: o carimbo é o início da reprodução.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingScrobble {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub timestamp: i64,
}

/// A fila local: `state/lastfm_queue.json` (o `AppDirs` não tem `data`;
/// `state` é o estado que persiste entre execuções).
pub fn queue_path(dirs: &desktop_platform::paths::AppDirs) -> PathBuf {
    dirs.state.join("lastfm_queue.json")
}

/// Lê a fila do disco; arquivo ausente ou corrompido vale fila vazia
/// (sem apagar nada: a próxima gravação consciente a substitui).
pub fn load_queue(path: &Path) -> Vec<PendingScrobble> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Grava a fila (cria o diretório; ignora erro: tenta de novo no tick).
fn store_queue(path: &Path, queue: &[PendingScrobble]) {
    if path
        .parent()
        .is_some_and(|p| std::fs::create_dir_all(p).is_err())
    {
        return;
    }
    if let Ok(text) = serde_json::to_string(queue) {
        let _ = std::fs::write(path, text);
    }
}

/// Enfileira um scrobble; no teto (`QUEUE_CAP`) cai o mais antigo.
pub fn push_scrobble(path: &Path, item: PendingScrobble) {
    let mut queue = load_queue(path);
    queue.push(item);
    while queue.len() > QUEUE_CAP {
        queue.remove(0);
    }
    store_queue(path, &queue);
}

/// Tira até `SCROBBLE_BATCH` do início para enviar.
pub fn take_batch(path: &Path) -> Vec<PendingScrobble> {
    let queue = load_queue(path);
    queue.into_iter().take(SCROBBLE_BATCH).collect()
}

/// Confirma o lote enviado: remove do início os `n` primeiros.
pub fn ack_batch(path: &Path, n: usize) {
    let mut queue = load_queue(path);
    queue.drain(..n.min(queue.len()));
    store_queue(path, &queue);
}

/// Espera entre tentativas de descarga: 60 s, 120 s, 240 s… teto de
/// 1 h (o poll de 250 ms só tenta depois do prazo).
pub fn retry_delay_secs(fails: u32) -> u64 {
    60u64.saturating_mul(1u64 << fails.min(6)).min(3600)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Servidor HTTP/1.1 mínimo em 127.0.0.1: responde o roteiro na
    /// ordem e guarda os corpos recebidos (a query nunca leva segredo).
    struct Fixture {
        base_url: String,
        bodies: Arc<Mutex<Vec<String>>>,
    }

    async fn fixture(respostas: Vec<&str>) -> Fixture {
        fixture_with_status("200 OK", respostas).await
    }

    async fn fixture_with_status(status: &str, respostas: Vec<&str>) -> Fixture {
        let status = status.to_string();
        let fila: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(
            respostas.into_iter().map(str::to_string).collect(),
        ));
        let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/", listener.local_addr().unwrap());
        let fila_task = fila.clone();
        let bodies_task = bodies.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let fila = fila_task.clone();
                let bodies = bodies_task.clone();
                let status = status.clone();
                tokio::spawn(async move {
                    let mut pedido = vec![0u8; 65536];
                    let Ok(n) = socket.read(&mut pedido).await else {
                        return;
                    };
                    let texto = String::from_utf8_lossy(&pedido[..n]).into_owned();
                    let corpo = texto.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                    bodies.lock().unwrap().push(corpo);
                    let corpo_resp = fila
                        .lock()
                        .unwrap()
                        .pop_front()
                        .unwrap_or_else(|| r#"{"error":1,"message":"sem roteiro"}"#.into());
                    let resposta = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{corpo_resp}",
                        corpo_resp.len()
                    );
                    let _ = socket.write_all(resposta.as_bytes()).await;
                });
            }
        });
        Fixture { base_url, bodies }
    }

    fn cliente(base_url: String) -> (LastFmClient, &'static str, &'static str) {
        // Segredos fixos de teste (nunca de verdade, nunca na rede).
        let secret = "segredo-de-teste-07";
        let sessao = "sessao-de-teste-07";
        let client = LastFmClient::new("chave-de-teste", secret).with_base_url(base_url.clone());
        let _ = base_url;
        (client, secret, sessao)
    }

    #[test]
    fn api_sig_matches_reference_vector() {
        // Vetor de referência: parâmetros fora de ordem, o `api_sig`
        // ordena (api_key, method, token), concatena sem separador,
        // anexa o segredo e tira o md5. Conferido com `md5sum(1)`.
        let client = LastFmClient::new(
            "b25b959554ed76058ac220b7b2e0a026",
            "4f7b2a8af982926f808481cf16b2627ff7",
        );
        let sig = client.api_sig(&[
            ("token", "9c35a9a0ca7a498a4497df1b2294ae14"),
            ("method", "auth.getSession"),
            ("api_key", "b25b959554ed76058ac220b7b2e0a026"),
        ]);
        assert_eq!(sig, "446d7011c862dfa0e07f13c59221ffc9");
    }

    #[test]
    fn should_scrobble_halves_and_caps() {
        // Metade vale…
        assert!(should_scrobble(100, 200));
        assert!(!should_scrobble(99, 200));
        assert!(should_scrobble(16, 31));
        assert!(!should_scrobble(15, 31));
        // …o teto de 4 min vem antes da metade em faixa longa…
        assert!(should_scrobble(240, 600));
        assert!(!should_scrobble(239, 600));
        // …e faixa de 30 s ou menos nunca vale, nem inteira.
        assert!(!should_scrobble(30, 30));
        assert!(!should_scrobble(20, 20));
        assert!(!should_scrobble(0, 200));
    }

    #[test]
    fn secret_never_in_error_or_debug() {
        let secret = "segredo-sensivel-xyz";
        let key = "chave-sensivel-xyz";
        let client = LastFmClient::new(key, secret);
        let redigido = format!("{client:?}");
        assert!(
            !redigido.contains(secret),
            "Debug vazou o segredo: {redigido}"
        );
        assert!(!redigido.contains(key), "Debug vazou a chave: {redigido}");

        let sessao = LastFmSessionData::new("ouvinte", "sessao-sensivel-xyz");
        let redigida = format!("{sessao:?}");
        assert!(
            !redigida.contains("sessao-sensivel-xyz"),
            "Debug vazou a sessão: {redigida}"
        );

        for erro in [
            LastFmError::Network,
            LastFmError::Api {
                code: 9,
                message: "chave inválida".into(),
            },
            LastFmError::Unexpected,
        ] {
            assert!(!format!("{erro}").contains(secret));
            assert!(!format!("{erro:?}").contains(secret));
        }
    }

    #[test]
    fn scrobble_arms_once_and_never_without_metadata() {
        let mut arm = ScrobbleArm::default();
        // Arma uma vez no início…
        assert!(arm.on_track(7, true, 1_000));
        assert_eq!(arm.armed(), Some((7, 1_000)));
        // …a segunda armação da mesma faixa não rearma…
        assert!(!arm.on_track(7, true, 2_000));
        assert_eq!(arm.armed(), Some((7, 1_000)));
        // …faixa nova sem metadados nunca arma…
        assert!(!arm.on_track(8, false, 3_000));
        assert_eq!(arm.armed(), Some((7, 1_000)));
        // …e faixa nova com metadados rearma do zero.
        assert!(arm.on_track(9, true, 4_000));
        assert_eq!(arm.armed(), Some((9, 4_000)));

        // Sem metadados desde o começo: nada armado.
        let mut vazio = ScrobbleArm::default();
        assert!(!vazio.on_track(9, false, 5_000));
        assert_eq!(vazio.armed(), None);
        // Os envios valem uma vez por armação.
        assert!(arm.mark_now_playing());
        assert!(!arm.mark_now_playing());
        assert!(arm.mark_scrobbled());
        assert!(!arm.mark_scrobbled());
        arm.disarm();
        assert_eq!(arm.armed(), None);
    }

    #[test]
    fn queue_caps_at_200_and_batches_50() {
        let dir = tempfile::tempdir().unwrap();
        let caminho = dir.path().join("lastfm_queue.json");
        for i in 0..210 {
            push_scrobble(
                &caminho,
                PendingScrobble {
                    artist: format!("artista {i}"),
                    title: format!("faixa {i}"),
                    album: None,
                    timestamp: i64::from(i),
                },
            );
        }
        let fila = load_queue(&caminho);
        assert_eq!(fila.len(), QUEUE_CAP);
        // Caiu o mais antigo: o primeiro é o de índice 10.
        assert_eq!(fila[0].timestamp, 10);
        assert_eq!(take_batch(&caminho).len(), SCROBBLE_BATCH);
        ack_batch(&caminho, SCROBBLE_BATCH);
        assert_eq!(load_queue(&caminho).len(), QUEUE_CAP - SCROBBLE_BATCH);
        // Arquivo corrompido vale fila vazia, sem apagar o arquivo.
        std::fs::write(&caminho, "{isto nao e json").unwrap();
        assert!(load_queue(&caminho).is_empty());
    }

    #[test]
    fn retry_delay_grows_exponentially_with_cap() {
        assert_eq!(retry_delay_secs(0), 60);
        assert_eq!(retry_delay_secs(1), 120);
        assert_eq!(retry_delay_secs(2), 240);
        assert_eq!(retry_delay_secs(6), 3600);
        assert_eq!(retry_delay_secs(100), 3600);
    }

    #[tokio::test]
    async fn get_token_posts_sig_without_secret() {
        let servidor = fixture(vec![r#"{"token":"tok-123"}"#]).await;
        let (client, secret, _) = cliente(servidor.base_url.clone());
        let token = client.get_token().await.unwrap();
        assert_eq!(token, "tok-123");
        let corpos = servidor.bodies.lock().unwrap();
        assert_eq!(corpos.len(), 1);
        assert!(corpos[0].contains("method=auth.getToken"));
        assert!(corpos[0].contains("api_sig="));
        assert!(!corpos[0].contains(secret), "o segredo saiu na rede");
    }

    #[tokio::test]
    async fn get_session_returns_name_and_key() {
        let servidor = fixture(vec![r#"{"session":{"name":"ouvinte","key":"sess-456"}}"#]).await;
        let (client, secret, _) = cliente(servidor.base_url.clone());
        let sessao = client.get_session("tok-123").await.unwrap();
        assert_eq!(sessao.name, "ouvinte");
        assert_eq!(sessao.session_key(), "sess-456");
        let corpos = servidor.bodies.lock().unwrap();
        assert!(corpos[0].contains("method=auth.getSession"));
        assert!(!corpos[0].contains(secret));
    }

    #[tokio::test]
    async fn api_error_maps_code_and_message() {
        let servidor = fixture(vec![r#"{"error":9,"message":"Invalid session key"}"#]).await;
        let (client, _, _) = cliente(servidor.base_url.clone());
        let erro = client.get_token().await.unwrap_err();
        assert_eq!(
            erro,
            LastFmError::Api {
                code: 9,
                message: "Invalid session key".into()
            }
        );
    }

    #[tokio::test]
    async fn network_failure_is_network_without_leak() {
        let (client, secret, _) = cliente("http://127.0.0.1:1/".into());
        let erro = client.get_token().await.unwrap_err();
        assert_eq!(erro, LastFmError::Network);
        assert!(!format!("{erro:?}").contains(secret));
    }

    #[tokio::test]
    async fn scrobble_batch_sends_indexed_fields() {
        let servidor = fixture(vec![r#"{"scrobbles":{"@attr":{}}}"#]).await;
        let (client, secret, sessao) = cliente(servidor.base_url.clone());
        client
            .scrobble_batch(
                sessao,
                &[PendingScrobble {
                    artist: "Artista".into(),
                    title: "Faixa".into(),
                    album: Some("Álbum".into()),
                    timestamp: 1_700_000_000,
                }],
            )
            .await
            .unwrap();
        let corpos = servidor.bodies.lock().unwrap();
        assert!(corpos[0].contains("method=track.scrobble"));
        assert!(corpos[0].contains("artist%5B0%5D=Artista"));
        assert!(corpos[0].contains("timestamp%5B0%5D=1700000000"));
        assert!(!corpos[0].contains(secret));
    }

    #[tokio::test]
    async fn api_error_on_non_2xx_maps_code_and_message() {
        // A API devolve o erro também com status não-2xx (403 + erro
        // 14): o corpo é lido antes do status, senão o código viraria
        // `Network` e o poll do `auth.getSession` abortaria na 1ª sonda.
        let servidor = fixture_with_status(
            "403 Forbidden",
            vec![r#"{"error":14,"message":"Token not authorized yet"}"#],
        )
        .await;
        let (client, _, _) = cliente(servidor.base_url.clone());
        let erro = client.get_session("tok-123").await.unwrap_err();
        assert_eq!(
            erro,
            LastFmError::Api {
                code: 14,
                message: "Token not authorized yet".into()
            }
        );
    }

    #[tokio::test]
    async fn scrobble_batch_caps_at_50() {
        let servidor = fixture(vec![r#"{"scrobbles":{"@attr":{}}}"#]).await;
        let (client, _, sessao) = cliente(servidor.base_url.clone());
        let batch: Vec<PendingScrobble> = (0..55)
            .map(|i| PendingScrobble {
                artist: format!("artista {i}"),
                title: format!("faixa {i}"),
                album: None,
                timestamp: i64::from(i),
            })
            .collect();
        client.scrobble_batch(sessao, &batch).await.unwrap();
        let corpos = servidor.bodies.lock().unwrap();
        assert!(
            corpos[0].contains("artist%5B49%5D="),
            "o 50º vai: {}",
            corpos[0].len()
        );
        assert!(
            !corpos[0].contains("artist%5B50%5D="),
            "o 51º não vai: o lote tem teto de 50"
        );
    }
}
