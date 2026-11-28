//! Os DTOs da edição de playlist (etag) e do upload da capa: os
//! contadores da playlist (o fallback quando o v1 quebra com vídeo na
//! lista), o id da faixa de cada entrada embrulhada (vídeo ocupa a posição
//! e fica sem id) e o anúncio/parse do `artworks` com o link de upload
//! assinado — as formas são as do OpenAPI do TIDAL (o mesmo que o
//! TidalFast usa em `api/tidal/uploads.rs`).

use serde_json::Value;

use super::catalog::WrappedTrackDto;
use crate::error::ApiError;

/// A playlist só pelos contadores (`playlists/{id}` quando o v1 quebra):
/// o número de itens é `numberOfTracks + numberOfVideos` (um vídeo não
/// entra em `numberOfTracks`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct PlaylistCountsDto {
    pub number_of_tracks: Option<u32>,
    pub number_of_videos: Option<u32>,
}

impl PlaylistCountsDto {
    pub(crate) fn length(&self) -> u32 {
        self.number_of_tracks.unwrap_or(0) + self.number_of_videos.unwrap_or(0)
    }
}

/// O que o `playlists/{id}` diz sobre quem pode ver a playlist.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct PlaylistVisibilityDto {
    pub public_playlist: Option<bool>,
}

/// O id da faixa de uma entrada embrulhada da lista de itens, quando a
/// entrada é faixa; um vídeo ocupa a posição e vale `None` (o slot fica
/// vazio, para as posições continuarem endereçáveis).
pub(crate) fn track_id_of(entry: &WrappedTrackDto) -> Option<u64> {
    let is_track = entry
        .kind
        .as_deref()
        .is_none_or(|kind| kind.eq_ignore_ascii_case("track"));
    if is_track {
        entry.item.as_ref().map(|item| item.id)
    } else {
        None
    }
}

/// O link de upload assinado (`uploadLink`): `href`, `meta.method` e
/// `meta.headers`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UploadLinkDto {
    pub href: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
}

/// O `uploadLink` dentro dos atributos de um `sourceFile`.
pub(crate) fn parse_upload_link(attributes: &Value) -> Option<UploadLinkDto> {
    let link = &attributes["uploadLink"];
    let href = link["href"].as_str().filter(|href| !href.is_empty())?;
    let headers = link["meta"]["headers"]
        .as_object()
        .map(|headers| {
            headers
                .iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Some(UploadLinkDto {
        href: href.to_string(),
        method: link["meta"]["method"].as_str().unwrap_or("PUT").to_string(),
        headers,
    })
}

/// O corpo do anúncio de um artwork (`POST artworks`, JSON:API).
pub(crate) fn artwork_body(md5_hex: &str, size: u64) -> Value {
    serde_json::json!({
        "data": {
            "type": "artworks",
            "attributes": {
                "mediaType": "IMAGE",
                "sourceFile": {"md5Hash": md5_hex, "size": size},
            },
        }
    })
}

/// O id do artwork criado e o link para mandar a imagem:
/// `data.id` e `data.attributes.sourceFile.uploadLink`.
pub(crate) fn created_artwork(body: &str) -> Result<(String, UploadLinkDto), ApiError> {
    let document: Value =
        serde_json::from_str(body).map_err(|error| ApiError::Decode(error.to_string()))?;
    let id = document["data"]["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| ApiError::Decode("o TIDAL não devolveu o id do artwork".into()))?
        .to_string();
    let link = parse_upload_link(&document["data"]["attributes"]["sourceFile"])
        .ok_or_else(|| ApiError::Decode("o TIDAL não deu o endereço de upload".into()))?;
    Ok((id, link))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::catalog::{PageDto, TrackDto};

    #[test]
    fn counts_add_tracks_and_videos() {
        let dto: PlaylistCountsDto =
            serde_json::from_str(r#"{"numberOfTracks":2,"numberOfVideos":1}"#).expect("dto");
        assert_eq!(dto.length(), 3);
        let empty: PlaylistCountsDto = serde_json::from_str(r"{}").expect("vazio");
        assert_eq!(empty.length(), 0);
    }

    #[test]
    fn wrapped_entries_map_tracks_only() {
        let page: PageDto<WrappedTrackDto> = serde_json::from_str(
            r#"{"limit":2,"offset":0,"totalNumberOfItems":2,"items":[
                {"item":{"id":77646168,"title":"Get Lucky"},"type":"track"},
                {"item":{"id":12345,"title":"Get Lucky (Video)"},"type":"video"}
            ]}"#,
        )
        .expect("página");
        assert_eq!(track_id_of(&page.items[0]), Some(77_646_168));
        assert_eq!(track_id_of(&page.items[1]), None, "vídeo é slot vazio");
        // Entrada sem `type` é faixa (o padrão do v1).
        let entry: WrappedTrackDto = serde_json::from_str(r#"{"item":{"id":1}}"#).expect("entrada");
        assert_eq!(track_id_of(&entry), Some(1));
        // Entrada sem item não tem id.
        let entry: WrappedTrackDto = serde_json::from_str(r#"{"type":"track"}"#).expect("vazia");
        assert_eq!(track_id_of(&entry), None);
    }

    #[test]
    fn artwork_body_and_created_parse() {
        let body = artwork_body("abc123", 42);
        assert_eq!(body["data"]["type"], "artworks");
        assert_eq!(body["data"]["attributes"]["mediaType"], "IMAGE");
        assert_eq!(
            body["data"]["attributes"]["sourceFile"]["md5Hash"],
            "abc123"
        );
        assert_eq!(body["data"]["attributes"]["sourceFile"]["size"], 42);

        let reply = r#"{"data":{"id":"art-1","type":"artworks","attributes":{"sourceFile":{
            "md5Hash":"abc123","size":42,
            "uploadLink":{"href":"https://upload.example/x?sig=segredo",
                "meta":{"method":"PUT","headers":{"Content-MD5":"zz","x-amz-meta-a":"b"}}}
        }}}}"#;
        let (id, link) = created_artwork(reply).expect("parse");
        assert_eq!(id, "art-1");
        assert_eq!(link.method, "PUT");
        assert_eq!(link.href, "https://upload.example/x?sig=segredo");
        assert_eq!(
            link.headers,
            vec![
                ("Content-MD5".to_string(), "zz".to_string()),
                ("x-amz-meta-a".to_string(), "b".to_string())
            ]
        );
        // Sem uploadLink ou sem id: erro legível, sem vazar o corpo.
        assert!(created_artwork(r#"{"data":{"id":"a","attributes":{"sourceFile":{}}}}"#).is_err());
        assert!(created_artwork(r#"{"data":{"attributes":{}}}"#).is_err());
        let err = created_artwork("não é json").expect_err("corpo ruim");
        let debug = format!("{err:?}");
        assert!(!debug.contains("segredo"), "{debug}");
    }

    #[test]
    fn track_dto_id_accepts_text_ids() {
        let dto: TrackDto = serde_json::from_str(r#"{"id":"77646168"}"#).expect("texto");
        assert_eq!(dto.id, 77_646_168);
    }
}
