//! A busca (`v1/search`): artistas, álbuns, faixas e playlists de uma
//! vez, cada tipo na sua página do envelope; consulta em branco nem sai
//! daqui.

use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

/// Os tipos pedidos à busca: os quatro que este cliente mostra.
const TYPES: &str = "ARTISTS,ALBUMS,TRACKS,PLAYLISTS";

/// O teto do TIDAL para o `limit` da busca.
const MAX_LIMIT: u32 = 100;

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
}
