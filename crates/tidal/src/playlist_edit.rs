//! A edição de playlists com ETag (adicionar, remover, reordenar) e a
//! capa custom enviada pelo upload assinado.
//!
//! Regras portadas do TidalFast (`labs/TidalFast/src/api/tidal/mod.rs`
//! `playlist_version`/`playlist_edit`/`add_playlist_items`/
//! `remove_playlist_indices`/`reorder_playlist`, `src/playlist_cover.rs` e
//! `api/tidal/uploads.rs`): toda mutação de itens lê um **ETag fresco**
//! (`playlists/{id}/items?limit=1&order=INDEX&orderDirection=ASC`, com
//! fallback em `playlists/{id}` quando o v1 quebra numa playlist com
//! vídeo) e manda esse etag em `If-None-Match`; um **412 repete a edição
//! UMA vez** com etag novo. A remoção é posicional: do índice mais alto
//! para o mais baixo, em chunks de no máximo 50. A capa passa pela
//! preparação limitada (≤ 20 MB, JPEG/PNG, ≤ 8192 px por lado, EXIF,
//! alpha no branco, downscale ≤ 640 e re-encode 640/480/320 × q90-60 até
//! o base64 caber em 256 KB), anuncia o artwork (`POST artworks`), envia
//! os bytes ao link assinado (PUT sem token, URL nunca logada) e ata o
//! artwork à playlist (`PATCH playlists/{id}/relationships/coverArt`).

use std::collections::HashSet;
use std::io::Cursor;

use base64::Engine;
use image::{ImageDecoder, ImageFormat, ImageReader};
use md5::Md5;
use sha2::{Digest, Sha256};
use tidalgpui_model as model;

use crate::api::{Base, TidalApi, WriteBody};
use crate::dto;
use crate::error::ApiError;

/// O teto de itens por página ao varrer os itens de uma playlist.
const ITEMS_LIMIT: u32 = 100;
/// As remoções vão em chunks de no máximo 50 índices (a regra do
/// `clear` do tidalapi): do mais alto para o mais baixo, para um chunk
/// não deslocar os índices do seguinte.
const REMOVE_CHUNK: usize = 50;
/// O TIDAL limita o corpo base64 inteiro do upload da capa a 256 KB.
const MAX_PAYLOAD: usize = 256_000;
/// A imagem de entrada: no máximo 20 MB.
const MAX_FILE: usize = 20 * 1024 * 1024;
/// Lado máximo da imagem decodificada.
const MAX_SIDE: u32 = 8192;
/// Teto de memória do decode (o buffer de saída conta antes de alocar).
const MAX_ALLOC: u64 = 128 * 1024 * 1024;
/// O lado máximo da capa preparada (preserva a proporção).
const COVER_MAX_SIDE: u32 = 640;

/// A versão atual de uma playlist: o `ETag` que toda edição de itens manda
/// em `If-None-Match` e o número de itens (o `toIndex` do append).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistEtag {
    pub etag: String,
    pub length: u32,
}

/// Uma chamada de edição de itens construída a partir da versão lida.
struct EditCall {
    method: reqwest::Method,
    path: String,
    query: Vec<(&'static str, String)>,
    form: Vec<(String, String)>,
}

impl TidalApi {
    /// A versão atual da playlist: o `ETag` e o número de itens lidos de
    /// `playlists/{id}/items?limit=1&offset=0&order=INDEX&orderDirection=ASC`
    /// (`totalNumberOfItems`). Quando o v1 responde 5xx (uma playlist com
    /// vídeo quebra a listagem), cai no `playlists/{id}` — o mesmo ETag,
    /// com `numberOfTracks + numberOfVideos` de itens.
    pub async fn playlist_etag(&self, id: &model::PlaylistId) -> Result<PlaylistEtag, ApiError> {
        let items = format!("playlists/{}/items", id.0);
        let query = [
            ("limit", "1".to_string()),
            ("offset", "0".to_string()),
            ("order", "INDEX".to_string()),
            ("orderDirection", "ASC".to_string()),
        ];
        match self
            .get_json_etag::<dto::catalog::PageDto<dto::catalog::WrappedTrackDto>>(
                Base::V1,
                &items,
                &query,
            )
            .await
        {
            Ok((page, etag)) => {
                let etag = etag.ok_or_else(|| {
                    ApiError::Decode("o TIDAL não mandou o ETag da playlist".into())
                })?;
                Ok(PlaylistEtag {
                    etag,
                    length: page.total_number_of_items.unwrap_or(0),
                })
            }
            // O v1 não lista essa playlist (vídeo nela): a playlist em si
            // traz o mesmo ETag e os contadores.
            Err(ApiError::Status { status, .. }) if status >= 500 => {
                let (counts, etag) = self
                    .get_json_etag::<dto::playlist_edit::PlaylistCountsDto>(
                        Base::V1,
                        &format!("playlists/{}", id.0),
                        &[],
                    )
                    .await?;
                let etag = etag.ok_or_else(|| {
                    ApiError::Decode("o TIDAL não mandou o ETag da playlist".into())
                })?;
                Ok(PlaylistEtag {
                    etag,
                    length: counts.length(),
                })
            }
            Err(error) => Err(error),
        }
    }

