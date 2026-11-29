//! A busca: o v1 (`search`) com artistas, álbuns, faixas e playlists de
//! uma vez, e o v2 (`search_v2`) da página de resultados do player web —
//! destaque ranqueado, vídeo e a correção ortográfica — mais as
//! sugestões do dropdown (`suggest`). Consulta em branco nem sai daqui.

use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

/// Os tipos pedidos à busca: os quatro que este cliente mostra.
const TYPES: &str = "ARTISTS,ALBUMS,TRACKS,PLAYLISTS";

/// O teto do TIDAL para o `limit` da busca.
const MAX_LIMIT: u32 = 100;

/// Os tipos pedidos à busca v2, como o player web: os cinco do catálogo
/// e `UPLOADS`, as faixas enviadas pelo usuário (um `topHits` de upload
/// ainda é pulado).
const TYPES_V2: &str = "ARTISTS,ALBUMS,TRACKS,VIDEOS,PLAYLISTS,UPLOADS";

/// O `limit` das sugestões do dropdown (o que o TIDAL lista de cada vez).
const SUGGEST_LIMIT: u32 = 8;

impl TidalApi {
    /// Busca os quatro tipos de uma vez; consulta vazia ou só espaços
    /// devolve um `SearchResults` vazio sem requisição.
    pub async fn search(&self, query: &str, limit: u32) -> Result<model::SearchResults, ApiError> {
        if query.trim().is_empty() {
            return Ok(model::SearchResults {
                artists: model::Page::empty(),
                albums: model::Page::empty(),
                tracks: model::Page::empty(),
                playlists: model::Page::empty(),
            });
        }
        let limit = limit.min(MAX_LIMIT);
        let dto: dto::catalog::SearchDto = self
            .get_json(
                Base::V1,
                "search",
                &[
                    ("query", query.to_string()),
                    ("types", TYPES.to_string()),
                    ("limit", limit.to_string()),
                ],
            )
            .await?;
        Ok(dto.into_search_results(limit))
    }

    /// A busca v2 (`v2/search/`), a da página de resultados do player
    /// web: o primeiro hit do ranque (`topHits`), uma página por tipo —
    /// vídeo incluído, que o v1 não traz — e a correção ortográfica
    /// sugerida (`didYouMean`). Consulta em branco nem sai daqui.
    ///
    /// Os parâmetros são o conjunto mínimo que a resposta usa para este
    /// cliente — `query`, `types`, `limit` (com teto 100, como no v1) e
    /// `includeDidYouMean=true` —, nos caminhos com barra final que o
    /// player web pede (`search/`, `suggestions/`). Os demais do player
    /// (`includeContributors`, `includeUserPlaylists`,
    /// `supportsUserData`, `locale`, `deviceType`) só completam campos
    /// que este cliente não mostra.
    pub async fn search_v2(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<model::SearchResultsV2, ApiError> {
        if query.trim().is_empty() {
            return Ok(model::SearchResultsV2 {
                top_hits: None,
                tracks: model::Page::empty(),
                albums: model::Page::empty(),
                artists: model::Page::empty(),
                playlists: model::Page::empty(),
                videos: model::Page::empty(),
                uploads: model::Page::empty(),
                did_you_mean: None,
            });
        }
        let limit = limit.min(MAX_LIMIT);
        let dto: dto::search::SearchV2Dto = self
            .get_json(
                Base::V2,
                "search/",
                &[
                    ("query", query.to_string()),
                    ("types", TYPES_V2.to_string()),
                    ("limit", limit.to_string()),
                    ("includeDidYouMean", "true".to_string()),
                ],
            )
            .await?;
        Ok(dto.into_search_results(limit))
    }

    /// As sugestões do dropdown (`v2/suggestions/`): os hits diretos do
    /// TIDAL para o que está sendo digitado — os mesmos `SearchTopHit` da
    /// busca v2. Consulta em branco devolve uma lista vazia sem
    /// requisição.
    pub async fn suggest(&self, query: &str) -> Result<Vec<model::SearchTopHit>, ApiError> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let dto: dto::search::SuggestionsDto = self
            .get_json(
                Base::V2,
                "suggestions/",
                &[
                    ("query", query.to_string()),
                    ("limit", SUGGEST_LIMIT.to_string()),
                ],
            )
            .await?;
        Ok(dto.into_direct_hits())
    }
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    const SEARCH: &str = include_str!("../tests/fixtures/search.json");

