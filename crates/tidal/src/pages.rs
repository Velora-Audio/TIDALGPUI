//! A Home do TIDAL e as páginas genéricas de shelves: o feed v2
//! (`home/feed/static`, seguindo o cursor) com fallback para a página v1
//! (`pages/home`), e `page_shelves` para os caminhos que as shelves trazem
//! no `more` (`pages/data/<uuid>`, `pages/<slug>` e `v2/...` de "view all").
//!
//! Tudo vira `Vec<model::Shelf>` achatado (a conversão fica em
//! `dto::pages`); tipos desconhecidos de módulo e de card são pulados,
//! nunca erro. Uma shelf que o TIDAL manda sem os cards sai só com o
//! `more`: o app a busca sob demanda.

use serde_json::Value;
use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

/// Páginas do feed seguidas pelo cursor (como o player web).
const MAX_FEED_PAGES: u32 = 3;
/// Itens por página do feed.
const FEED_LIMIT: u32 = 20;

/// Uma aba da Home: cada uma lê o seu feed v2 (`home/feed/{feed}`) — Para
/// você o `static`, Seleções dos Editores o `editorial`, Uploads o
/// `uploads`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeFeed {
    Static,
    Editorial,
    Uploads,
}

impl HomeFeed {
    /// O trecho do caminho do feed (`home/feed/{feed}`).
    fn slug(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Editorial => "editorial",
            Self::Uploads => "uploads",
        }
    }
}

impl TidalApi {
    /// A Home: o feed v2 `home/feed/static`, seguindo o cursor até 3
    /// páginas; se o feed falhar ou vier vazio, a página v1 `pages/home`.
    pub async fn home(&self) -> Result<Vec<model::Shelf>, ApiError> {
        let feed = self.home_feed_v2(HomeFeed::Static).await;
        let feed_error = match feed {
            Ok(shelves) if !shelves.is_empty() => return Ok(shelves),
            Ok(_) => None,
            Err(ref error) => Some(error.clone()),
        };
        match self.home_page_v1().await {
            Ok(shelves) => Ok(shelves),
            Err(error) => Err(feed_error.unwrap_or(error)),
        }
    }

    /// As shelves do feed v2 de uma aba da Home, seguindo o cursor até 3
    /// páginas. Sem fallback v1 — ele é a página do Para você.
    pub async fn home_tab(&self, feed: HomeFeed) -> Result<Vec<model::Shelf>, ApiError> {
        self.home_feed_v2(feed).await
    }

    /// O feed v2 da Home, seguindo o cursor.
    async fn home_feed_v2(&self, feed: HomeFeed) -> Result<Vec<model::Shelf>, ApiError> {
        let path = format!("home/feed/{}", feed.slug());
        let mut shelves = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_FEED_PAGES {
            let mut query = vec![
                ("deviceType", "BROWSER".to_string()),
                ("platform", "WEB".to_string()),
                ("locale", self.locale()),
                ("limit", FEED_LIMIT.to_string()),
            ];
            if let Some(cursor) = &cursor {
                query.push(("cursor", cursor.clone()));
            }
            let feed: Value = self.get_json(Base::V2, &path, &query).await?;
            cursor = dto::pages::feed_cursor(&feed);
            shelves.extend(dto::pages::feed_shelves(&feed));
            if cursor.is_none() {
                break;
            }
        }
        Ok(shelves)
    }

    /// A página v1 da Home (`pages/home`).
    async fn home_page_v1(&self) -> Result<Vec<model::Shelf>, ApiError> {
        let page: Value = self
            .get_json(
                Base::V1,
                "pages/home",
                &[
                    ("deviceType", "BROWSER".to_string()),
                    ("locale", self.locale()),
                ],
            )
            .await?;
        Ok(dto::pages::shelves_of(&page))
    }

    /// As shelves de uma página pelo caminho que uma shelf traz no `more`:
    /// `pages/data/<uuid>`, `pages/<slug>?...` (v1) ou `v2/...` (o prefixo
    /// manda a chamada ao host v2, e a query do caminho vai junto).
    pub async fn page_shelves(&self, path: &str) -> Result<Vec<model::Shelf>, ApiError> {
        let page = self.page_value(path).await?;
        Ok(dto::pages::shelves_of(&page))
    }

