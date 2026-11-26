//! Os endpoints do catálogo: a faixa (`v1/tracks/{id}`), o álbum
//! (`v1/albums/{id}` e as faixas dele), o artista (`v1/artists/{id}` e
//! as faixas principais dele), a playlist (`v1/playlists/{uuid}` e os
//! itens dela) e o mix (`v1/mixes/{id}/items`), cada um convertendo o
//! JSON do TIDAL para os tipos do `model` num só lugar (`dto`).

use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

impl TidalApi {
    /// A faixa pelo id.
    pub async fn track(&self, id: model::TrackId) -> Result<model::Track, ApiError> {
        let dto: dto::catalog::TrackDto = self
            .get_json(Base::V1, &format!("tracks/{}", id.0), &[])
            .await?;
        Ok(dto.into_track())
    }

    /// O álbum pelo id.
    pub async fn album(&self, id: model::AlbumId) -> Result<model::Album, ApiError> {
        let dto: dto::catalog::AlbumDto = self
            .get_json(Base::V1, &format!("albums/{}", id.0), &[])
            .await?;
        Ok(dto.into_album())
    }

    /// As faixas do álbum, na ordem do disco.
    pub async fn album_tracks(
        &self,
        id: model::AlbumId,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Track>, ApiError> {
        let dto: dto::catalog::PageDto<dto::catalog::TrackDto> = self
            .get_json(
                Base::V1,
                &format!("albums/{}/tracks", id.0),
                &[("offset", offset.to_string()), ("limit", limit.to_string())],
            )
            .await?;
        Ok(dto.into_page(dto::catalog::TrackDto::into_track))
    }

    /// O artista pelo id.
    pub async fn artist(&self, id: model::ArtistId) -> Result<model::Artist, ApiError> {
        let dto: dto::catalog::ArtistDto = self
            .get_json(Base::V1, &format!("artists/{}", id.0), &[])
            .await?;
        Ok(dto.into_artist())
    }

    /// As faixas mais ouvidas do artista.
    pub async fn artist_top_tracks(
        &self,
        id: model::ArtistId,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Track>, ApiError> {
        let dto: dto::catalog::PageDto<dto::catalog::TrackDto> = self
            .get_json(
                Base::V1,
                &format!("artists/{}/toptracks", id.0),
                &[("offset", offset.to_string()), ("limit", limit.to_string())],
            )
            .await?;
        Ok(dto.into_page(dto::catalog::TrackDto::into_track))
    }
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    const TRACK: &str = include_str!("../tests/fixtures/track.json");
    const ALBUM: &str = include_str!("../tests/fixtures/album.json");
    const ALBUM_TRACKS: &str = include_str!("../tests/fixtures/album_tracks.json");

    /// O artista, com os mesmos campos dos objetos de artista que vêm
    /// dentro das fixtures de faixa e álbum (não há fixture de artista).
    const ARTIST: &str = r#"{"id":8847,"name":"Daft Punk","picture":"5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1","popularity":82,"url":"http://www.tidal.com/artist/8847","mixes":{"ARTIST_MIX":"000ec0b01da1ddd752ec5dee553d48"}}"#;

    #[tokio::test]
    async fn track_fixture_parses() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/tracks/77646168",
            ScriptedResponse::json(200, TRACK),
        );
        let (_tokens, api) = testing::api(&server);
        let track = api.track(model::TrackId(77_646_168)).await.expect("faixa");
        assert_eq!(
            track,
            model::Track {
                id: model::TrackId(77_646_168),
                title: "Get Lucky".into(),
                version: Some("feat. Pharrell Williams & Nile Rodgers".into()),
                duration_secs: 369,
                track_number: 8,
                volume_number: 1,
                explicit: false,
                artists: vec![
                    model::ArtistRef {
                        id: model::ArtistId(8847),
                        name: "Daft Punk".into(),
                    },
                    model::ArtistRef {
                        id: model::ArtistId(3_532_225),
                        name: "Pharrell Williams".into(),
                    },
                ],
                album: Some(model::AlbumRef {
                    id: model::AlbumId(77_646_164),
                    title: "Random Access Memories".into(),
                    cover: Some(model::Image("7e58f111-5b1a-492a-aaf1-88fb55ce8a44".into())),
                }),
                quality: Some(model::AudioQuality::Lossless),
                streamable: true,
            }
        );
        assert_eq!(testing::gets_to(&server, "/v1/tracks/77646168").len(), 1);
    }

