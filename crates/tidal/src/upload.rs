//! O TIDAL Upload: os lançamentos próprios da conta no OpenAPI
//! (`openapi.tidal.com/v2`). O fluxo é o assinado da capa de playlist,
//! agora para o áudio:
//!
//! ```text
//! GET    artists?filter[owners.id]=me                 o artista da conta
//! GET    albums?filter[owners.id]=<usuário>           os lançamentos
//! GET    albums/{id}/relationships/items              as faixas e os arquivos
//! POST   albums            {albumType, title}         um single
//! POST   tracks            {accessType, title}        a faixa dele
//! POST   trackSourceFiles  {md5Hash, size} + track    -> uploadLink
//! PUT    <uploadLink.href> com uploadLink.meta.headers  o arquivo
//! DELETE tracks/{id}, albums/{id}
//! ```
//!
//! Os `POST` de criação **nunca** são reenviados pelo pipeline: uma resposta
//! perdida criaria o item duas vezes. Quem retoma confere o que o TIDAL já
//! tem. O link assinado não leva token e nunca aparece em log, `Debug` ou
//! mensagem de erro.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use md5::{Digest, Md5};
use serde_json::Value;

use crate::api::{Base, TidalApi, WriteBody};
use crate::dto::upload as dto;
use crate::error::ApiError;

/// O maior arquivo que o TIDAL aceita: 5 GB.
pub const MAX_UPLOAD_BYTES: u64 = 5 * 1024 * 1024 * 1024;

/// Os áudios que o upload do TIDAL aceita.
pub const UPLOAD_EXTENSIONS: [&str; 9] = [
    "flac", "wav", "aif", "aiff", "mp3", "m4a", "mp4", "aac", "ogg",
];

/// O pedaço lido do disco por vez no envio.
const CHUNK: usize = 64 * 1024;
/// Um envio sem avançar nada por este tempo é largado.
const STALL: Duration = Duration::from_secs(120);
/// O máximo de páginas de faixas lidas de um lançamento.
const PAGE_CAP: usize = 50;

/// Por que um arquivo não foi enviado.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UploadError {
    #[error("formato de arquivo não aceito")]
    Unsupported,
    #[error("o arquivo está vazio")]
    Empty,
    #[error("o arquivo passa de 5 GB")]
    TooLarge,
    #[error("não foi possível ler o arquivo")]
    Unreadable,
    /// O arquivo não é mais o que foi anunciado ao TIDAL.
    #[error("o arquivo mudou durante o envio")]
    Changed,
    #[error(transparent)]
    Api(#[from] ApiError),
}

/// Um arquivo conferido e pronto para ser anunciado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadFile {
    pub path: PathBuf,
    pub size: u64,
    pub md5_hex: String,
    pub content_type: &'static str,
}

/// Para onde e como mandar o arquivo (`uploadLink`). O `Debug` esconde o
/// endereço (leva a assinatura) e os valores dos cabeçalhos.
#[derive(Clone, PartialEq, Eq)]
pub struct UploadLink {
    pub href: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
}

impl std::fmt::Debug for UploadLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadLink")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

/// O artista sob o qual a conta publica.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadArtist {
    pub id: String,
    pub name: String,
}

/// Um lançamento enviado pela conta.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadRelease {
    pub id: String,
    pub title: String,
    pub artist_name: String,
    /// A capa no tamanho mais perto de 640.
    pub cover: Option<String>,
    /// Público; senão, só quem tem o link.
    pub public: bool,
    pub tracks: u32,
}

/// Uma página dos lançamentos e o cursor da seguinte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleasePage {
    pub items: Vec<UploadRelease>,
    pub next: Option<String>,
}

/// Onde está o arquivo de uma faixa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileState {
    /// Não chegou, ou ainda é processado.
    #[default]
    Preparing,
    /// Chegou e a moderação ainda confere.
    Scanning,
    Ready,
    /// Barrado pela moderação.
    Flagged,
    /// O processamento falhou.
    Failed,
}