    /// O JSON cru de uma página pelo caminho, v1 a menos que o caminho
    /// comece com `v2/`.
    async fn page_value(&self, path: &str) -> Result<Value, ApiError> {
        let normalized = dto::pages::normalize_path(path);
        let (path, query) = normalized
            .split_once('?')
            .unwrap_or((normalized.as_str(), ""));
        let (base, path) = match path.strip_prefix("v2/") {
            Some(rest) => (Base::V2, rest),
            None => (Base::V1, path),
        };
        let mut pairs: Vec<(String, String)> = vec![
            ("deviceType".to_string(), "BROWSER".to_string()),
            ("locale".to_string(), self.locale()),
        ];
        if base == Base::V2 {
            pairs.push(("platform".to_string(), "WEB".to_string()));
        }
        // A query que vem no caminho vai junto, menos os parâmetros que já
        // mandamos (e o país, que o pipeline acrescenta).
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            if matches!(
                key.as_ref(),
                "countryCode" | "deviceType" | "locale" | "platform"
            ) {
                continue;
            }
            pairs.push((key.into_owned(), value.into_owned()));
        }
        let query: Vec<(&str, String)> = pairs
            .iter()
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect();
        self.get_json(base, path, &query).await
    }
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use crate::api::testing;
    use crate::pages::HomeFeed;
    use crate::test_server::{ScriptedResponse, TestServer};

    const HOME_FEED_V2: &str = include_str!("../tests/fixtures/home_feed_v2.json");
    const HOME_PAGE_V1: &str = include_str!("../tests/fixtures/home_page_v1.json");
    const SHELF_DATA: &str = include_str!("../tests/fixtures/shelf_data.json");
    const VIEW_ALL_V2: &str = include_str!("../tests/fixtures/view_all_v2.json");

    #[tokio::test]
    async fn home_v2_maps_shelves() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, HOME_FEED_V2),
        );
        let (_tokens, api) = testing::api(&server);
        let shelves = api.home().await.expect("home");

        // SOME_FUTURE_MODULE (card HOLOGRAM) e TEXT_BANNER são pulados.
        assert_eq!(shelves.len(), 5);
        let titles: Vec<&str> = shelves
            .iter()
            .filter_map(|shelf| shelf.title.as_deref())
            .collect();
        assert_eq!(
            titles,
            [
                "Shortcuts",
                "Recommended for you",
                "Because you liked",
                "Recently played",
                "Your mixes",
            ]
        );

        // SHORTCUT_LIST: layout de atalhos, cards como Shortcut (o DEEP_LINK
        // é pulado).
        let shortcuts = &shelves[0];
        assert_eq!(shortcuts.layout, model::ShelfLayout::Shortcuts);
        assert_eq!(shortcuts.items.len(), 2);
        assert!(
            matches!(&shortcuts.items[0].item, model::ShelfItem::Shortcut { title, path, .. }
                if title == "My Daily Discovery" && path == "tidal:mix:0011aa22bb33cc44dd55ee66ff7788"),
            "{:?}",
            shortcuts.items[0]
        );
        assert!(
            matches!(&shortcuts.items[1].item, model::ShelfItem::Shortcut { title, image, path }
                if title == "Sample Daily"
                    && path == "tidal:playlist:bbbbbbbb-0000-4000-8000-000000000003"
                    && image == &Some(model::Image("cccc1111-2222-3333-4444-555566667779".into()))),
            "{:?}",
            shortcuts.items[1]
        );

        // HORIZONTAL_LIST com viewAll: o more vai marcado para o host v2.
        assert_eq!(shelves[1].layout, model::ShelfLayout::Cards);
        assert_eq!(
            shelves[1].more.as_deref(),
            Some("v2/home/pages/recommended_playlists")
        );
        assert!(
            matches!(&shelves[1].items[0].item, model::ShelfItem::Playlist(playlist)
                if playlist.id == model::PlaylistId("bbbbbbbb-0000-4000-8000-000000000004".into())
                    && playlist.title == "Sample Pick"
                    && playlist.square_image == Some(model::Image("cccc1111-2222-3333-4444-555566667780".into()))),
            "{:?}",
            shelves[1].items[0]
        );

        // "Because you liked": o disco ouvido vira o cabeçalho (duas
        // linhas com a capa — T26), não um título mais longo; álbum e vídeo.
        assert_eq!(shelves[2].header_title.as_deref(), Some("Sample Record"));
        assert_eq!(shelves[2].header_cover, None, "a fixture não traz capa");
        assert_eq!(shelves[2].items.len(), 2);
        assert!(
            matches!(&shelves[2].items[0].item, model::ShelfItem::Album(album)
                if album.id == model::AlbumId(1000003)
                    && album.title == "Similar Record"
                    && album.cover == Some(model::Image("aaaa1111-2222-3333-4444-555566667778".into()))
                    && album.artists[0].name == "Other Artist"),
            "{:?}",
            shelves[2].items[0]
        );
        assert!(
            matches!(&shelves[2].items[1].item, model::ShelfItem::Video(video)
                if video.id == model::VideoId(3000001) && video.title == "A video"),
            "{:?}",
            shelves[2].items[1]
        );

        // TRACK_LIST: a faixa vem com álbum e artistas; o upload em separado.
        assert_eq!(shelves[3].items.len(), 2);
        assert!(
            matches!(&shelves[3].items[0].item, model::ShelfItem::Track(track)
                if track.id == model::TrackId(4000001)
                    && track.title == "Sample Song"
                    && track.duration_secs == 200
                    && track.artists[0].name == "Sample Artist"
                    && track.album.as_ref().map(|album| album.title.as_str()) == Some("Sample Album")),
            "{:?}",
            shelves[3].items[0]
        );

        // Listado vazio com viewAll: shelf preguiçosa, só o more.
        assert!(shelves[4].items.is_empty());
        assert_eq!(shelves[4].more.as_deref(), Some("v2/home/pages/your_mixes"));

        let gets = testing::gets_to(&server, "/v2/home/feed/static");
        assert_eq!(gets.len(), 1, "sem cursor, uma página só");
        let path = &gets[0].path;
        assert!(
            path.contains("deviceType=BROWSER")
                && path.contains("platform=WEB")
                && path.contains("locale=en_US")
                && path.contains("limit=20"),
            "{path}"
        );
    }

    #[tokio::test]
    async fn marked_card_carries_badges() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, HOME_FEED_V2),
        );
        let (_tokens, api) = testing::api(&server);
        let shelves = api.home().await.expect("home");

        // O álbum com `upload`/`spotlighted` no embrulho do card (fixture
        // sintética: o feed v2 real não vem no repositório) leva as marcas.
        let upload = &shelves[3].items[1];
        assert!(
            matches!(&upload.item, model::ShelfItem::Album(album) if album.title == "My Upload"),
            "{upload:?}"
        );
        assert_eq!(
            upload.marks,
            vec![model::CardMark::Upload, model::CardMark::Spotlighted]
        );

        // Card sem flag nenhuma: sem marcas.
        assert!(shelves[3].items[0].marks.is_empty());
        assert!(shelves[1].items[0].marks.is_empty());
    }

    #[tokio::test]
    async fn home_tab_maps_editorial_and_uploads() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, HOME_FEED_V2),
        );
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, HOME_FEED_V2),
        );
        server.on(
            "GET",
            "/v2/home/feed/uploads",
            ScriptedResponse::json(200, HOME_FEED_V2),
        );
        let (_tokens, api) = testing::api(&server);

        // Cada aba lê o seu feed e mapeia as shelves como o Para você.
        for feed in [HomeFeed::Static, HomeFeed::Editorial, HomeFeed::Uploads] {
            let shelves = api.home_tab(feed).await.expect("aba da home");
            assert_eq!(shelves.len(), 5, "{feed:?}");
            assert_eq!(shelves[0].layout, model::ShelfLayout::Shortcuts);
            assert_eq!(
                shelves[1].more.as_deref(),
                Some("v2/home/pages/recommended_playlists"),
                "{feed:?}"
            );
        }

        // Cada feed foi pedido uma vez, no caminho dele.
        assert_eq!(testing::gets_to(&server, "/v2/home/feed/static").len(), 1);
        assert_eq!(
            testing::gets_to(&server, "/v2/home/feed/editorial").len(),
            1
        );
        assert_eq!(testing::gets_to(&server, "/v2/home/feed/uploads").len(), 1);
    }

    #[tokio::test]
    async fn home_v1_fallback_when_feed_empty() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, "{}"),
        );
        server.on(
            "GET",
            "/v1/pages/home",
            ScriptedResponse::json(200, HOME_PAGE_V1),
        );
        let (_tokens, api) = testing::api(&server);
        let shelves = api.home().await.expect("home via v1");

        assert_eq!(shelves.len(), 7, "o módulo desconhecido é pulado");
        let titles: Vec<&str> = shelves
            .iter()
            .filter_map(|shelf| shelf.title.as_deref())
            .collect();
        assert_eq!(
            titles,
            [
                "Featured",
                "Your Mixes",
                "New Albums",
                "Popular Playlists",
                "Suggested New Tracks",
                "Videos",
                "Recently Played",
            ]
        );

        // Promoções: imagem de 550x400 (o uuid; o app monta a URL nesse
        // tamanho) e o destino — uri do app para a entidade, URL para o
        // EXTURL.
        assert_eq!(shelves[0].items.len(), 2);
        assert!(
            matches!(&shelves[0].items[0].item, model::ShelfItem::Promo { title, kicker, text, image, path }
                if title.as_deref() == Some("Fresh")
                    && kicker.as_deref() == Some("FRESH PICKS")
                    && text.is_none()
                    && image == &Some(model::Image("11111111-2222-3333-4444-555555555555".into()))
                    && path.as_deref() == Some("tidal:playlist:11111111-aaaa-4bbb-8ccc-000000000003")),
            "{:?}",
            shelves[0].items[0]
        );
        assert!(
            matches!(&shelves[0].items[1].item, model::ShelfItem::Promo { kicker, path, .. }
                if kicker.as_deref() == Some("READ THIS")
                    && path.as_deref() == Some("https://tidal.com/magazine")),
            "{:?}",
            shelves[0].items[1]
        );

        // Mix v1 (images SMALL/MEDIUM/LARGE): a imagem maior, URL pronta.
        assert!(
            matches!(&shelves[1].items[0].item, model::ShelfItem::Mix(mix)
                if mix.id == model::MixId("0011a3f1f4f6d36dd5a4c2e9a1c6b0".into())
                    && mix.title == "My Mix 1"
                    && mix.subtitle.as_deref() == Some("Daft Punk, Justice and more")
                    && mix.image_url.as_deref() == Some("https://images.tidal.com/mix/large.jpg")),
            "{:?}",
            shelves[1].items[0]
        );

        // Álbum com showMore: o more é o caminho normalizado.
        assert_eq!(shelves[2].more.as_deref(), Some("pages/data/new-albums"));
        assert!(
            matches!(&shelves[2].items[0].item, model::ShelfItem::Album(album)
                if album.id == model::AlbumId(77_646_164) && album.title == "Random Access Memories"
                    && album.artists[0].name == "Daft Punk"),
            "{:?}",
            shelves[2].items[0]
        );

        // MIXED_TYPES_LIST: álbum, mix (forma v2) e vídeo.
        assert_eq!(shelves[6].items.len(), 3);
        assert!(
            matches!(&shelves[6].items[1].item, model::ShelfItem::Mix(mix)
                if mix.id == model::MixId("00221".into())
                    && mix.title == "Get Lucky Radio"
                    && mix.image_url.as_deref() == Some("https://images.tidal.com/mix2/l.jpg")),
            "{:?}",
            shelves[6].items[1]
        );
        assert!(
            matches!(&shelves[6].items[2].item, model::ShelfItem::Video(video)
                if video.id == model::VideoId(12345) && video.title == "Get Lucky (Video)"
                    && video.duration_secs == 250
                    && video.cover == Some(model::Image("aa-bb".into()))),
            "{:?}",
            shelves[6].items[2]
        );

        // O feed v2 foi tentado uma vez; o fallback é a página v1.
        assert_eq!(testing::gets_to(&server, "/v2/home/feed/static").len(), 1);
        assert_eq!(testing::gets_to(&server, "/v1/pages/home").len(), 1);
    }

    #[tokio::test]
    async fn home_follows_the_feed_cursor_at_most_three_pages() {
        let server = TestServer::start().await;
        let feed_page = |cursor: &str, title: &str| {
            format!(
                r#"{{"page":{{"cursor":{cursor}}},"items":[{{"type":"HORIZONTAL_LIST","title":"{title}","items":[{{"type":"PLAYLIST","data":{{"uuid":"u-{title}","title":"P {title}"}}}}]}}]}}"#
            )
        };
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_page(r#""c1""#, "One")),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_page(r#""c2""#, "Two")),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_page(r#""c3""#, "Three")),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_page("null", "Four")),
        );
        let (_tokens, api) = testing::api(&server);
        let shelves = api.home().await.expect("home");
        assert_eq!(shelves.len(), 3, "três páginas no máximo");
        assert_eq!(shelves[2].title.as_deref(), Some("Three"));
        let gets = testing::gets_to(&server, "/v2/home/feed/static");
        assert_eq!(gets.len(), 3, "o cursor de c3 não leva a uma 4ª página");
        assert!(gets[1].path.contains("cursor=c1"), "{}", gets[1].path);
        assert!(gets[2].path.contains("cursor=c2"), "{}", gets[2].path);
    }

    #[tokio::test]
    async fn page_data_returns_shelves() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/pages/data/aaaaaaaa-0000-4000-8000-000000000001",
            ScriptedResponse::json(200, SHELF_DATA),
        );
        let (_tokens, api) = testing::api(&server);
        let shelves = api
            .page_shelves("pages/data/aaaaaaaa-0000-4000-8000-000000000001?limit=20")
            .await
            .expect("página de dados");

        assert_eq!(shelves.len(), 1, "página de dados é uma shelf só");
        assert_eq!(shelves[0].title, None, "página de dados sem título");
        assert_eq!(shelves[0].items.len(), 2);
        assert!(
            matches!(&shelves[0].items[0].item, model::ShelfItem::Playlist(playlist)
                if playlist.id == model::PlaylistId("bbbbbbbb-0000-4000-8000-000000000001".into())
                    && playlist.title == "Sample Playlist One"
                    && playlist.square_image == Some(model::Image("cccc1111-2222-3333-4444-555566667777".into()))
                    && playlist.number_of_tracks == 30),
            "{:?}",
            shelves[0].items[0]
        );

        let gets = testing::gets_to(
            &server,
            "/v1/pages/data/aaaaaaaa-0000-4000-8000-000000000001",
        );
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(
            path.contains("limit=20")
                && path.contains("deviceType=BROWSER")
                && path.contains("locale=en_US"),
            "{path}"
        );
    }

    #[tokio::test]
    async fn view_all_v2_path() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/artist/ARTIST_ALBUMS/view-all",
            ScriptedResponse::json(200, VIEW_ALL_V2),
        );
        let (_tokens, api) = testing::api(&server);
        let shelves = api
            .page_shelves("v2/artist/ARTIST_ALBUMS/view-all?artistId=9&limit=50&offset=0")
            .await
            .expect("view all v2");

        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].title.as_deref(), Some("Albums"));
        assert_eq!(shelves[0].items.len(), 2);
        assert!(
            matches!(&shelves[0].items[0].item, model::ShelfItem::Album(album)
                if album.id == model::AlbumId(1000001)
                    && album.title == "Sample Album"
                    && album.cover == Some(model::Image("aaaa1111-2222-3333-4444-555566667777".into()))
                    && album.number_of_tracks == 13
                    && album.release_date.as_deref() == Some("2026-01-02")
                    && album.artists[0].name == "Sample Artist"),
            "{:?}",
            shelves[0].items[0]
        );

        let gets = testing::gets_to(&server, "/v2/artist/ARTIST_ALBUMS/view-all");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(
            path.contains("artistId=9")
                && path.contains("limit=50")
                && path.contains("offset=0")
                && path.contains("platform=WEB")
                && path.contains("deviceType=BROWSER")
                && path.contains("locale=en_US"),
            "{path}"
        );
    }

    #[tokio::test]
    async fn unknown_module_types_are_skipped() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/pages/home",
            ScriptedResponse::json(200, HOME_PAGE_V1),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, HOME_FEED_V2),
        );
        let (_tokens, api) = testing::api(&server);

        // Página v1: SOME_NEW_THING e TEXT_BLOCK não viram shelf.
        let shelves = api.page_shelves("pages/home").await.expect("página v1");
        let titles: Vec<&str> = shelves
            .iter()
            .filter_map(|shelf| shelf.title.as_deref())
            .collect();
        assert_eq!(
            titles,
            [
                "Featured",
                "Your Mixes",
                "New Albums",
                "Popular Playlists",
                "Suggested New Tracks",
                "Videos",
                "Recently Played",
            ]
        );
        assert!(!titles.contains(&"Future"));

        // Feed v2: SOME_FUTURE_MODULE (card HOLOGRAM) e TEXT_BANNER somem.
        let shelves = api
            .page_shelves("v2/home/feed/static")
            .await
            .expect("feed como página");
        let titles: Vec<&str> = shelves
            .iter()
            .filter_map(|shelf| shelf.title.as_deref())
            .collect();
        assert_eq!(titles.len(), 5);
        assert!(!titles.contains(&"Future thing"));
        assert!(!titles.contains(&"No list here"));
    }
}
