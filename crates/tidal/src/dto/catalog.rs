//! Os DTOs do catálogo (`v1/tracks`, `v1/albums`, `v1/artists` e as
//! listas paginadas) e a conversão para o `model`, num só lugar para os
//! endpoints e a busca reutilizarem.

use super::text;
use serde::Deserialize;
use tidalgpui_model as model;

/// O id do TIDAL: chega como número, mas alguns endpoints o mandam como
/// texto.
pub(crate) fn id_u64<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum RawId {
        Number(u64),
        Text(String),
    }
    match RawId::deserialize(deserializer)? {
        RawId::Number(id) => Ok(id),
        RawId::Text(id) => id.trim().parse::<u64>().map_err(serde::de::Error::custom),
    }
}

/// Um campo que veio `null` vale o padrão (o TIDAL manda `null` em listas).
pub(crate) fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// O artista: sozinho no `v1/artists/{id}` e dentro de faixas e álbuns.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ArtistDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub name: Option<String>,
    pub picture: Option<String>,
}

impl ArtistDto {
    pub(crate) fn into_artist_ref(self) -> model::ArtistRef {
        model::ArtistRef {
            id: model::ArtistId(self.id),
            name: text(&self.name).unwrap_or_default().to_string(),
        }
    }

    pub(crate) fn into_artist(self) -> model::Artist {
        model::Artist {
            id: model::ArtistId(self.id),
            name: text(&self.name).unwrap_or_default().to_string(),
            picture: text(&self.picture).map(|uuid| model::Image(uuid.to_string())),
        }
    }
}

/// Os artistas da resposta: a lista, ou o campo único quando a lista não
/// veio (alguns endpoints mandam só `artist`).
pub(crate) fn artist_refs(
    single: Option<ArtistDto>,
    list: Vec<ArtistDto>,
) -> Vec<model::ArtistRef> {
    let mut artists = list;
    if artists.is_empty() {
        artists.extend(single);
    }
    artists
        .into_iter()
        .map(ArtistDto::into_artist_ref)
        .collect()
}

/// O álbum resumido que a faixa traz (`track.album`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AlbumRefDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub title: Option<String>,
    pub cover: Option<String>,
}

impl AlbumRefDto {
    pub(crate) fn into_album_ref(self) -> model::AlbumRef {
        model::AlbumRef {
            id: model::AlbumId(self.id),
            title: text(&self.title).unwrap_or_default().to_string(),
            cover: text(&self.cover).map(|uuid| model::Image(uuid.to_string())),
        }
    }
}

/// A faixa (`v1/tracks/{id}` e os itens das listas paginadas).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct TrackDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub title: Option<String>,
    pub version: Option<String>,
    /// Segundos.
    pub duration: Option<u32>,
    pub track_number: Option<u32>,
    pub volume_number: Option<u32>,
    pub explicit: Option<bool>,
    pub audio_quality: Option<String>,
    pub allow_streaming: Option<bool>,
    pub stream_ready: Option<bool>,
    pub artist: Option<ArtistDto>,
    #[serde(deserialize_with = "null_default")]
    pub artists: Vec<ArtistDto>,
    pub album: Option<AlbumRefDto>,
}

impl TrackDto {
    pub(crate) fn into_track(self) -> model::Track {
        model::Track {
            id: model::TrackId(self.id),
            title: text(&self.title).unwrap_or_default().to_string(),
            version: text(&self.version).map(str::to_string),
            duration_secs: self.duration.unwrap_or(0),
            track_number: self.track_number.unwrap_or(0),
            volume_number: self.volume_number.unwrap_or(0),
            explicit: self.explicit.unwrap_or(false),
            quality: text(&self.audio_quality).and_then(model::AudioQuality::from_api),
            streamable: self.stream_ready.unwrap_or(false) || self.allow_streaming.unwrap_or(false),
            artists: artist_refs(self.artist, self.artists),
            album: self.album.map(AlbumRefDto::into_album_ref),
        }
    }
}

/// O álbum (`v1/albums/{id}`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AlbumDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub title: Option<String>,
    /// Segundos.
    pub duration: Option<u32>,
    pub number_of_tracks: Option<u32>,
    pub release_date: Option<String>,
    pub cover: Option<String>,
    pub explicit: Option<bool>,
    pub audio_quality: Option<String>,
    pub artist: Option<ArtistDto>,
    #[serde(deserialize_with = "null_default")]
    pub artists: Vec<ArtistDto>,
}

impl AlbumDto {
    pub(crate) fn into_album(self) -> model::Album {
        model::Album {
            id: model::AlbumId(self.id),
            title: text(&self.title).unwrap_or_default().to_string(),
            cover: text(&self.cover).map(|uuid| model::Image(uuid.to_string())),
            release_date: text(&self.release_date).map(str::to_string),
            number_of_tracks: self.number_of_tracks.unwrap_or(0),
            duration_secs: self.duration.unwrap_or(0),
            explicit: self.explicit.unwrap_or(false),
            quality: text(&self.audio_quality).and_then(model::AudioQuality::from_api),
            artists: artist_refs(self.artist, self.artists),
        }
    }
}