    /// Adiciona faixas na posição `to_index` (ou no fim, quando `None`):
    /// POST `playlists/{id}/items` com form `trackIds` (lista separada por
    /// vírgula), `toIndex` (a posição, ou o número de itens para o fim),
    /// `onArtifactNotFound=SKIP` e `onDupes=ADD`, com o etag fresco em
    /// `If-None-Match`; um 412 repete a edição UMA vez com etag novo.
    /// Devolve a nova versão da playlist.
    pub async fn add_tracks(
        &self,
        id: &model::PlaylistId,
        tracks: &[model::TrackId],
        to_index: Option<u32>,
    ) -> Result<PlaylistEtag, ApiError> {
        if tracks.is_empty() {
            return self.playlist_etag(id).await;
        }
        let joined = tracks
            .iter()
            .map(|track| track.0.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let path = format!("playlists/{}/items", id.0);
        self.playlist_edit(id, |version| EditCall {
            method: reqwest::Method::POST,
            path: path.clone(),
            query: Vec::new(),
            form: vec![
                ("trackIds".to_string(), joined.clone()),
                (
                    "toIndex".to_string(),
                    to_index.unwrap_or(version.length).to_string(),
                ),
                ("onArtifactNotFound".to_string(), "SKIP".to_string()),
                ("onDupes".to_string(), "ADD".to_string()),
            ],
        })
        .await?;
        self.playlist_etag(id).await
    }

    /// Remove os itens nessas posições (0-based, da ordem atual): ordena do
    /// maior para o menor, tira duplicatas e manda DELETE
    /// `playlists/{id}/items/{i,j,k}` em chunks de `REMOVE_CHUNK`, cada um
    /// com `order=INDEX&orderDirection=ASC`, etag fresco em
    /// `If-None-Match` e um 412 → uma retentativa com etag novo. Devolve a
    /// nova versão da playlist.
    pub async fn remove_tracks(
        &self,
        id: &model::PlaylistId,
        positions: &[u32],
    ) -> Result<PlaylistEtag, ApiError> {
        let mut positions = positions.to_vec();
        // Do mais alto para o mais baixo: um chunk não desloca os índices
        // dos chunks seguintes.
        positions.sort_unstable_by(|a, b| b.cmp(a));
        positions.dedup();
        for chunk in positions.chunks(REMOVE_CHUNK) {
            let list = chunk
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let path = format!("playlists/{}/items/{list}", id.0);
            let query = vec![
                ("order", "INDEX".to_string()),
                ("orderDirection", "ASC".to_string()),
            ];
            self.playlist_edit(id, |_version| EditCall {
                method: reqwest::Method::DELETE,
                path: path.clone(),
                query: query.clone(),
                form: Vec::new(),
            })
            .await?;
        }
        self.playlist_etag(id).await
    }

    /// As posições (0-based, na ordem atual) de CADA ocorrência das faixas
    /// pedidas: varre as páginas de `playlists/{id}/items` em ordem
    /// (`order=INDEX&orderDirection=ASC`); um vídeo ocupa a posição e fica
    /// como slot vazio, para as posições continuarem endereçáveis.
    pub async fn positions_of(
        &self,
        id: &model::PlaylistId,
        tracks: &[model::TrackId],
    ) -> Result<Vec<u32>, ApiError> {
        let wanted: HashSet<u64> = tracks.iter().map(|track| track.0).collect();
        let mut positions = Vec::new();
        let mut offset = 0u32;
        loop {
            let page: dto::catalog::PageDto<dto::catalog::WrappedTrackDto> = self
                .get_json(
                    Base::V1,
                    &format!("playlists/{}/items", id.0),
                    &[
                        ("offset", offset.to_string()),
                        ("limit", ITEMS_LIMIT.to_string()),
                        ("order", "INDEX".to_string()),
                        ("orderDirection", "ASC".to_string()),
                    ],
                )
                .await?;
            let base = page.offset.unwrap_or(offset);
            for (slot, entry) in page.items.iter().enumerate() {
                if let Some(track_id) = dto::playlist_edit::track_id_of(entry)
                    && wanted.contains(&track_id)
                {
                    positions.push(base + slot as u32);
                }
            }
            let limit = page.limit.unwrap_or(ITEMS_LIMIT);
            let total = page.total_number_of_items.unwrap_or(0);
            let next = base.saturating_add(limit);
            if page.items.is_empty() || u64::from(next) >= u64::from(total) {
                break;
            }
            offset = next;
        }
        Ok(positions)
    }

    /// Move o item na posição `range_start` para antes de `insert_before`:
    /// POST `playlists/{id}/items/{range_start}` com form `toIndex`, etag
    /// fresco em `If-None-Match` e um 412 → uma retentativa. Devolve a nova
    /// versão da playlist.
    pub async fn reorder_tracks(
        &self,
        id: &model::PlaylistId,
        range_start: u32,
        insert_before: u32,
    ) -> Result<PlaylistEtag, ApiError> {
        let path = format!("playlists/{}/items/{range_start}", id.0);
        self.playlist_edit(id, |_version| EditCall {
            method: reqwest::Method::POST,
            path: path.clone(),
            query: Vec::new(),
            form: vec![("toIndex".to_string(), insert_before.to_string())],
        })
        .await?;
        self.playlist_etag(id).await
    }

    /// Envia uma edição de itens com um etag fresco em `If-None-Match`;
    /// quando a playlist muda no meio (412), lê o etag de novo e repete a
    /// edição UMA vez.
    async fn playlist_edit(
        &self,
        id: &model::PlaylistId,
        make: impl Fn(&PlaylistEtag) -> EditCall,
    ) -> Result<(), ApiError> {
        let version = self.playlist_etag(id).await?;
        let call = make(&version);
        match self.send_edit(&version, &call).await {
            Err(ApiError::Status { status: 412, .. }) => {
                log::debug!("TIDAL playlists/{} 412; repetindo com etag novo", id.0);
                let version = self.playlist_etag(id).await?;
                let call = make(&version);
                self.send_edit(&version, &call).await
            }
            other => other,
        }
    }

    /// manda a edição com o etag da versão em `If-None-Match`.
    async fn send_edit(&self, version: &PlaylistEtag, call: &EditCall) -> Result<(), ApiError> {
        let headers = [("If-None-Match", version.etag.clone())];
        let body = (!call.form.is_empty()).then(|| WriteBody::Form(call.form.clone()));
        self.send_write(
            call.method.clone(),
            Base::V1,
            &call.path,
            &call.query,
            &headers,
            body,
        )
        .await?;
        Ok(())
    }

    /// Se a playlist é pública (`publicPlaylist` de `playlists/{id}`);
    /// `None` quando o TIDAL não diz.
    pub async fn playlist_visibility(
        &self,
        id: &model::PlaylistId,
    ) -> Result<Option<bool>, ApiError> {
        let dto: dto::playlist_edit::PlaylistVisibilityDto = self
            .get_json(Base::V1, &format!("playlists/{}", id.0), &[])
            .await?;
        Ok(dto.public_playlist)
    }

    /// Cria uma playlist (`POST playlists`, OpenAPI JSON:API) e a põe numa
    /// pasta quando `folder` vem. Devolve o id (o UUID do TIDAL) e o ETag
    /// da versão nova, lido da própria playlist. Vazia a descrição, ela não
    /// vai no corpo.
    pub async fn create_playlist(
        &self,
        title: &str,
        description: &str,
        public: bool,
        folder: Option<&str>,
    ) -> Result<(model::PlaylistId, String), ApiError> {
        let mut attributes =
            serde_json::json!({ "name": title, "accessType": access_type(public) });
        if !description.is_empty() {
            attributes["description"] = description.into();
        }
        let body = serde_json::json!({ "data": { "type": "playlists", "attributes": attributes } });
        let reply = self
            .send_write(
                reqwest::Method::POST,
                Base::OpenApi,
                "playlists",
                &[],
                &[],
                Some(WriteBody::JsonApi(body)),
            )
            .await?;
        let document: serde_json::Value = serde_json::from_str(&reply.body)
            .map_err(|error| ApiError::Decode(error.to_string()))?;
        let id = document["data"]["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| ApiError::Decode("o TIDAL não mandou o id da playlist".into()))?;
        let id = model::PlaylistId(id.to_string());
        if let Some(folder) = folder {
            self.move_playlists_to_folder(std::slice::from_ref(&id), Some(folder))
                .await?;
        }
        let version = self.playlist_etag(&id).await?;
        Ok((id, version.etag))
    }

    /// Edita título, descrição e público (`PATCH playlists/{id}`, OpenAPI).
    /// Campo `None` não vai no corpo, então fica como está. Público é
    /// `PUBLIC`; privado é `UNLISTED`.
    pub async fn update_playlist(
        &self,
        id: &model::PlaylistId,
        name: Option<&str>,
        description: Option<&str>,
        public: Option<bool>,
    ) -> Result<(), ApiError> {
        let mut attributes = serde_json::Map::new();
        if let Some(name) = name {
            attributes.insert("name".into(), name.into());
        }
        if let Some(description) = description {
            attributes.insert("description".into(), description.into());
        }
        if let Some(public) = public {
            attributes.insert("accessType".into(), access_type(public).into());
        }
        if attributes.is_empty() {
            return Ok(());
        }
        let body = serde_json::json!({
            "data": { "id": id.0, "type": "playlists", "attributes": attributes }
        });
        self.send_write(
            reqwest::Method::PATCH,
            Base::OpenApi,
            &format!("playlists/{}", id.0),
            &[],
            &[],
            Some(WriteBody::JsonApi(body)),
        )
        .await?;
        Ok(())
    }

    /// Apaga uma playlist própria (`DELETE playlists/{id}`) com o ETag da
    /// versão lida em `If-None-Match`; um 412 repete a edição UMA vez.
    pub async fn delete_playlist(&self, id: &model::PlaylistId) -> Result<(), ApiError> {
        let path = format!("playlists/{}", id.0);
        self.playlist_edit(id, |_version| EditCall {
            method: reqwest::Method::DELETE,
            path: path.clone(),
            query: Vec::new(),
            form: Vec::new(),
        })
        .await
    }

    /// A capa custom da playlist: prepara a imagem (validação e downscale
    /// limitados), anuncia o artwork (`POST artworks` no OpenAPI), envia
    /// os bytes ao link assinado (PUT, sem token, URL nunca logada) e ata o
    /// artwork à playlist (`PATCH playlists/{id}/relationships/coverArt`).
    pub async fn set_playlist_cover(
        &self,
        id: &model::PlaylistId,
        image: &[u8],
    ) -> Result<(), ApiError> {
        let cover = prepare_cover(image)?;
        let md5_hex = format!("{:x}", Md5::digest(&cover.jpeg));
        let (artwork_id, link) = self
            .create_artwork(&md5_hex, cover.jpeg.len() as u64)
            .await?;
        self.put_upload(&link, &cover.jpeg, "image/jpeg").await?;
        let body = serde_json::json!({
            "data": [{"id": artwork_id, "type": "artworks"}]
        });
        self.send_write(
            reqwest::Method::PATCH,
            Base::OpenApi,
            &format!("playlists/{}/relationships/coverArt", id.0),
            &[],
            &[],
            Some(WriteBody::JsonApi(body)),
        )
        .await?;
        Ok(())
    }

    /// Anuncia a capa (`POST artworks`): devolve o id do artwork e o link
    /// assinado para onde mandar a imagem.
    async fn create_artwork(
        &self,
        md5_hex: &str,
        size: u64,
    ) -> Result<(String, dto::playlist_edit::UploadLinkDto), ApiError> {
        let body = dto::playlist_edit::artwork_body(md5_hex, size);
        let reply = self
            .send_write(
                reqwest::Method::POST,
                Base::OpenApi,
                "artworks",
                &[],
                &[],
                Some(WriteBody::JsonApi(body)),
            )
            .await?;
        dto::playlist_edit::created_artwork(&reply.body)
    }

    /// Manda os bytes ao link assinado: sem token, sem log da URL.
    async fn put_upload(
        &self,
        link: &dto::playlist_edit::UploadLinkDto,
        bytes: &[u8],
        content_type: &str,
    ) -> Result<(), ApiError> {
        self.put_signed(&link.href, &link.method, &link.headers, content_type, bytes)
            .await
    }
}

/// O `accessType` do TIDAL: público é `PUBLIC`; o "privado" é `UNLISTED`
/// (fora das listas, aberta a quem tem o link), como o TIDAL faz.
fn access_type(public: bool) -> &'static str {
    if public { "PUBLIC" } else { "UNLISTED" }
}

/// A capa preparada para o upload: o JPEG re-encodeado (no máximo 640 px
/// de lado, alpha achatado no branco), o base64 dele (o limite do TIDAL é
/// sobre o corpo base64) e a uri `bytes://` dele.
#[derive(Clone, Debug)]
pub struct PreparedCover {
    pub jpeg: Vec<u8>,
    pub encoded: String,
    pub uri: String,
}

impl PreparedCover {
    /// Confirma pelo PIXEL — não pela URL — que a imagem remota é esta:
    /// metadados podem mudar, pixels diferentes não.
    pub fn matches_remote(&self, bytes: &[u8]) -> Result<bool, ApiError> {
        if bytes == self.jpeg {
            return Ok(true);
        }
        let remote = bounded_decode(bytes)?;
        let selected = bounded_decode(&self.jpeg)?;
        if (remote.width(), remote.height()) != (selected.width(), selected.height()) {
            return Ok(false);
        }
        Ok(remote.into_rgba8() == selected.into_rgba8())
    }
}

/// Prepara a capa: valida (≤ 20 MB, só JPEG/PNG, ≤ 8192 px por lado, ≤
/// 128 MB de decode, orientação EXIF aplicada), preserva a imagem e a
/// proporção no máximo 640 px de lado, aplana o alpha no branco e tenta
/// 640/480/320 × qualidade 90/80/70/60 até o base64 caber no limite de
/// 256 KB do TIDAL.
pub(crate) fn prepare_cover(bytes: &[u8]) -> Result<PreparedCover, ApiError> {
    let image = bounded_decode(bytes)?;
    // Preserva a imagem inteira e a proporção; aplana a transparência no
    // branco porque JPEG não tem alpha.
    let mut pixels = image.thumbnail(COVER_MAX_SIDE, COVER_MAX_SIDE).into_rgba8();
    for pixel in pixels.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
    let original = image::DynamicImage::ImageRgba8(pixels);
    for size in [640u32, 480, 320] {
        let rgb = original.thumbnail(size, size).into_rgb8();
        for quality in [90u8, 80, 70, 60] {
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
                .encode_image(&rgb)
                .map_err(|_| ApiError::Decode("a capa não pôde ser re-encodeada".into()))?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(&jpeg);
            if encoded.len() <= MAX_PAYLOAD {
                let uri = format!("bytes://playlist-cover-{:x}.jpg", Sha256::digest(&jpeg));
                return Ok(PreparedCover { jpeg, encoded, uri });
            }
        }
    }
    Err(ApiError::Decode(
        "a imagem é detalhada demais para o limite de upload do TIDAL".into(),
    ))
}

/// Decodifica com os limites: só JPEG/PNG, ≤ 8192 px por lado e ≤ 128 MB
/// de alocação; a orientação EXIF é aplicada depois do decode.
fn bounded_decode(bytes: &[u8]) -> Result<image::DynamicImage, ApiError> {
    if bytes.len() > MAX_FILE {
        return Err(ApiError::Decode("a imagem passa de 20 MB".into()));
    }
    let format = image::guess_format(bytes)
        .map_err(|_| ApiError::Decode("escolha uma imagem JPEG ou PNG".into()))?;
    if !matches!(format, ImageFormat::Jpeg | ImageFormat::Png) {
        return Err(ApiError::Decode("escolha uma imagem JPEG ou PNG".into()));
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits.clone());
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| ApiError::Decode("imagem inválida ou maior que 8192 px por lado".into()))?;
    // O from_decoder (para o EXIF) desvia do buffer que o ImageReader
    // reservaria: conta os pixels antes de alocar.
    limits
        .reserve(decoder.total_bytes())
        .and_then(|()| decoder.set_limits(limits))
        .map_err(|_| ApiError::Decode("a imagem precisa de muita memória".into()))?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = image::DynamicImage::from_decoder(decoder)
        .map_err(|_| ApiError::Decode("imagem inválida; tente outro JPEG ou PNG".into()))?;
    image.apply_orientation(orientation);
    Ok(image)
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use serde_json::Value;