    #[tokio::test]
    async fn album_fixture_maps() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/albums/77646164",
            ScriptedResponse::json(200, ALBUM),
        );
        let (_tokens, api) = testing::api(&server);
        let album = api.album(model::AlbumId(77_646_164)).await.expect("álbum");
        assert_eq!(
            album,
            model::Album {
                id: model::AlbumId(77_646_164),
                title: "Random Access Memories".into(),
                artists: vec![model::ArtistRef {
                    id: model::ArtistId(8847),
                    name: "Daft Punk".into(),
                }],
                cover: Some(model::Image("7e58f111-5b1a-492a-aaf1-88fb55ce8a44".into())),
                release_date: Some("2013-05-17".into()),
                number_of_tracks: 13,
                duration_secs: 4_473,
                explicit: false,
                quality: Some(model::AudioQuality::Lossless),
            }
        );
        assert_eq!(testing::gets_to(&server, "/v1/albums/77646164").len(), 1);
    }

    #[tokio::test]
    async fn album_tracks_fixture_maps_page() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/albums/77646164/tracks",
            ScriptedResponse::json(200, ALBUM_TRACKS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api
            .album_tracks(model::AlbumId(77_646_164), 0, 100)
            .await
            .expect("faixas do álbum");
        assert_eq!(page.total, 2);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].id, model::TrackId(77_646_168));
        assert_eq!(page.items[0].title, "Get Lucky");
        assert_eq!(page.items[0].artists[0].name, "Daft Punk");
        assert_eq!(page.items[0].track_number, 8);
        assert!(page.items[0].streamable);
        assert_eq!(page.items[1].id, model::TrackId(77_646_169));
        assert_eq!(page.items[1].title, "Contact");
        assert_eq!(page.items[1].track_number, 13);
        // O `streamReady` true vence o `allowStreaming` false.
        assert!(page.items[1].streamable);
        let gets = testing::gets_to(&server, "/v1/albums/77646164/tracks");
        assert_eq!(gets.len(), 1);
        assert!(gets[0].path.contains("offset=0"), "{}", gets[0].path);
        assert!(gets[0].path.contains("limit=100"), "{}", gets[0].path);
    }

    #[tokio::test]
    async fn artist_fixture_maps() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/artists/8847",
            ScriptedResponse::json(200, ARTIST),
        );
        let (_tokens, api) = testing::api(&server);
        let artist = api.artist(model::ArtistId(8847)).await.expect("artista");
        assert_eq!(
            artist,
            model::Artist {
                id: model::ArtistId(8847),
                name: "Daft Punk".into(),
                picture: Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into())),
            }
        );
        assert_eq!(testing::gets_to(&server, "/v1/artists/8847").len(), 1);
    }

    #[tokio::test]
    async fn artist_top_tracks_fixture_maps_page() {
        let server = TestServer::start().await;
        let top_tracks =
            format!(r#"{{"limit":5,"offset":0,"totalNumberOfItems":1,"items":[{TRACK}]}}"#);
        server.on(
            "GET",
            "/v1/artists/8847/toptracks",
            ScriptedResponse::json(200, &top_tracks),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api
            .artist_top_tracks(model::ArtistId(8847), 0, 5)
            .await
            .expect("top tracks");
        assert_eq!(page.total, 1);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].id, model::TrackId(77_646_168));
        assert_eq!(page.items[0].title, "Get Lucky");
        assert_eq!(page.items[0].artists[0].name, "Daft Punk");
        assert_eq!(page.items[0].quality, Some(model::AudioQuality::Lossless));
        assert!(page.items[0].streamable);
        let gets = testing::gets_to(&server, "/v1/artists/8847/toptracks");
        assert_eq!(gets.len(), 1);
        assert!(gets[0].path.contains("offset=0"), "{}", gets[0].path);
        assert!(gets[0].path.contains("limit=5"), "{}", gets[0].path);
    }
}