/// O envelope `limit`/`offset`/`totalNumberOfItems` das listas do v1.
#[derive(Debug, serde::Deserialize)]
#[serde(
    default,
    rename_all = "camelCase",
    bound(deserialize = "T: serde::Deserialize<'de>")
)]
pub(crate) struct PageDto<T> {
    pub limit: Option<u32>,
    pub offset: Option<u32>,
    pub total_number_of_items: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub items: Vec<T>,
}

impl<T> Default for PageDto<T> {
    fn default() -> Self {
        Self {
            limit: None,
            offset: None,
            total_number_of_items: None,
            items: Vec::new(),
        }
    }
}

impl<T> PageDto<T> {
    /// A página do `model` com cada entrada convertido. O `limit` é o que
    /// a resposta trouxe; sem ele, o que foi pedido (a janela que se
    /// tentou cobrir).
    pub(crate) fn into_page<U>(
        self,
        asked_limit: u32,
        convert: impl FnMut(T) -> U,
    ) -> model::Page<U> {
        model::Page {
            items: self.items.into_iter().map(convert).collect(),
            offset: self.offset.unwrap_or(0),
            limit: self.limit.unwrap_or(asked_limit),
            total: self.total_number_of_items.unwrap_or(0),
        }
    }
}

/// A playlist (`v1/playlists/{uuid}`): o uuid é o id e as capas
/// (`image`/`squareImage`) são uuids de imagem.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct PlaylistDto {
    pub uuid: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub creator: Option<CreatorDto>,
    pub image: Option<String>,
    pub square_image: Option<String>,
    pub number_of_tracks: Option<u32>,
    /// Segundos.
    pub duration: Option<u32>,
}

/// O criador da playlist (`{id, name}`); playlists de usuário nem sempre
/// trazem o nome.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct CreatorDto {
    pub name: Option<String>,
}

impl PlaylistDto {
    pub(crate) fn into_playlist(self) -> model::Playlist {
        model::Playlist {
            id: model::PlaylistId(text(&self.uuid).unwrap_or_default().to_string()),
            title: text(&self.title).unwrap_or_default().to_string(),
            description: text(&self.description).map(str::to_string),
            creator_name: self
                .creator
                .and_then(|creator| text(&creator.name).map(str::to_string)),
            image: text(&self.image).map(|uuid| model::Image(uuid.to_string())),
            square_image: text(&self.square_image).map(|uuid| model::Image(uuid.to_string())),
            number_of_tracks: self.number_of_tracks.unwrap_or(0),
            duration_secs: self.duration.unwrap_or(0),
        }
    }
}

/// `{ "item": {…faixa…}, "type": "track" }`: como as listas de itens de
/// playlist e mix embrulham cada entrada (vídeos entram como `video`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct WrappedTrackDto {
    pub item: Option<TrackDto>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

impl WrappedTrackDto {
    /// Vídeos andam junto nas listas; este cliente toca só faixa.
    fn is_track(&self) -> bool {
        self.kind
            .as_deref()
            .is_none_or(|kind| kind.eq_ignore_ascii_case("track"))
    }
}

/// A página de itens embrulhados: só faixas seguem; o `total` é o do
/// envelope, que conta tudo, e o `limit` é a janela que o TIDAL respondeu
/// (senão a pedida) — por isso a paginação segue certa com vídeo pulado.
pub(crate) fn into_track_page(
    page: PageDto<WrappedTrackDto>,
    asked_limit: u32,
) -> model::Page<model::Track> {
    let offset = page.offset.unwrap_or(0);
    let limit = page.limit.unwrap_or(asked_limit);
    let total = page.total_number_of_items.unwrap_or(0);
    model::Page {
        items: page
            .items
            .into_iter()
            .filter(WrappedTrackDto::is_track)
            .filter_map(|entry| entry.item)
            .map(TrackDto::into_track)
            .collect(),
        offset,
        limit,
        total,
    }
}

/// A resposta de `v1/search`: uma página por tipo pedido (`topHit` e
/// `videos` não interessam a este cliente e são ignorados).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct SearchDto {
    #[serde(deserialize_with = "null_default")]
    artists: PageDto<ArtistDto>,
    #[serde(deserialize_with = "null_default")]
    albums: PageDto<AlbumDto>,
    #[serde(deserialize_with = "null_default")]
    tracks: PageDto<TrackDto>,
    #[serde(deserialize_with = "null_default")]
    playlists: PageDto<PlaylistDto>,
}