    #[tokio::test]
    async fn search_fixture_maps_four_kinds() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/search", ScriptedResponse::json(200, SEARCH));
        let (_tokens, api) = testing::api(&server);
        let results = api.search("daft punk", 10).await.expect("busca");

        assert_eq!(results.artists.total, 40);
        assert_eq!(results.artists.limit, 10);
        assert_eq!(results.artists.offset, 0);
        assert_eq!(results.artists.items.len(), 1);
        assert_eq!(results.artists.items[0].id, model::ArtistId(8847));
        assert_eq!(results.artists.items[0].name, "Daft Punk");
        assert_eq!(
            results.artists.items[0].picture, None,
            "a fixture manda picture null"
        );

        assert_eq!(results.albums.total, 1);
        assert_eq!(results.albums.items[0].id, model::AlbumId(77_646_164));
        assert_eq!(results.albums.items[0].title, "Random Access Memories");
        assert_eq!(
            results.albums.items[0].cover,
            Some(model::Image("7e58f111-5b1a-492a-aaf1-88fb55ce8a44".into()))
        );
        assert_eq!(results.albums.items[0].artists[0].name, "Daft Punk");
        assert_eq!(
            results.albums.items[0].quality,
            Some(model::AudioQuality::Lossless)
        );

        assert_eq!(results.tracks.total, 300);
        assert_eq!(results.tracks.items.len(), 1);
        assert_eq!(results.tracks.items[0].id, model::TrackId(77_646_168));
        assert_eq!(results.tracks.items[0].title, "Get Lucky");
        assert_eq!(results.tracks.items[0].duration_secs, 369);
        assert_eq!(results.tracks.items[0].artists.len(), 2);
        assert_eq!(results.tracks.items[0].artists[1].name, "Pharrell Williams");
        assert_eq!(
            results.tracks.items[0]
                .album
                .as_ref()
                .map(|album| album.title.as_str()),
            Some("Random Access Memories")
        );
        assert!(results.tracks.items[0].streamable);

        assert_eq!(results.playlists.total, 1);
        assert_eq!(results.playlists.items.len(), 1);
        assert_eq!(
            results.playlists.items[0].id,
            model::PlaylistId("0e8f0d0f-1c66-4c4b-9e7e-2c4e2f8e1a11".into())
        );
        assert_eq!(results.playlists.items[0].title, "Pop Life");
        assert_eq!(
            results.playlists.items[0].creator_name, None,
            "a fixture não traz o nome do criador"
        );
        assert_eq!(results.playlists.items[0].square_image, None);