impl FileState {
    /// O TIDAL tem o arquivo: mandar de novo é à toa.
    pub fn received(self) -> bool {
        matches!(self, Self::Scanning | Self::Ready | Self::Flagged)
    }
}

/// Uma faixa de um lançamento.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadTrack {
    pub id: String,
    pub title: String,
    pub file: FileState,
}

/// O `Content-Type` de um áudio que o TIDAL aceita, pela extensão, e o
/// tamanho dentro dos limites.
pub fn check_upload_file(path: &Path, size: u64) -> Result<&'static str, UploadError> {
    let content_type = upload_content_type(path)?;
    if size == 0 {
        return Err(UploadError::Empty);
    }
    if size > MAX_UPLOAD_BYTES {
        return Err(UploadError::TooLarge);
    }
    Ok(content_type)
}

/// O `Content-Type` pela extensão; `Unsupported` para o que o TIDAL não
/// aceita.
pub fn upload_content_type(path: &Path) -> Result<&'static str, UploadError> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or(UploadError::Unsupported)?;
    Ok(match extension.as_str() {
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" | "aac" => "audio/mp4",
        "ogg" => "audio/ogg",
        _ => return Err(UploadError::Unsupported),
    })
}

/// Liga quando o future que pediu a leitura é largado.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Confere o arquivo e calcula o MD5 que o anúncio pede, fora do runtime.
pub async fn inspect_upload_file(path: &Path) -> Result<UploadFile, UploadError> {
    let path = path.to_path_buf();
    let abandoned = Arc::new(AtomicBool::new(false));
    let _guard = Dropped(abandoned.clone());
    tokio::task::spawn_blocking(move || digest(path, &abandoned))
        .await
        .map_err(|_| UploadError::Unreadable)?
}

/// Lê o arquivo em pedaços, contando o tamanho e o MD5 do mesmo conteúdo.
fn digest(path: PathBuf, abandoned: &AtomicBool) -> Result<UploadFile, UploadError> {
    let unreadable = |_| UploadError::Unreadable;
    let metadata = std::fs::metadata(&path).map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(UploadError::Unreadable);
    }
    // Tipo e tamanho antes de ler gigabytes.
    let content_type = check_upload_file(&path, metadata.len())?;
    let mut source = std::fs::File::open(&path).map_err(unreadable)?;
    let mut hasher = Md5::new();
    let mut buffer = vec![0_u8; 1 << 20];
    let mut size = 0_u64;
    loop {
        if abandoned.load(Ordering::Relaxed) {
            return Err(UploadError::Unreadable);
        }
        let read = source.read(&mut buffer).map_err(unreadable)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        hasher.update(&buffer[..read]);
    }
    if size != metadata.len() {
        return Err(UploadError::Changed);
    }
    Ok(UploadFile {
        path,
        size,
        md5_hex: format!("{:x}", hasher.finalize()),
        content_type,
    })
}

/// Lê exatamente `size` bytes para o corpo do `PUT`; o canal fechado
/// (o envio foi largado) encerra a leitura.
fn feed(
    mut source: std::fs::File,
    size: u64,
    body: async_channel::Sender<std::io::Result<Vec<u8>>>,
    changed: &AtomicBool,
    moved: &AtomicU64,
    progress: impl Fn(u8),
) {
    let mut sent = 0_u64;
    let mut shown = 0_u8;
    while sent < size {
        let mut chunk = vec![0_u8; CHUNK.min((size - sent) as usize)];
        let read = match source.read(&mut chunk) {
            Ok(0) => {
                changed.store(true, Ordering::SeqCst);
                let _ = body.send_blocking(Err(std::io::ErrorKind::UnexpectedEof.into()));
                return;
            }
            Ok(read) => read,
            Err(error) => {
                let _ = body.send_blocking(Err(error));
                return;
            }
        };
        chunk.truncate(read);
        if body.send_blocking(Ok(chunk)).is_err() {
            return;
        }
        moved.fetch_add(1, Ordering::Relaxed);
        sent += read as u64;
        let percent = (sent.saturating_mul(100) / size).min(100) as u8;
        if percent > shown {
            shown = percent;
            progress(percent);
        }
    }
}