impl SearchDto {
    pub(crate) fn into_search_results(self, asked_limit: u32) -> model::SearchResults {
        model::SearchResults {
            artists: self.artists.into_page(asked_limit, ArtistDto::into_artist),
            albums: self.albums.into_page(asked_limit, AlbumDto::into_album),
            tracks: self.tracks.into_page(asked_limit, TrackDto::into_track),
            playlists: self
                .playlists
                .into_page(asked_limit, PlaylistDto::into_playlist),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_without_artist_list_uses_the_single_artist() {
        let dto: TrackDto =
            serde_json::from_str(r#"{"id":7,"title":"Só","artist":{"id":1,"name":"Um"}}"#)
                .expect("faixa");
        let track = dto.into_track();
        assert_eq!(
            track.artists,
            vec![model::ArtistRef {
                id: model::ArtistId(1),
                name: "Um".into(),
            }]
        );
        assert_eq!(track.album, None);
        assert_eq!(track.quality, None);
        assert!(!track.streamable);
        assert_eq!(track.duration_secs, 0);
    }

    #[test]
    fn track_is_streamable_when_either_flag_is_true() {
        let parse = |json: &str| -> model::Track {
            serde_json::from_str::<TrackDto>(json)
                .expect("faixa")
                .into_track()
        };
        assert!(parse(r#"{"id":1,"streamReady":true}"#).streamable);
        assert!(parse(r#"{"id":1,"allowStreaming":true}"#).streamable);
        assert!(!parse(r#"{"id":1,"allowStreaming":false}"#).streamable);
    }

    #[test]
    fn track_id_accepts_text_and_blank_texts_are_none() {
        let dto: TrackDto =
            serde_json::from_str(r#"{"id":"77646168","version":"  ","album":null}"#)
                .expect("id em texto");
        assert_eq!(dto.id, 77_646_168);
        let track = dto.into_track();
        assert_eq!(track.version, None);
        assert_eq!(track.album, None);
    }

    #[test]
    fn page_envelope_maps_offset_limit_total() {
        let page: PageDto<u32> = serde_json::from_str(
            r#"{"limit":10,"offset":20,"totalNumberOfItems":45,"items":[1,2]}"#,
        )
        .expect("página");
        let mapped = page.into_page(10, |number| number);
        assert_eq!(mapped.offset, 20);
        assert_eq!(mapped.limit, 10, "o limit da resposta vale");
        assert_eq!(mapped.total, 45);
        assert_eq!(mapped.items, vec![1, 2]);

        // Sem `limit` na resposta, vale o que foi pedido.
        let page: PageDto<u32> =
            serde_json::from_str(r#"{"offset":20,"totalNumberOfItems":45,"items":[1,2]}"#)
                .expect("sem limit");
        let mapped = page.into_page(10, |number| number);
        assert_eq!(mapped.limit, 10);

        // Envelope vazio: o que foi pedido e zeros, nunca erro.
        let page: PageDto<u32> = serde_json::from_str(r#"{}"#).expect("vazia");
        let mapped = page.into_page(10, |number| number);
        assert_eq!(mapped.offset, 0);
        assert_eq!(mapped.limit, 10);
        assert_eq!(mapped.total, 0);
        assert!(mapped.items.is_empty());
    }

    #[test]
    fn playlist_without_creator_name_maps_none() {
        let dto: PlaylistDto = serde_json::from_str(
            r#"{"uuid":"p-1","title":"Minha","numberOfTracks":2,"creator":{"id":7}}"#,
        )
        .expect("playlist");
        let playlist = dto.into_playlist();
        assert_eq!(playlist.id, model::PlaylistId("p-1".into()));
        assert_eq!(playlist.title, "Minha");
        assert_eq!(playlist.creator_name, None);
        assert_eq!(playlist.number_of_tracks, 2);

        // Com nome no criador, ele segue.
        let dto: PlaylistDto = serde_json::from_str(r#"{"uuid":"p-1","creator":{"name":"Ada"}}"#)
            .expect("playlist com criador");
        assert_eq!(dto.into_playlist().creator_name.as_deref(), Some("Ada"));
    }

    #[test]
    fn playlist_with_video_paginates_by_the_window() {
        let page: PageDto<WrappedTrackDto> = serde_json::from_str(
            r#"{"limit":2,"offset":0,"totalNumberOfItems":2,"items":[
                {"item":{"id":1,"title":"Faixa","duration":60,"allowStreaming":true,
                         "streamReady":true},"type":"track"},
                {"item":{"id":2,"title":"Vídeo","duration":30},"type":"video"}
            ]}"#,
        )
        .expect("página");
        let mapped = into_track_page(page, 2);
        assert_eq!(mapped.total, 2);
        assert_eq!(mapped.limit, 2);
        assert_eq!(mapped.items.len(), 1, "o vídeo é pulado");
        assert_eq!(mapped.items[0].id, model::TrackId(1));
        assert!(mapped.items[0].streamable);
        // O vídeo pulado não convence a paginação de que há mais páginas.
        assert!(!mapped.has_more());
        assert_eq!(mapped.next_offset(), 2);
    }
}