    use super::*;
    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    const ID: &str = "11111111-aaaa-4bbb-8ccc-000000000003";

    fn playlist_id() -> model::PlaylistId {
        model::PlaylistId(ID.into())
    }

    fn items_path() -> String {
        format!("/v1/playlists/{ID}/items")
    }

    /// Uma página de itens só com o envelope e os ids/tipos pedidos.
    fn items_page(offset: u32, total: u32, slots: &[(&str, u64)]) -> String {
        let items: Vec<String> = slots
            .iter()
            .map(|(kind, id)| format!(r#"{{"item":{{"id":{id}}},"type":"{kind}"}}"#))
            .collect();
        format!(
            r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":{total},"items":[{}]}}"#,
            items.join(",")
        )
    }

    fn etag_page(total: u32, etag: &str) -> ScriptedResponse {
        ScriptedResponse::json(
            200,
            &format!(r#"{{"limit":1,"offset":0,"totalNumberOfItems":{total},"items":[]}}"#),
        )
        .with_header("ETag", etag)
    }

    /// Os campos do corpo de um form urlencoded.
    fn form_of(
        request: &crate::test_server::RecordedRequest,
    ) -> std::collections::HashMap<String, String> {
        url::form_urlencoded::parse(request.body.as_slice())
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect()
    }

    /// As requisições de um método cujo caminho começa com o prefixo (a
    /// query — `countryCode` e afins — vem junto no path registrado).
    fn requests_to(
        server: &TestServer,
        method: &str,
        prefix: &str,
    ) -> Vec<crate::test_server::RecordedRequest> {
        server
            .requests()
            .into_iter()
            .filter(|request| request.method == method && request.path.starts_with(prefix))
            .collect()
    }

    /// Criar playlist: o id é o `data.id` do OpenAPI (um UUID) e o ETag é o
    /// da versão nova, lido da própria playlist. O corpo leva nome,
    /// descrição e acesso (privada = `UNLISTED`).
    #[tokio::test]
    async fn create_playlist_returns_uuid_and_etag() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/v2/playlists",
            ScriptedResponse::json(
                201,
                &format!(r#"{{"data":{{"id":"{ID}","type":"playlists","attributes":{{"name":"Sexta"}}}}}}"#),
            ),
        );
        server.on("GET", &items_path(), etag_page(0, "\"c1\""));
        let (_tokens, api) = testing::api(&server);

        let (id, etag) = api
            .create_playlist("Sexta", "Para sexta", false, None)
            .await
            .expect("criar");
        assert_eq!(id, playlist_id());
        assert_eq!(etag, "\"c1\"");

        let posts = requests_to(&server, "POST", "/v2/playlists");
        assert_eq!(posts.len(), 1);
        let body: Value = serde_json::from_slice(&posts[0].body).expect("json");
        assert_eq!(body["data"]["type"], "playlists");
        assert_eq!(body["data"]["attributes"]["name"], "Sexta");
        assert_eq!(body["data"]["attributes"]["description"], "Para sexta");
        assert_eq!(body["data"]["attributes"]["accessType"], "UNLISTED");
    }

    /// Renomear manda só o que muda: o `name` no PATCH, sem `description`
    /// nem `accessType` (a descrição fica como está).
    #[tokio::test]
    async fn rename_playlist_keeps_description() {
        let server = TestServer::start().await;
        let path = format!("/v2/playlists/{ID}");
        server.on("PATCH", &path, ScriptedResponse::json(200, "{}"));
        let (_tokens, api) = testing::api(&server);

        api.update_playlist(&playlist_id(), Some("Novo nome"), None, None)
            .await
            .expect("renomear");

        let patches = requests_to(&server, "PATCH", &path);
        assert_eq!(patches.len(), 1);
        let body: Value = serde_json::from_slice(&patches[0].body).expect("json");
        assert_eq!(body["data"]["id"], ID);
        assert_eq!(body["data"]["attributes"]["name"], "Novo nome");
        assert!(body["data"]["attributes"].get("description").is_none());
        assert!(body["data"]["attributes"].get("accessType").is_none());
    }

    /// Apagar usa o ETag como as edições de itens: o DELETE leva o
    /// `If-None-Match` da versão lida; um 412 relê a versão e repete o
    /// DELETE UMA vez.
    #[tokio::test]
    async fn delete_playlist_412_retries_once() {
        let server = TestServer::start().await;
        let items = items_path();
        let path = format!("/v1/playlists/{ID}");
        server.on("GET", &items, etag_page(3, "\"v1\""));
        server.on(
            "DELETE",
            &path,
            ScriptedResponse::json(412, r#"{"status":412,"subStatus":null}"#),
        );
        server.on("GET", &items, etag_page(3, "\"v2\""));
        server.on("DELETE", &path, ScriptedResponse::json(204, ""));
        let (_tokens, api) = testing::api(&server);

        api.delete_playlist(&playlist_id())
            .await
            .expect("apagar com retry");

        let deletes = requests_to(&server, "DELETE", &path);
        assert_eq!(deletes.len(), 2, "o 412 repete o DELETE uma vez");
        assert_eq!(deletes[0].header("if-none-match"), Some("\"v1\""));
        assert_eq!(deletes[1].header("if-none-match"), Some("\"v2\""));
    }

    /// A visibilidade vem do `publicPlaylist`; sem o campo, desconhecida.
    #[tokio::test]
    async fn playlist_visibility_reads_public_flag() {
        let server = TestServer::start().await;
        let path = format!("/v1/playlists/{ID}");
        server.on(
            "GET",
            &path,
            ScriptedResponse::json(200, r#"{"publicPlaylist":true}"#),
        );
        server.on("GET", &path, ScriptedResponse::json(200, "{}"));
        let (_tokens, api) = testing::api(&server);

        assert_eq!(
            api.playlist_visibility(&playlist_id()).await.expect("ler"),
            Some(true)
        );
        assert_eq!(
            api.playlist_visibility(&playlist_id()).await.expect("ler"),
            None
        );
    }

    #[tokio::test]
    async fn etag_add_with_412_retry() {
        let server = TestServer::start().await;
        let items = items_path();
        // 1ª leitura de etag, 412 no POST, 2ª leitura, POST de vez,
        // leitura final da versão nova.
        server.on("GET", &items, etag_page(3, "\"v1\""));
        server.on(
            "POST",
            &items,
            ScriptedResponse::json(412, r#"{"status":412,"subStatus":null}"#),
        );
        server.on("GET", &items, etag_page(3, "\"v2\""));
        server.on(
            "POST",
            &items,
            ScriptedResponse::json(
                200,
                r#"{"lastUpdated":"2026-11-27T00:00:00","addedItemIds":["77646168"]}"#,
            )
            .with_header("ETag", "\"v3\""),
        );
        server.on("GET", &items, etag_page(4, "\"v3\""));
        let (_tokens, api) = testing::api(&server);

        let etag = api
            .add_tracks(&playlist_id(), &[model::TrackId(77_646_168)], None)
            .await
            .expect("add com retry");
        assert_eq!(
            etag,
            PlaylistEtag {
                etag: "\"v3\"".into(),
                length: 4
            }
        );

        let posts = requests_to(&server, "POST", &items);
        assert_eq!(posts.len(), 2, "o 412 repete o POST uma vez");
        assert_eq!(posts[0].header("if-none-match"), Some("\"v1\""));
        assert_eq!(posts[1].header("if-none-match"), Some("\"v2\""));
        let form = form_of(&posts[1]);
        assert_eq!(form["trackIds"], "77646168");
        assert_eq!(form["toIndex"], "3", "append usa o número de itens");
        assert_eq!(form["onArtifactNotFound"], "SKIP");
        assert_eq!(form["onDupes"], "ADD");
    }

    #[tokio::test]
    async fn add_appends_with_dupe_skip_flags() {
        let server = TestServer::start().await;
        let items = items_path();
        // Todo o script vem antes das chamadas: a última resposta
        // registrada é a que se repete, então registrar no meio do teste
        // enfileira depois dela.
        server.on("GET", &items, etag_page(7, "\"e1\""));
        server.on(
            "POST",
            &items,
            ScriptedResponse::json(200, r#"{"addedItemIds":["1","2"]}"#)
                .with_header("ETag", "\"e2\""),
        );
        server.on("GET", &items, etag_page(9, "\"e2\""));
        server.on("GET", &items, etag_page(7, "\"e3\""));
        server.on(
            "POST",
            &items,
            ScriptedResponse::json(200, r#"{"addedItemIds":["5"]}"#).with_header("ETag", "\"e4\""),
        );
        server.on("GET", &items, etag_page(8, "\"e4\""));
        server.on("GET", &items, etag_page(8, "\"e5\""));
        let (_tokens, api) = testing::api(&server);

        let etag = api
            .add_tracks(
                &playlist_id(),
                &[model::TrackId(1), model::TrackId(2)],
                Some(0),
            )
            .await
            .expect("add no topo");
        assert_eq!(etag.length, 9);

        let posts = requests_to(&server, "POST", &items);
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].header("if-none-match"), Some("\"e1\""));
        let form = form_of(&posts[0]);
        assert_eq!(form["trackIds"], "1,2", "a lista vai vírgula a vírgula");
        assert_eq!(form["toIndex"], "0", "posição pedida é respeitada");
        assert_eq!(form["onArtifactNotFound"], "SKIP");
        assert_eq!(form["onDupes"], "ADD", "duplicata entra de novo");

        // Append (sem posição) usa o total lido; lista vazia nem chama a
        // mutação.
        api.add_tracks(&playlist_id(), &[model::TrackId(5)], None)
            .await
            .expect("append");
        let posts = requests_to(&server, "POST", &items);
        assert_eq!(posts.len(), 2);
        assert_eq!(form_of(&posts[1])["toIndex"], "7", "append = fim da lista");

        let before = server.requests().len();
        let etag = api
            .add_tracks(&playlist_id(), &[], None)
            .await
            .expect("lista vazia");
        assert_eq!(etag.length, 8);
        assert_eq!(
            requests_to(&server, "POST", &items).len(),
            2,
            "sem faixas não há mutação"
        );
        assert!(server.requests().len() > before, "só a leitura de etag");
    }

    #[tokio::test]
    async fn remove_maps_positions_desc() {
        let server = TestServer::start().await;
        let items = items_path();
        // Varredura em páginas: página 1 com faixa, vídeo e faixa; página 2
        // com a faixa repetida e outra — o vídeo ocupa a posição 1 (slot
        // vazio).
        server.on(
            "GET",
            &items,
            ScriptedResponse::json(
                200,
                &items_page(
                    0,
                    103,
                    &[
                        ("track", 77_646_168),
                        ("video", 12_345),
                        ("track", 77_646_169),
                    ],
                ),
            ),
        );
        server.on(
            "GET",
            &items,
            ScriptedResponse::json(
                200,
                &items_page(100, 103, &[("track", 77_646_168), ("track", 333)]),
            ),
        );
        // A remoção: leitura de etag, DELETE, leitura final.
        server.on("GET", &items, etag_page(103, "\"r1\""));
        server.on(
            "DELETE",
            &format!("/v1/playlists/{ID}/items/101,100,0"),
            ScriptedResponse::json(200, r#"{"lastUpdated":"x"}"#).with_header("ETag", "\"r2\""),
        );
        server.on("GET", &items, etag_page(100, "\"r2\""));
        let (_tokens, api) = testing::api(&server);

        let positions = api
            .positions_of(
                &playlist_id(),
                &[model::TrackId(77_646_168), model::TrackId(333)],
            )
            .await
            .expect("posições");
        assert_eq!(
            positions,
            vec![0, 100, 101],
            "cada ocorrência, na ordem; o vídeo no slot 1 não conta"
        );

        let etag = api
            .remove_tracks(&playlist_id(), &positions)
            .await
            .expect("remove");
        assert_eq!(
            etag,
            PlaylistEtag {
                etag: "\"r2\"".into(),
                length: 100
            }
        );

        let deletes = requests_to(
            &server,
            "DELETE",
            &format!("/v1/playlists/{ID}/items/101,100,0"),
        );
        assert_eq!(deletes.len(), 1);
        assert_eq!(deletes[0].header("if-none-match"), Some("\"r1\""));
        assert!(
            deletes[0].path.contains("order=INDEX"),
            "{}",
            deletes[0].path
        );
        assert!(
            deletes[0].path.contains("orderDirection=ASC"),
            "{}",
            deletes[0].path
        );
    }

    #[tokio::test]
    async fn remove_chunked_highest_first() {
        let server = TestServer::start().await;
        let items = items_path();
        let positions: Vec<u32> = (0..120).collect();
        // Cada chunk lê um etag e faz um DELETE; no fim, a leitura final.
        let mut chunk_lists = Vec::new();
        let mut sorted = positions.clone();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        for chunk in sorted.chunks(REMOVE_CHUNK) {
            let list = chunk
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            chunk_lists.push(list.clone());
            server.on("GET", &items, etag_page(120, &format!("\"c{list}\"")));
            server.on(
                "DELETE",
                &format!("/v1/playlists/{ID}/items/{list}"),
                ScriptedResponse::json(200, "{}").with_header("ETag", &format!("\"d{list}\"")),
            );
        }
        server.on("GET", &items, etag_page(0, "\"final\""));
        let (_tokens, api) = testing::api(&server);

        let etag = api
            .remove_tracks(&playlist_id(), &positions)
            .await
            .expect("remove em chunks");
        assert_eq!(
            etag,
            PlaylistEtag {
                etag: "\"final\"".into(),
                length: 0
            }
        );

        let deletes: Vec<String> = server
            .requests()
            .into_iter()
            .filter(|request| request.method == "DELETE")
            .map(|request| {
                request
                    .path
                    .split('?')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect();
        let expected: Vec<String> = chunk_lists
            .iter()
            .map(|list| format!("/v1/playlists/{ID}/items/{list}"))
            .collect();
        assert_eq!(deletes, expected, "chunks de 50, do maior para o menor");
        // O primeiro chunk cobre os 50 índices mais altos.
        assert!(expected[0].contains("119,118"), "{}", expected[0]);
        assert!(expected[0].ends_with(",70"), "{}", expected[0]);
        assert!(
            expected[2].starts_with("/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/items/19,"),
            "{}",
            expected[2]
        );
        // Cada DELETE saiu com o etag lido antes dele.
        let all = server.requests();
        let delete_positions: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, request)| request.method == "DELETE")
            .map(|(index, _)| index)
            .collect();
        for (chunk_index, delete_at) in delete_positions.iter().enumerate() {
            let etag = format!("\"c{}\"", chunk_lists[chunk_index]);
            assert_eq!(
                all[*delete_at].header("if-none-match"),
                Some(etag.as_str()),
                "chunk {} sai com o etag fresco",
                chunk_index
            );
        }
    }

    #[tokio::test]
    async fn reorder_moves_range() {
        let server = TestServer::start().await;
        let items = items_path();
        server.on("GET", &items, etag_page(5, "\"m1\""));
        server.on(
            "POST",
            &format!("/v1/playlists/{ID}/items/4"),
            ScriptedResponse::json(200, r#"{"lastUpdated":"x"}"#).with_header("ETag", "\"m2\""),
        );
        server.on("GET", &items, etag_page(5, "\"m2\""));
        let (_tokens, api) = testing::api(&server);

        let etag = api
            .reorder_tracks(&playlist_id(), 4, 1)
            .await
            .expect("reorder");
        assert_eq!(
            etag,
            PlaylistEtag {
                etag: "\"m2\"".into(),
                length: 5
            }
        );

        let posts = requests_to(&server, "POST", &format!("/v1/playlists/{ID}/items/4"));
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].header("if-none-match"), Some("\"m1\""));
        assert_eq!(form_of(&posts[0])["toIndex"], "1");
    }

    #[tokio::test]
    async fn playlist_etag_falls_back_when_v1_breaks_on_a_video() {
        let server = TestServer::start().await;
        let items = items_path();
        // O v1 quebra (500 de vez) numa playlist com vídeo: cai no
        // playlists/{id}, que traz o mesmo ETag e os contadores.
        server.on(
            "GET",
            &items,
            ScriptedResponse::json(500, r#"{"status":500,"subStatus":999}"#),
        );
        server.on(
            "GET",
            &format!("/v1/playlists/{ID}"),
            ScriptedResponse::json(200, r#"{"uuid":"11111111-aaaa-4bbb-8ccc-000000000003","numberOfTracks":2,"numberOfVideos":1}"#)
                .with_header("ETag", "\"p1\""),
        );
        let (_tokens, api) = testing::api(&server);

        let etag = api.playlist_etag(&playlist_id()).await.expect("fallback");
        // O vídeo conta no total (numberOfTracks + numberOfVideos).
        assert_eq!(
            etag,
            PlaylistEtag {
                etag: "\"p1\"".into(),
                length: 3
            }
        );
    }

    /// Um PNG sintético gerado na hora (sem binário no repositório).
    fn png_bytes(width: u32, height: u32, pixel: image::Rgba<u8>) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(width, height, pixel);
        let mut cursor = Cursor::new(Vec::new());
        image
            .write_to(&mut cursor, image::ImageFormat::Png)
            .expect("png");
        cursor.into_inner()
    }

    #[tokio::test]
    async fn cover_downscaled_to_fit() {
        // 1200x600 transparente: deve virar um JPEG 640x320 (proporção
        // preservada, alpha no branco) dentro do limite de 256 KB.
        let png = png_bytes(1200, 600, image::Rgba([0, 0, 0, 0]));
        let server = TestServer::start().await;
        let upload_href = format!("{}/upload/cover-1?sig=segredo", server.base_url());
        let artworks_reply = serde_json::json!({
            "data": {
                "id": "art-1",
                "type": "artworks",
                "attributes": {
                    "sourceFile": {
                        "md5Hash": "qualquer",
                        "size": 1,
                        "uploadLink": {
                            "href": upload_href,
                            "meta": {"method": "PUT", "headers": {"Content-MD5": "zz"}},
                        },
                    },
                },
            }
        });
        server.on(
            "POST",
            "/v2/artworks",
            ScriptedResponse::json(201, &artworks_reply.to_string()),
        );
        server.on("PUT", "/upload/cover-1", ScriptedResponse::json(200, "{}"));
        server.on(
            "PATCH",
            &format!("/v2/playlists/{ID}/relationships/coverArt"),
            ScriptedResponse::json(200, "{}"),
        );
        let (_tokens, api) = testing::api(&server);

        api.set_playlist_cover(&playlist_id(), &png)
            .await
            .expect("capa");

        // O anúncio traz mediaType IMAGE, o md5 hex e o tamanho do JPEG.
        let posts = requests_to(&server, "POST", "/v2/artworks");
        assert_eq!(posts.len(), 1);
        let body: serde_json::Value = serde_json::from_str(&posts[0].body_text()).expect("json");
        assert_eq!(body["data"]["type"], "artworks");
        assert_eq!(body["data"]["attributes"]["mediaType"], "IMAGE");
        let puts = requests_to(&server, "PUT", "/upload/cover-1");
        assert_eq!(puts.len(), 1);
        assert_eq!(puts[0].header("content-type"), Some("image/jpeg"));
        assert_eq!(
            puts[0].header("content-md5"),
            Some("zz"),
            "headers do link vão no PUT"
        );
        assert!(
            !puts[0].header("authorization").is_some(),
            "o upload assinado não leva token"
        );
        let sent = puts[0].body.clone();
        assert_eq!(
            body["data"]["attributes"]["sourceFile"]["md5Hash"],
            format!("{:x}", Md5::digest(&sent))
        );
        assert_eq!(
            body["data"]["attributes"]["sourceFile"]["size"],
            sent.len() as u64
        );
        // O corpo enviado é o JPEG re-encodeado: 640x320, tudo branco
        // (alpha 0 achatado no branco).
        let decoded = image::load_from_memory(&sent)
            .expect("jpeg enviado")
            .into_rgb8();
        assert_eq!(decoded.dimensions(), (640, 320));
        assert!(decoded.pixels().all(|p| p.0.iter().all(|v| *v >= 250)));
        // E o PATCH ata o artwork à playlist.
        let patches = requests_to(
            &server,
            "PATCH",
            &format!("/v2/playlists/{ID}/relationships/coverArt"),
        );
        assert_eq!(patches.len(), 1);
        let body: serde_json::Value = serde_json::from_str(&patches[0].body_text()).expect("json");
        assert_eq!(
            body,
            serde_json::json!({"data": [{"id": "art-1", "type": "artworks"}]})
        );
    }

    #[tokio::test]
    async fn cover_rejects_oversized() {
        let server = TestServer::start().await;
        let (_tokens, api) = testing::api(&server);
        // Passa de 20 MB: recusado antes de qualquer chamada.
        let huge = vec![0u8; MAX_FILE + 1];
        let error = api
            .set_playlist_cover(&playlist_id(), &huge)
            .await
            .expect_err("grande demais");
        assert!(matches!(error, ApiError::Decode(_)), "{error:?}");
        assert!(server.requests().is_empty(), "nem foi à rede");

        // Formatos que não são JPEG/PNG e imagem maior que 8192 px por
        // lado também são recusados na preparação.
        assert!(prepare_cover(b"not an image").is_err());
        assert!(prepare_cover(b"GIF89a").is_err());
        let wide = png_bytes(8193, 1, image::Rgba([1, 2, 3, 255]));
        let error = prepare_cover(&wide).expect_err("8193 px de lado");
        assert!(matches!(error, ApiError::Decode(_)), "{error:?}");
        // 8192 ainda passa no limite de lado.
        let edge = png_bytes(8192, 1, image::Rgba([1, 2, 3, 255]));
        let cover = prepare_cover(&edge).expect("8192 px passa");
        assert!(cover.encoded.len() <= MAX_PAYLOAD);
    }

    #[test]
    fn cover_prepare_downscales_and_fits_the_payload() {
        let png = png_bytes(1200, 600, image::Rgba([200, 20, 40, 255]));
        let cover = prepare_cover(&png).expect("prepara");
        assert!(cover.encoded.len() <= MAX_PAYLOAD, "base64 cabe em 256 KB");
        assert!(cover.uri.starts_with("bytes://playlist-cover-"));
        assert!(cover.uri.ends_with(".jpg"));
        let decoded = image::load_from_memory(&cover.jpeg)
            .expect("jpeg")
            .into_rgb8();
        assert_eq!(decoded.dimensions(), (640, 320), "proporção preservada");
        // A cor original prevalece (não é o branco do alpha).
        let pixel = decoded.get_pixel(320, 160);
        assert!(pixel.0[0] > 150 && pixel.0[1] < 80, "{pixel:?}");
    }

    #[test]
    fn cover_prepare_handles_detailed_images_and_matches_remote_by_pixels() {
        // Ruído 800x800: detalhado, mas o re-encode em 320/q60 ainda cabe.
        let mut state = 17_u32;
        let image = image::RgbImage::from_fn(800, 800, |_, _| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgb([state as u8, (state >> 8) as u8, (state >> 16) as u8])
        });
        let mut cursor = Cursor::new(Vec::new());
        image
            .write_to(&mut cursor, image::ImageFormat::Png)
            .expect("png");
        let cover = prepare_cover(&cursor.into_inner()).expect("cabe");
        assert!(cover.encoded.len() <= MAX_PAYLOAD);

        // A confirmação remota compara pixels, não a URL: mesmo pixel em
        // outro contêiner (PNG) é a mesma capa; pixel diferente, não.
        assert!(cover.matches_remote(&cover.jpeg).expect("igual"));
        let as_png = {
            let decoded = image::load_from_memory(&cover.jpeg).expect("jpeg");
            let mut cursor = Cursor::new(Vec::new());
            decoded
                .write_to(&mut cursor, image::ImageFormat::Png)
                .expect("png");
            cursor.into_inner()
        };
        assert!(cover.matches_remote(&as_png).expect("mesmo pixel em PNG"));
        let other = png_bytes(640, 320, image::Rgba([0, 0, 0, 255]));
        assert!(!cover.matches_remote(&other).expect("pixel diferente"));
        assert!(cover.matches_remote(b"not an image").is_err());
    }
}