/// Um id vindo do TIDAL que entra no caminho: nunca algo que o mude.
fn path_id(id: &str) -> Result<&str, ApiError> {
    let plain = !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    plain
        .then_some(id)
        .ok_or_else(|| ApiError::Decode("um id do upload ilegível".into()))
}

/// O estado do arquivo pelo `sourceFile` incluído na resposta.
pub(crate) fn file_state(source: Option<&Value>) -> FileState {
    let Some(status) = source.map(|source| &source["attributes"]["status"]) else {
        return FileState::Preparing;
    };
    let technical = status["technicalFileStatus"].as_str().unwrap_or("");
    let moderation = status["moderationFileStatus"].as_str().unwrap_or("");
    if matches!(technical, "ERROR" | "DELETED") {
        FileState::Failed
    } else if matches!(moderation, "FLAGGED" | "TAKEN_DOWN") {
        FileState::Flagged
    } else if technical != "OK" {
        FileState::Preparing
    } else if matches!(moderation, "NOT_MODERATED" | "SCANNING") {
        FileState::Scanning
    } else {
        FileState::Ready
    }
}

impl TidalApi {
    /// O artista da conta; `None` quando ela ainda não tem.
    pub async fn upload_artist(&self) -> Result<Option<UploadArtist>, ApiError> {
        let document: Value = self
            .get_json(
                Base::OpenApi,
                "artists",
                &[("filter[owners.id]", "me".to_string())],
            )
            .await?;
        Ok(dto::artist(&document))
    }

    /// Uma página dos lançamentos da conta, os novos primeiro.
    pub async fn upload_releases(&self, cursor: Option<&str>) -> Result<ReleasePage, ApiError> {
        let mut query = vec![
            ("filter[owners.id]", self.tokens().user_id().to_string()),
            ("include", "artists,coverArt".to_string()),
            ("sort", "-createdAt".to_string()),
        ];
        if let Some(cursor) = cursor {
            query.push(("page[cursor]", cursor.to_string()));
        }
        let document: Value = self.get_json(Base::OpenApi, "albums", &query).await?;
        Ok(dto::releases(&document))
    }

    /// As faixas de um lançamento, com o estado dos arquivos.
    pub async fn upload_tracks(&self, release: &str) -> Result<Vec<UploadTrack>, ApiError> {
        let path = format!("albums/{}/relationships/items", path_id(release)?);
        let mut tracks = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..PAGE_CAP {
            let mut query = vec![("include", "items,items.sourceFile".to_string())];
            if let Some(cursor) = &cursor {
                query.push(("page[cursor]", cursor.clone()));
            }
            let document: Value = self.get_json(Base::OpenApi, &path, &query).await?;
            let (page, next) = dto::tracks(&document);
            let empty = page.is_empty();
            tracks.extend(page);
            match next {
                Some(next) if !empty && Some(&next) != cursor.as_ref() => cursor = Some(next),
                _ => break,
            }
        }
        Ok(tracks)
    }

    /// Um single novo sob o artista da conta; devolve o id.
    pub async fn create_upload_release(
        &self,
        title: &str,
        artist: &str,
    ) -> Result<String, ApiError> {
        let body = dto::release_body(title, artist);
        Ok(self.create("albums", body).await?.0)
    }

    /// Uma faixa nova (só por link) no lançamento; devolve o id.
    pub async fn create_upload_track(
        &self,
        title: &str,
        release: &str,
        artist: &str,
    ) -> Result<String, ApiError> {
        let body = dto::track_body(title, release, artist);
        Ok(self.create("tracks", body).await?.0)
    }