        let gets = testing::gets_to(&server, "/v1/search");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("query=daft"), "{path}");
        assert!(path.contains("punk"), "{path}");
        assert!(path.contains("types=ARTISTS"), "{path}");
        assert!(path.contains("limit=10"), "{path}");
    }

    #[tokio::test]
    async fn blank_query_makes_no_request() {
        let server = TestServer::start().await;
        let (_tokens, api) = testing::api(&server);
        for query in ["", "   ", "\t\n"] {
            let results = api.search(query, 10).await.expect("vazio");
            assert_eq!(
                results,
                model::SearchResults {
                    artists: model::Page::empty(),
                    albums: model::Page::empty(),
                    tracks: model::Page::empty(),
                    playlists: model::Page::empty(),
                },
                "consulta {query:?} não devolve nada"
            );
        }
        assert!(
            server.requests().is_empty(),
            "o servidor não deve receber nada"
        );
    }

    #[tokio::test]
    async fn search_caps_limit_at_100() {
        let server = TestServer::start().await;
        server.on("GET", "/v1/search", ScriptedResponse::json(200, SEARCH));
        let (_tokens, api) = testing::api(&server);
        api.search("daft punk", 500).await.expect("busca");
        let path = &testing::gets_to(&server, "/v1/search")[0].path;
        assert!(path.contains("limit=100"), "{path}");
        assert!(!path.contains("limit=500"), "{path}");
    }

    const SEARCH_V2: &str = include_str!("../tests/fixtures/search_v2.json");
    const SUGGESTIONS: &str = include_str!("../tests/fixtures/suggestions.json");

    #[tokio::test]
    async fn search_v2_maps_all_kinds_and_top_hit() {
        let server = TestServer::start().await;
        server.on("GET", "/v2/search/", ScriptedResponse::json(200, SEARCH_V2));
        let (_tokens, api) = testing::api(&server);
        let results = api.search_v2("daft punl", 8).await.expect("busca v2");

        assert_eq!(
            results.top_hits,
            Some(model::SearchTopHit::Artist(model::Artist {
                id: model::ArtistId(8847),
                name: "Daft Punk".into(),
                picture: Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into())),
            })),
            "o primeiro de topHits é o destaque"
        );

        assert_eq!(results.tracks.total, 300);
        assert_eq!(results.tracks.items.len(), 1);
        assert_eq!(results.tracks.items[0].id, model::TrackId(77_646_168));
        assert_eq!(results.tracks.items[0].title, "Get Lucky");
        assert_eq!(results.tracks.items[0].duration_secs, 369);
        assert_eq!(results.tracks.items[0].artists[1].name, "Pharrell Williams");
        assert_eq!(
            results.tracks.items[0]
                .album
                .as_ref()
                .map(|album| album.title.as_str()),
            Some("Random Access Memories")
        );
        assert!(results.tracks.items[0].streamable);

        assert_eq!(results.albums.total, 1);
        assert_eq!(results.albums.items[0].id, model::AlbumId(77_646_164));
        assert_eq!(results.albums.items[0].title, "Random Access Memories");
        assert_eq!(
            results.albums.items[0].quality,
            Some(model::AudioQuality::Lossless)
        );

        assert_eq!(results.artists.total, 40);
        assert_eq!(results.artists.items[0].id, model::ArtistId(8847));
        assert_eq!(results.artists.items[0].name, "Daft Punk");
        assert_eq!(
            results.artists.items[0].picture, None,
            "a fixture manda picture null"
        );

        assert_eq!(results.playlists.total, 1);
        assert_eq!(
            results.playlists.items[0].id,
            model::PlaylistId("0e8f0d0f-1c66-4c4b-9e7e-2c4e2f8e1a11".into())
        );
        assert_eq!(results.playlists.items[0].title, "Pop Life");
        assert_eq!(results.playlists.items[0].creator_name, None);

        assert_eq!(results.videos.total, 2);
        assert_eq!(results.videos.items.len(), 1);
        assert_eq!(results.videos.items[0].id, model::VideoId(113_264));
        assert_eq!(results.videos.items[0].title, "Around the World");
        assert_eq!(results.videos.items[0].duration_secs, 244);
        assert_eq!(
            results.videos.items[0].cover,
            Some(model::Image("9a2b8c3d-1a2b-4c3d-8e4f-0a1b2c3d4e5f".into()))
        );
        assert_eq!(results.videos.items[0].artists[0].name, "Daft Punk");
        assert_eq!(
            results.videos.items[0].release_date.as_deref(),
            Some("2007-05-14")
        );

        let gets = testing::gets_to(&server, "/v2/search/");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("query=daft"), "{path}");
        assert!(path.contains("punl"), "{path}");
        assert!(path.contains("types=ARTISTS"), "{path}");
        for kind in ["ALBUMS", "TRACKS", "VIDEOS", "PLAYLISTS"] {
            assert!(path.contains(kind), "{path}");
        }
        assert!(path.contains("limit=8"), "{path}");
        assert!(path.contains("includeDidYouMean=true"), "{path}");
    }

    const SEARCH_V2_UPLOADS: &str = include_str!("../tests/fixtures/search_v2_uploads.json");

    #[tokio::test]
    async fn search_includes_uploads_type() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/search/",
            ScriptedResponse::json(200, SEARCH_V2_UPLOADS),
        );
        let (_tokens, api) = testing::api(&server);
        let results = api.search_v2("emi", 8).await.expect("busca v2");

        assert_eq!(results.uploads.total, 1);
        assert_eq!(results.uploads.items[0].id, model::TrackId(4));
        assert_eq!(results.uploads.items[0].title, "Emi");

        let gets = testing::gets_to(&server, "/v2/search/");
        assert!(gets[0].path.contains("UPLOADS"), "{}", gets[0].path);
    }

    #[tokio::test]
    async fn did_you_mean_surface() {
        let server = TestServer::start().await;
        // A correção chega com a resposta (a fixture responde "daft punk"
        // para "daft punl") e não chega quando o TIDAL não tem uma.
        server.on("GET", "/v2/search/", ScriptedResponse::json(200, SEARCH_V2));
        server.on(
            "GET",
            "/v2/search/",
            ScriptedResponse::json(
                200,
                r#"{"artists": {"limit": 8, "offset": 0, "totalNumberOfItems": 0, "items": []}}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);

        let with = api.search_v2("daft punl", 8).await.expect("busca v2");
        assert_eq!(with.did_you_mean.as_deref(), Some("daft punk"));

        let without = api.search_v2("daft punk", 8).await.expect("busca v2");
        assert_eq!(without.did_you_mean, None, "sem correção, nada");
        assert_eq!(
            without.top_hits, None,
            "topHits ausente não inventa destaque"
        );
        assert!(without.tracks.items.is_empty());
        assert_eq!(without.artists.total, 0);
    }

    #[tokio::test]
    async fn suggest_maps_direct_hits() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/suggestions/",
            ScriptedResponse::json(200, SUGGESTIONS),
        );
        let (_tokens, api) = testing::api(&server);
        let hits = api.suggest("eminem").await.expect("sugestões");

        assert_eq!(hits.len(), 4, "os quatro tipos diretos da fixture");
        assert!(matches!(
            &hits[0],
            model::SearchTopHit::Artist(artist)
                if artist.id == model::ArtistId(18) && artist.name == "Eminem"
        ));
        assert!(matches!(
            &hits[1],
            model::SearchTopHit::Track(track)
                if track.id == model::TrackId(2001)
                    && track.title == "Lose Yourself"
                    && track.explicit
                    && track.album.as_ref().is_some_and(|album| album.title.contains("8 Mile"))
        ));
        assert!(matches!(
            &hits[2],
            model::SearchTopHit::Album(album)
                if album.id == model::AlbumId(3002)
                    && album.title == "The Eminem Show"
                    && album.number_of_tracks == 20
        ));
        assert!(matches!(
            &hits[3],
            model::SearchTopHit::Playlist(playlist)
                if playlist.id == model::PlaylistId("0e8f0d0f-1c66-4c4b-9e7e-2c4e2f8e1a22".into())
                    && playlist.title == "Eminem Essentials"
        ));

        let gets = testing::gets_to(&server, "/v2/suggestions/");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("query=eminem"), "{path}");
        assert!(path.contains("limit=8"), "{path}");
    }

    #[tokio::test]
    async fn blank_query_no_request() {
        let server = TestServer::start().await;
        let (_tokens, api) = testing::api(&server);
        for query in ["", "   ", "\t\n"] {
            let results = api.search_v2(query, 8).await.expect("vazio");
            assert_eq!(
                results,
                model::SearchResultsV2 {
                    top_hits: None,
                    tracks: model::Page::empty(),
                    albums: model::Page::empty(),
                    artists: model::Page::empty(),
                    playlists: model::Page::empty(),
                    videos: model::Page::empty(),
                    uploads: model::Page::empty(),
                    did_you_mean: None,
                },
                "consulta {query:?} não devolve nada"
            );
            assert!(
                api.suggest(query).await.expect("vazio").is_empty(),
                "sugestões de {query:?} não devolve nada"
            );
        }
        assert!(
            server.requests().is_empty(),
            "o servidor não deve receber nada"
        );
    }

    #[tokio::test]
    async fn search_v2_caps_limit_at_100() {
        let server = TestServer::start().await;
        server.on("GET", "/v2/search/", ScriptedResponse::json(200, SEARCH_V2));
        let (_tokens, api) = testing::api(&server);
        api.search_v2("daft punk", 500).await.expect("busca");
        let path = &testing::gets_to(&server, "/v2/search/")[0].path;
        assert!(path.contains("limit=100"), "{path}");
        assert!(!path.contains("limit=500"), "{path}");
    }
}