    /// Anuncia o arquivo da faixa; devolve para onde mandá-lo.
    pub async fn create_track_source(
        &self,
        track: &str,
        file: &UploadFile,
    ) -> Result<UploadLink, ApiError> {
        let body = dto::source_body(track, &file.md5_hex, file.size);
        let (_, document) = self.create("trackSourceFiles", body).await?;
        dto::upload_link(&document["data"]["attributes"])
            .ok_or_else(|| ApiError::Decode("o TIDAL não mandou o link de upload".into()))
    }

    /// Um `POST` de criação: o id criado e o documento.
    async fn create(&self, path: &str, body: Value) -> Result<(String, Value), ApiError> {
        let reply = self
            .send_create(Base::OpenApi, path, WriteBody::JsonApi(body))
            .await?;
        let document: Value = serde_json::from_str(&reply.body)
            .map_err(|error| ApiError::Decode(error.to_string()))?;
        let id = dto::id_of(&document["data"])
            .ok_or_else(|| ApiError::Decode("o TIDAL respondeu sem id".into()))?;
        Ok((id, document))
    }

    /// Manda o arquivo ao link assinado, lendo do disco em pedaços.
    /// `progress` recebe cada ponto percentual novo. Largar o future
    /// interrompe o envio.
    ///
    /// Sem token e sem prazo total (o arquivo pode ter gigabytes): o que
    /// derruba o envio é ficar parado.
    pub async fn put_upload_file(
        &self,
        link: &UploadLink,
        file: &UploadFile,
        progress: impl Fn(u8) + Send + 'static,
    ) -> Result<(), UploadError> {
        if let Some(refused) = self.refuse_if_offline() {
            return Err(refused.into());
        }
        let method = reqwest::Method::from_bytes(link.method.as_bytes())
            .map_err(|_| ApiError::Decode("o método do link de upload".into()))?;
        let source = std::fs::File::open(&file.path).map_err(|_| UploadError::Unreadable)?;
        let size = source
            .metadata()
            .map_err(|_| UploadError::Unreadable)?
            .len();
        if size != file.size {
            return Err(UploadError::Changed);
        }
        let (chunks, body) = async_channel::bounded(2);
        let changed = Arc::new(AtomicBool::new(false));
        let moved = Arc::new(AtomicU64::new(0));
        {
            let (changed, moved) = (changed.clone(), moved.clone());
            tokio::task::spawn_blocking(move || {
                feed(source, size, chunks, &changed, &moved, progress)
            });
        }
        let mut request = self
            .download_client()
            .request(method, &link.href)
            .header(reqwest::header::CONTENT_TYPE, file.content_type)
            .header(reqwest::header::CONTENT_LENGTH, size)
            .body(reqwest::Body::wrap_stream(body));
        for (name, value) in &link.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        let mut send = std::pin::pin!(request.send());
        let mut seen = 0;
        let answer = loop {
            match tokio::time::timeout(STALL, &mut send).await {
                Ok(answer) => break answer,
                Err(_) => {
                    let now = moved.load(Ordering::Relaxed);
                    if now == seen {
                        return Err(ApiError::Network("o envio parou".into()).into());
                    }
                    seen = now;
                }
            }
        };
        if changed.load(Ordering::SeqCst) {
            return Err(UploadError::Changed);
        }
        let response =
            answer.map_err(|error| ApiError::Network(error.without_url().to_string()))?;
        let status = response.status().as_u16();
        log::debug!("TIDAL upload respondeu {status}");
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(ApiError::Status {
                status,
                sub_status: None,
                message: format!("o upload respondeu HTTP {status}"),
            }
            .into())
        }
    }

    /// Apaga uma faixa enviada; a que já sumiu conta como apagada.
    pub async fn delete_upload_track(&self, track: &str) -> Result<(), ApiError> {
        self.delete_upload(format!("tracks/{}", path_id(track)?))
            .await
    }

    /// Apaga um lançamento; o que já sumiu conta como apagado.
    pub async fn delete_upload_release(&self, release: &str) -> Result<(), ApiError> {
        self.delete_upload(format!("albums/{}", path_id(release)?))
            .await
    }

    async fn delete_upload(&self, path: String) -> Result<(), ApiError> {
        let sent = self
            .send_write(
                reqwest::Method::DELETE,
                Base::OpenApi,
                &path,
                &[],
                &[],
                None,
            )
            .await;
        match sent {
            Ok(_) | Err(ApiError::Status { status: 404, .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    fn song(name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("diretório temporário");
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).expect("arquivo");
        (dir, path)
    }

    fn link_to(server: &TestServer) -> UploadLink {
        UploadLink {
            href: format!("{}/upload/song?sig=segredo", server.base_url()),
            method: "PUT".into(),
            headers: vec![("Content-MD5".into(), "cabecalho-assinado".into())],
        }
    }

    #[test]
    fn upload_files_are_checked_by_type_and_size() {
        let check = |name: &str, size| check_upload_file(Path::new(name), size);
        assert_eq!(check("a.flac", 10), Ok("audio/flac"));
        assert_eq!(check("a.WAV", 10), Ok("audio/wav"));
        assert_eq!(check("a.aiff", 10), Ok("audio/aiff"));
        assert_eq!(check("a.mp3", 10), Ok("audio/mpeg"));
        assert_eq!(check("a.m4a", 10), Ok("audio/mp4"));
        assert_eq!(check("a.ogg", 10), Ok("audio/ogg"));
        for extension in UPLOAD_EXTENSIONS {
            assert!(check(&format!("a.{extension}"), 10).is_ok(), "{extension}");
        }
        assert_eq!(check("a.txt", 10), Err(UploadError::Unsupported));
        assert_eq!(check("capa.png", 10), Err(UploadError::Unsupported));
        assert_eq!(check("semextensao", 10), Err(UploadError::Unsupported));
        assert_eq!(check("a.wav", 0), Err(UploadError::Empty));
        assert!(check("a.wav", MAX_UPLOAD_BYTES).is_ok());
        assert_eq!(
            check("a.wav", MAX_UPLOAD_BYTES + 1),
            Err(UploadError::TooLarge)
        );
    }

    #[tokio::test]
    async fn inspecting_a_file_reads_its_size_and_md5() {
        let (_dir, path) = song("a.wav", b"abc");
        let file = inspect_upload_file(&path).await.expect("arquivo");
        assert_eq!(
            file,
            UploadFile {
                path: path.clone(),
                size: 3,
                md5_hex: "900150983cd24fb0d6963f7d28e17f72".into(),
                content_type: "audio/wav",
            }
        );
        assert_eq!(
            inspect_upload_file(&path.with_file_name("sumiu.wav")).await,
            Err(UploadError::Unreadable)
        );
    }

    #[tokio::test]
    async fn upload_link_is_signed_and_carries_no_token() {
        let server = TestServer::start().await;
        server.on("PUT", "/upload/song", ScriptedResponse::json(200, "{}"));
        let (_tokens, api) = testing::api(&server);
        let bytes: Vec<u8> = (0..300_000u32).map(|at| at as u8).collect();
        let (_dir, path) = song("a.flac", &bytes);
        let file = inspect_upload_file(&path).await.expect("arquivo");
        let link = link_to(&server);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();

        api.put_upload_file(&link, &file, move |percent| {
            log.lock().unwrap().push(percent)
        })
        .await
        .expect("envio");

        let puts: Vec<_> = server
            .requests()
            .into_iter()
            .filter(|request| request.method == "PUT")
            .collect();
        assert_eq!(puts.len(), 1);
        assert_eq!(puts[0].body, bytes);
        assert_eq!(puts[0].header("content-type"), Some("audio/flac"));
        assert_eq!(puts[0].header("content-length"), Some("300000"));
        assert_eq!(puts[0].header("content-md5"), Some("cabecalho-assinado"));
        assert_eq!(puts[0].header("authorization"), None);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.last(), Some(&100), "{seen:?}");
        assert!(seen.windows(2).all(|pair| pair[0] < pair[1]), "{seen:?}");
        let debug = format!("{link:?}");
        assert!(!debug.contains("segredo"), "{debug}");
        assert!(!debug.contains("cabecalho-assinado"), "{debug}");
    }

    #[tokio::test]
    async fn a_refused_upload_is_typed_and_hides_the_url() {
        let server = TestServer::start().await;
        server.on("PUT", "/upload/song", ScriptedResponse::json(403, "{}"));
        let (_tokens, api) = testing::api(&server);
        let (_dir, path) = song("a.flac", b"abc");
        let file = inspect_upload_file(&path).await.unwrap_or(UploadFile {
            path,
            size: 3,
            md5_hex: String::new(),
            content_type: "audio/flac",
        });
        let error = api
            .put_upload_file(&link_to(&server), &file, |_| {})
            .await
            .expect_err("recusado");
        assert!(
            matches!(
                error,
                UploadError::Api(ApiError::Status { status: 403, .. })
            ),
            "{error:?}"
        );
        for text in [format!("{error}"), format!("{error:?}")] {
            assert!(!text.contains("segredo"), "{text}");
        }

        // Sem ninguém escutando, o erro de rede também não conta o endereço.
        let dead = UploadLink {
            href: "http://127.0.0.1:1/upload?sig=segredo".into(),
            ..link_to(&server)
        };
        let error = api
            .put_upload_file(&dead, &file, |_| {})
            .await
            .expect_err("sem rede");
        assert!(
            matches!(error, UploadError::Api(ApiError::Network(_))),
            "{error:?}"
        );
        assert!(!format!("{error:?}").contains("segredo"), "{error:?}");
    }

    #[tokio::test]
    async fn a_file_that_changed_is_not_sent() {
        let server = TestServer::start().await;
        server.on("PUT", "/upload/song", ScriptedResponse::json(200, "{}"));
        let (_tokens, api) = testing::api(&server);
        let (_dir, path) = song("a.flac", b"abcdef");
        let file = UploadFile {
            path: path.clone(),
            size: 3,
            md5_hex: "900150983cd24fb0d6963f7d28e17f72".into(),
            content_type: "audio/flac",
        };
        assert_eq!(
            api.put_upload_file(&link_to(&server), &file, |_| {}).await,
            Err(UploadError::Changed)
        );
        assert!(server.requests().is_empty());
    }

    #[tokio::test]
    async fn upload_creation_is_never_resent() {
        let server = TestServer::start().await;
        for path in ["/v2/albums", "/v2/tracks", "/v2/trackSourceFiles"] {
            server.on("POST", path, ScriptedResponse::json(500, "{}"));
        }
        let (_tokens, api) = testing::api(&server);
        let file = UploadFile {
            path: "a.flac".into(),
            size: 3,
            md5_hex: "abc".into(),
            content_type: "audio/flac",
        };
        let failed = |error: ApiError| matches!(error, ApiError::Status { status: 500, .. });
        assert!(failed(
            api.create_upload_release("Song", "77")
                .await
                .expect_err("500")
        ));
        assert!(failed(
            api.create_upload_track("Song", "500", "77")
                .await
                .expect_err("500")
        ));
        assert!(failed(
            api.create_track_source("900", &file)
                .await
                .expect_err("500")
        ));
        let posts: Vec<_> = server
            .requests()
            .into_iter()
            .map(|request| request.path.split('?').next().unwrap_or("").to_string())
            .collect();
        assert_eq!(
            posts,
            ["/v2/albums", "/v2/tracks", "/v2/trackSourceFiles"],
            "um POST de cada: reenviar criaria duas vezes"
        );
    }

    #[tokio::test]
    async fn creating_sends_the_documents_and_reads_the_link() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/v2/albums",
            ScriptedResponse::json(201, r#"{"data":{"id":"500","type":"albums"}}"#),
        );
        server.on(
            "POST",
            "/v2/tracks",
            ScriptedResponse::json(201, r#"{"data":{"id":900,"type":"tracks"}}"#),
        );
        server.on(
            "POST",
            "/v2/trackSourceFiles",
            ScriptedResponse::json(
                201,
                r#"{"data":{"id":"s1","type":"trackSourceFiles","attributes":{"uploadLink":
                    {"href":"https://up/x?sig=1","meta":{"headers":{"x-a":"b"}}}}}}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        assert_eq!(
            api.create_upload_release("Song", "77").await.as_deref(),
            Ok("500")
        );
        assert_eq!(
            api.create_upload_track("Song", "500", "77")
                .await
                .as_deref(),
            Ok("900")
        );
        let file = UploadFile {
            path: "a.flac".into(),
            size: 3,
            md5_hex: "abc".into(),
            content_type: "audio/flac",
        };
        assert_eq!(
            api.create_track_source("900", &file).await,
            Ok(UploadLink {
                href: "https://up/x?sig=1".into(),
                method: "PUT".into(),
                headers: vec![("x-a".into(), "b".into())],
            })
        );
        let bodies: Vec<Value> = server
            .requests()
            .iter()
            .map(|request| {
                assert_eq!(
                    request.header("content-type"),
                    Some("application/vnd.api+json")
                );
                serde_json::from_str(&request.body_text()).expect("json")
            })
            .collect();
        assert_eq!(
            bodies,
            [
                json!({"data": {"type": "albums",
                    "attributes": {"albumType": "SINGLE", "title": "Song"},
                    "relationships": {"artists": {"data": [{"id": "77", "type": "artists"}]}}}}),
                json!({"data": {"type": "tracks",
                    "attributes": {"accessType": "UNLISTED", "title": "Song"},
                    "relationships": {
                        "albums": {"data": [{"id": "500", "type": "albums"}]},
                        "artists": {"data": [{"id": "77", "type": "artists"}]}}}}),
                json!({"data": {"type": "trackSourceFiles",
                    "attributes": {"md5Hash": "abc", "size": 3},
                    "relationships": {"track": {"data": {"id": "900", "type": "tracks"}}}}}),
            ]
        );
    }

    #[tokio::test]
    async fn releases_tracks_and_the_artist_are_read() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/artists",
            ScriptedResponse::json(
                200,
                r#"{"data":[{"id":"77","type":"artists","attributes":{"name":"Me"}}]}"#,
            ),
        );
        server.on(
            "GET",
            "/v2/albums",
            ScriptedResponse::json(
                200,
                r#"{"data":[{"id":"500","type":"albums",
                    "attributes":{"title":"Demo","accessType":"PUBLIC","numberOfItems":3},
                    "relationships":{"artists":{"data":[{"id":"77","type":"artists"}]},
                        "coverArt":{"data":[{"id":"art1","type":"artworks"}]}}}],
                  "included":[{"id":"77","type":"artists","attributes":{"name":"Me"}},
                    {"id":"art1","type":"artworks","attributes":{"files":[
                        {"href":"https://img/80.jpg","meta":{"width":80}},
                        {"href":"https://img/640.jpg","meta":{"width":640}},
                        {"href":"https://img/1280.jpg","meta":{"width":1280}}]}}],
                  "links":{"meta":{"nextCursor":"abc"}}}"#,
            ),
        );
        server.on(
            "GET",
            "/v2/albums/500/relationships/items",
            ScriptedResponse::json(
                200,
                r#"{"data":[{"id":"1","type":"tracks"},{"id":"2","type":"tracks"}],
                  "included":[
                    {"id":"1","type":"tracks","attributes":{"title":"One"},
                     "relationships":{"sourceFile":{"data":{"id":"s1","type":"trackSourceFiles"}}}},
                    {"id":"s1","type":"trackSourceFiles","attributes":{"status":
                        {"technicalFileStatus":"OK","moderationFileStatus":"SCANNING"}}}],
                  "links":{"meta":{"nextCursor":"p2"}}}"#,
            ),
        );
        server.on(
            "GET",
            "/v2/albums/500/relationships/items",
            ScriptedResponse::json(200, r#"{"data":[{"id":"3","type":"tracks"}]}"#),
        );
        let (_tokens, api) = testing::api(&server);

        assert_eq!(
            api.upload_artist().await,
            Ok(Some(UploadArtist {
                id: "77".into(),
                name: "Me".into()
            }))
        );
        assert_eq!(
            api.upload_releases(Some("antes")).await,
            Ok(ReleasePage {
                items: vec![UploadRelease {
                    id: "500".into(),
                    title: "Demo".into(),
                    artist_name: "Me".into(),
                    cover: Some("https://img/640.jpg".into()),
                    public: true,
                    tracks: 3,
                }],
                next: Some("abc".into()),
            })
        );
        let tracks = api.upload_tracks("500").await.expect("faixas");
        let read: Vec<_> = tracks
            .iter()
            .map(|track| (track.id.as_str(), track.title.as_str(), track.file))
            .collect();
        assert_eq!(
            read,
            [
                ("1", "One", FileState::Scanning),
                ("2", "", FileState::Preparing),
                ("3", "", FileState::Preparing),
            ]
        );
        let queries: Vec<String> = server
            .requests()
            .into_iter()
            .map(|request| request.path.replace("%5B", "[").replace("%5D", "]"))
            .collect();
        assert!(queries[0].contains("filter[owners.id]=me"), "{queries:?}");
        assert!(
            queries[1].contains(&format!("filter[owners.id]={}", testing::FIXTURE_USER_ID)),
            "{queries:?}"
        );
        assert!(queries[1].contains("page[cursor]=antes"), "{queries:?}");
        assert!(queries[3].contains("page[cursor]=p2"), "{queries:?}");
    }

    /// Num arquivo grande, um ponto percentual são dezenas de megabytes: o
    /// vigia do envio parado conta cada pedaço, não cada ponto.
    #[test]
    fn a_slow_send_counts_every_chunk_as_progress() {
        let bytes = vec![0_u8; CHUNK * 300];
        let (_dir, path) = song("a.wav", &bytes);
        let source = std::fs::File::open(path).expect("arquivo");
        let (chunks, body) = async_channel::unbounded();
        let (changed, moved) = (AtomicBool::new(false), AtomicU64::new(0));
        feed(source, bytes.len() as u64, chunks, &changed, &moved, |_| {});
        assert_eq!(body.len(), 300);
        assert_eq!(moved.load(Ordering::Relaxed), 300);
    }

    #[test]
    fn a_files_state_follows_both_statuses() {
        let state = |technical: &str, moderation: &str| {
            file_state(Some(&json!({"attributes": {"status": {
                "technicalFileStatus": technical, "moderationFileStatus": moderation}}})))
        };
        assert_eq!(state("OK", "OK"), FileState::Ready);
        assert_eq!(state("OK", "NOT_MODERATED"), FileState::Scanning);
        assert_eq!(state("OK", "TAKEN_DOWN"), FileState::Flagged);
        assert_eq!(state("ERROR", "OK"), FileState::Failed);
        assert_eq!(state("PROCESSING", "NOT_MODERATED"), FileState::Preparing);
        assert_eq!(file_state(None), FileState::Preparing);
    }

    #[tokio::test]
    async fn deleting_what_is_gone_counts_as_deleted() {
        let server = TestServer::start().await;
        server.on("DELETE", "/v2/tracks/900", ScriptedResponse::json(204, ""));
        server.on(
            "DELETE",
            "/v2/albums/500",
            ScriptedResponse::json(404, "{}"),
        );
        server.on(
            "DELETE",
            "/v2/albums/501",
            ScriptedResponse::json(403, "{}"),
        );
        let (_tokens, api) = testing::api(&server);
        assert_eq!(api.delete_upload_track("900").await, Ok(()));
        assert_eq!(api.delete_upload_release("500").await, Ok(()));
        assert!(api.delete_upload_release("501").await.is_err());
        assert_eq!(server.requests().len(), 3);
        // Um id que mudaria o caminho nem sai.
        assert!(api.delete_upload_release("../playlists/1").await.is_err());
        assert_eq!(server.requests().len(), 3);
    }
}
