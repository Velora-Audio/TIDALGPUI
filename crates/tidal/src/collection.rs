//! A coleção do usuário e as listas da conta: os favoritos (faixas,
//! álbuns e artistas, embrulhados em `{created, item}`), os ids de todos
//! os favoritos de uma vez, as playlists próprias, as pastas de playlists
//! (v2), o recentemente tocado e as faixas mais ouvidas da conta. O id do
//! usuário vem dos tokens (`users/{id}`), como em `account.rs`.

use serde::de::DeserializeOwned;
use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

/// O teto do `limit` de `users/{id}/playlists` (o player web pagina de
/// 50 em 50).
const PLAYLISTS_LIMIT_CAP: u32 = 50;
/// O `limit` do `favorites/ids`: a lista inteira de uma vez — é o cache
/// barato de "está favoritado?".
const FAVORITE_IDS_LIMIT: u32 = 9999;
/// O `limit` do `me/toptracks` (o que a Home mostra).
const TOP_TRACKS_LIMIT: u32 = 50;
/// O `limit` de cada página ao andar as pastas de playlists.
const FOLDERS_PAGE_LIMIT: u32 = 50;
/// Leituras de pasta no máximo ao andar a árvore (uma resposta cíclica
/// não trava o cliente).
const FOLDER_READS_CAP: u32 = 200;
/// A pasta raiz do v2.
const ROOT_FOLDER: &str = "root";

impl TidalApi {
    /// A página crua dos favoritos de um tipo, do mais recente ao mais
    /// antigo (`order=DATE&orderDirection=DESC`, como o TidalFast pede).
    async fn favorites_raw<T: DeserializeOwned>(
        &self,
        kind: &str,
        offset: u32,
        limit: u32,
    ) -> Result<dto::catalog::PageDto<dto::collection::FavoriteEntryDto<T>>, ApiError> {
        let id = self.tokens().user_id();
        self.get_json(
            Base::V1,
            &format!("users/{id}/favorites/{kind}"),
            &[
                ("order", "DATE".to_string()),
                ("orderDirection", "DESC".to_string()),
                ("offset", offset.to_string()),
                ("limit", limit.to_string()),
            ],
        )
        .await
    }

    /// Uma página das faixas favoritadas, da mais recentemente
    /// adicionada à mais antiga. Faixa indisponível fica na lista (vem
    /// com `streamable` false), para as posições não mudarem.
    pub async fn favorite_tracks(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Track>, ApiError> {
        let page = self
            .favorites_raw::<dto::catalog::TrackDto>("tracks", offset, limit)
            .await?;
        Ok(dto::collection::into_favorite_page(
            page,
            limit,
            dto::catalog::TrackDto::into_track,
        ))
    }

    /// Uma página dos álbuns favoritados, do mais recente ao mais antigo.
    pub async fn favorite_albums(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Album>, ApiError> {
        let page = self
            .favorites_raw::<dto::catalog::AlbumDto>("albums", offset, limit)
            .await?;
        Ok(dto::collection::into_favorite_page(
            page,
            limit,
            dto::catalog::AlbumDto::into_album,
        ))
    }

    /// Uma página dos artistas seguidos (favoritados), do mais recente
    /// ao mais antigo.
    pub async fn favorite_artists(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Artist>, ApiError> {
        let page = self
            .favorites_raw::<dto::catalog::ArtistDto>("artists", offset, limit)
            .await?;
        Ok(dto::collection::into_favorite_page(
            page,
            limit,
            dto::catalog::ArtistDto::into_artist,
        ))
    }

    /// Os ids de todos os favoritos de um tipo, numa lista só
    /// (`favorites/ids?limit=9999` — uma chamada traz a conta inteira).
    pub async fn favorite_ids(
        &self,
        kind: model::FavoriteKind,
    ) -> Result<model::FavoriteIds, ApiError> {
        let id = self.tokens().user_id();
        let dto: dto::collection::FavoriteIdsDto = self
            .get_json(
                Base::V1,
                &format!("users/{id}/favorites/ids"),
                &[("limit", FAVORITE_IDS_LIMIT.to_string())],
            )
            .await?;
        Ok(dto.ids_of(kind))
    }

    /// Uma página das playlists próprias do usuário
    /// (`users/{id}/playlists`, paginado por offset; o teto do TIDAL é
    /// 50 por página).
    pub async fn user_playlists(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Playlist>, ApiError> {
        let id = self.tokens().user_id();
        let asked_limit = limit.min(PLAYLISTS_LIMIT_CAP);
        let dto: dto::catalog::PageDto<dto::catalog::PlaylistDto> = self
            .get_json(
                Base::V1,
                &format!("users/{id}/playlists"),
                &[
                    ("offset", offset.to_string()),
                    ("limit", asked_limit.to_string()),
                ],
            )
            .await?;
        Ok(dto.into_page(asked_limit, dto::catalog::PlaylistDto::into_playlist))
    }

    /// As pastas de playlists da coleção (v2
    /// `my-collection/playlists/folders`), achatadas numa lista só com a
    /// pasta em que cada uma está (`parent`, `None` no nível raiz). A
    /// árvore é andada a partir da raiz (`folderId=root`), seguindo o
    /// `cursor` de cada página e descendo nas pastas filhas.
    pub async fn playlist_folders(&self) -> Result<Vec<model::PlaylistFolder>, ApiError> {
        let mut folders: Vec<model::PlaylistFolder> = Vec::new();
        let mut pending: Vec<String> = vec![ROOT_FOLDER.to_string()];
        let mut reads = 0;
        while let Some(folder_id) = pending.pop() {
            reads += 1;
            if reads > FOLDER_READS_CAP {
                break;
            }
            let mut cursor: Option<String> = None;
            loop {
                let mut query = vec![
                    ("folderId", folder_id.clone()),
                    ("limit", FOLDERS_PAGE_LIMIT.to_string()),
                    ("order", "DATE".to_string()),
                    ("orderDirection", "DESC".to_string()),
                ];
                if let Some(cursor) = &cursor {
                    query.push(("cursor", cursor.clone()));
                }
                let page: dto::collection::FolderPageDto = self
                    .get_json(Base::V2, "my-collection/playlists/folders", &query)
                    .await?;
                let next = page.next_cursor().map(str::to_string);
                for child in page.folders() {
                    if folders.iter().any(|folder| folder.id == child.id)
                        || pending.contains(&child.id)
                    {
                        continue;
                    }
                    let parent = (folder_id != ROOT_FOLDER).then(|| folder_id.clone());
                    pending.push(child.id.clone());
                    folders.push(model::PlaylistFolder {
                        id: child.id,
                        name: child.name,
                        parent,
                    });
                }
                match next {
                    // Cursor que não muda é resposta repetida: para.
                    Some(next) if Some(&next) != cursor.as_ref() => cursor = Some(next),
                    _ => break,
                }
            }
        }
        Ok(folders)
    }

    /// O recentemente tocado (`me/player/recently-played`): a primeira
    /// página, com o cursor `before` vazio — a lista pagina para trás,
    /// e a Home só mostra a primeira. Cada item vem com o `playedAt`.
    pub async fn recently_played(&self, limit: u32) -> Result<Vec<model::RecentItem>, ApiError> {
        let dto: dto::collection::RecentlyPlayedDto = self
            .get_json(
                Base::V1,
                "me/player/recently-played",
                &[("before", String::new()), ("limit", limit.to_string())],
            )
            .await?;
        Ok(dto.into_recent_items())
    }

    /// As faixas mais ouvidas da conta (`me/toptracks?limit=50`).
    pub async fn user_top_tracks(&self) -> Result<Vec<model::Track>, ApiError> {
        let dto: dto::catalog::PageDto<dto::catalog::TrackDto> = self
            .get_json(
                Base::V1,
                "me/toptracks",
                &[("limit", TOP_TRACKS_LIMIT.to_string())],
            )
            .await?;
        Ok(dto
            .into_page(TOP_TRACKS_LIMIT, dto::catalog::TrackDto::into_track)
            .items)
    }
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    /// Copiada de `labs/TidalFast/src/api/tidal/fixtures/favorites_tracks.json`
    /// (dados).
    const FAVORITES_TRACKS: &str = include_str!("../tests/fixtures/favorites_tracks.json");
    /// Copiada de `labs/TidalFast/src/api/tidal/fixtures/favorites_albums.json`
    /// (dados).
    const FAVORITES_ALBUMS: &str = include_str!("../tests/fixtures/favorites_albums.json");
    /// Copiada de `labs/TidalFast/src/api/tidal/fixtures/favorites_ids.json`
    /// (dados).
    const FAVORITES_IDS: &str = include_str!("../tests/fixtures/favorites_ids.json");
    /// Sintética (o TidalFast não tem fixture de `users/{id}/playlists`):
    /// uma página v1 de playlists próprias, com criador com e sem nome.
    const USER_PLAYLISTS: &str = include_str!("../tests/fixtures/user_playlists.json");
    /// Sintética (o TidalFast só tem a página enlatada nos testes de
    /// pasta): a página raiz de `my-collection/playlists/folders`, com
    /// duas pastas e uma playlist solta.
    const FOLDERS_ROOT: &str = include_str!("../tests/fixtures/folders.json");
    /// Sintética (o TidalFast não chama o endpoint de verdade): a
    /// resposta de `me/player/recently-played` na forma `{itemType,
    /// playedAt, data}`, com um de cada tipo que este cliente mostra e um
    /// mix, que deve ser pulado.
    const RECENTLY_PLAYED: &str = include_str!("../tests/fixtures/recently_played.json");
    /// Sintética (o TidalFast não tem fixture do `me/toptracks`): a
    /// página v1 das faixas mais ouvidas da conta.
    const TOP_TRACKS_USER: &str = include_str!("../tests/fixtures/top_tracks_user.json");

    /// O caminho do usuário das fixtures.
    fn user_path(rest: &str) -> String {
        format!("/v1/users/{}/{rest}", testing::FIXTURE_USER_ID)
    }

    #[tokio::test]
    async fn favorite_tracks_page() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            &user_path("favorites/tracks"),
            ScriptedResponse::json(200, FAVORITES_TRACKS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api.favorite_tracks(0, 2).await.expect("favoritas");

        // O envelope manda: total 5, janela 2, offset 0.
        assert_eq!(page.total, 5);
        assert_eq!(page.offset, 0);
        assert_eq!(page.limit, 2);
        assert!(page.has_more());
        assert_eq!(page.items.len(), 2);
        assert_eq!(
            page.items[0],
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
                isrc: Some("USQX91300108".into()),
            }
        );
        assert_eq!(page.items[1].id, model::TrackId(77_646_169));
        assert_eq!(page.items[1].title, "Contact");
        // O `streamReady` true vence o `allowStreaming` false: a faixa
        // indisponível continua tocável.
        assert!(page.items[1].streamable);

        let gets = testing::gets_to(&server, &user_path("favorites/tracks"));
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("order=DATE"), "{path}");
        assert!(path.contains("orderDirection=DESC"), "{path}");
        assert!(path.contains("offset=0"), "{path}");
        assert!(path.contains("limit=2"), "{path}");
    }

    #[tokio::test]
    async fn favorite_albums_page() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            &user_path("favorites/albums"),
            ScriptedResponse::json(200, FAVORITES_ALBUMS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api.favorite_albums(0, 50).await.expect("álbuns");

        assert_eq!(page.total, 1);
        assert_eq!(page.limit, 50);
        assert_eq!(page.items.len(), 1);
        assert_eq!(
            page.items[0],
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

        let gets = testing::gets_to(&server, &user_path("favorites/albums"));
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("order=DATE"), "{path}");
        assert!(path.contains("orderDirection=DESC"), "{path}");
        assert!(path.contains("offset=0"), "{path}");
        assert!(path.contains("limit=50"), "{path}");
    }

    #[tokio::test]
    async fn favorite_artists_page() {
        let server = TestServer::start().await;
        // Sintética (o TidalFast não tem fixture de favoritos de
        // artistas): a página embrulhada `{created, item}`.
        server.on(
            "GET",
            &user_path("favorites/artists"),
            ScriptedResponse::json(
                200,
                r#"{"limit":2,"offset":0,"totalNumberOfItems":2,"items":[
                    {"created":"2026-10-01T12:00:00.000+0000",
                     "item":{"id":8847,"name":"Daft Punk","picture":"5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1"}},
                    {"created":"2026-09-30T12:00:00.000+0000",
                     "item":{"id":3532225,"name":"Pharrell Williams","picture":null}}
                ]}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api.favorite_artists(0, 2).await.expect("artistas");

        assert_eq!(page.total, 2);
        assert_eq!(page.items.len(), 2);
        assert_eq!(
            page.items[0],
            model::Artist {
                id: model::ArtistId(8847),
                name: "Daft Punk".into(),
                picture: Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into())),
            }
        );
        assert_eq!(page.items[1].id, model::ArtistId(3_532_225));
        assert_eq!(page.items[1].picture, None);

        let path = &testing::gets_to(&server, &user_path("favorites/artists"))[0].path;
        assert!(path.contains("order=DATE"), "{path}");
        assert!(path.contains("orderDirection=DESC"), "{path}");
    }

    #[tokio::test]
    async fn favorite_ids_flat_list() {
        let server = TestServer::start().await;
        // Cada chamada traz o objeto de ids inteiro (uma resposta por
        // chamada, na ordem do script).
        for _ in 0..3 {
            server.on(
                "GET",
                &user_path("favorites/ids"),
                ScriptedResponse::json(200, FAVORITES_IDS),
            );
        }
        // Quarta resposta: id que não é número some; lista nula vale
        // vazia.
        server.on(
            "GET",
            &user_path("favorites/ids"),
            ScriptedResponse::json(
                200,
                r#"{"TRACK":["77646168","abc","77646169"],"ALBUM":[],"ARTIST":null}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);

        let tracks = api
            .favorite_ids(model::FavoriteKind::Tracks)
            .await
            .expect("ids de faixas");
        assert_eq!(
            tracks,
            model::FavoriteIds {
                ids: vec![77_646_168]
            }
        );
        let albums = api
            .favorite_ids(model::FavoriteKind::Albums)
            .await
            .expect("ids de álbuns");
        assert_eq!(
            albums,
            model::FavoriteIds {
                ids: vec![77_646_164]
            }
        );
        let artists = api
            .favorite_ids(model::FavoriteKind::Artists)
            .await
            .expect("ids de artistas");
        assert_eq!(artists, model::FavoriteIds { ids: vec![8847] });

        let tracks = api
            .favorite_ids(model::FavoriteKind::Tracks)
            .await
            .expect("ids de faixas de novo");
        assert_eq!(
            tracks,
            model::FavoriteIds {
                ids: vec![77_646_168, 77_646_169]
            },
            "o id não numérico é pulado"
        );

        let gets = testing::gets_to(&server, &user_path("favorites/ids"));
        assert_eq!(gets.len(), 4, "uma chamada por tipo pedido");
        assert!(gets[0].path.contains("limit=9999"), "{}", gets[0].path);
    }

    #[tokio::test]
    async fn user_playlists_page() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            &user_path("playlists"),
            ScriptedResponse::json(200, USER_PLAYLISTS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api.user_playlists(0, 50).await.expect("playlists");

        assert_eq!(page.total, 5);
        assert_eq!(page.offset, 0);
        assert_eq!(page.limit, 2, "a janela que a resposta trouxe");
        assert!(page.has_more());
        assert_eq!(page.items.len(), 2);
        assert_eq!(
            page.items[0],
            model::Playlist {
                id: model::PlaylistId("11111111-aaaa-4bbb-8ccc-000000000003".into()),
                title: "My Friday".into(),
                description: Some("Songs for Friday".into()),
                creator_name: Some("Ada Lovelace".into()),
                image: Some(model::Image("4261748a-4475-4829-bb02-d0a7c16bb7e6".into())),
                square_image: Some(model::Image("a9e0c3fa-a1d4-4d17-94d7-a0d1ec1f6e3d".into())),
                number_of_tracks: 3,
                duration_secs: 900,
            }
        );
        // Criador sem nome, capas nulas: tudo `None`, sem texto vazio.
        assert_eq!(page.items[1].id.0, "22222222-bbbb-4ccc-8ddd-000000000004");
        assert_eq!(page.items[1].title, "Road Trip");
        assert_eq!(page.items[1].creator_name, None);
        assert_eq!(page.items[1].description, None);
        assert_eq!(page.items[1].image, None);
        assert_eq!(page.items[1].number_of_tracks, 42);
        assert_eq!(page.items[1].duration_secs, 9_000);

        let gets = testing::gets_to(&server, &user_path("playlists"));
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("offset=0"), "{path}");
        assert!(path.contains("limit=50"), "{path}");
    }

    #[tokio::test]
    async fn user_playlists_cap_limit_at_50() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            &user_path("playlists"),
            ScriptedResponse::json(200, "{}"),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api.user_playlists(0, 500).await.expect("página vazia");
        assert_eq!(page.limit, 50);
        let path = &testing::gets_to(&server, &user_path("playlists"))[0].path;
        assert!(path.contains("limit=50"), "{path}");
        assert!(!path.contains("limit=500"), "{path}");
    }

    #[tokio::test]
    async fn playlist_folders_map() {
        let server = TestServer::start().await;
        let folders_path = "/v2/my-collection/playlists/folders";
        server.on(
            "GET",
            folders_path,
            ScriptedResponse::json(200, FOLDERS_ROOT),
        );
        // A pilha anda a última pasta primeiro: f-2 vem antes de f-1.
        server.on(
            "GET",
            folders_path,
            ScriptedResponse::json(200, r#"{"items":[],"cursor":null}"#),
        );
        server.on(
            "GET",
            folders_path,
            ScriptedResponse::json(
                200,
                r#"{"items":[
                    {"itemType":"FOLDER","data":{"id":"f-3","name":"Vinyl","trn":"trn:folder:f-3"}},
                    {"itemType":"PLAYLIST","data":{"uuid":"pl-1","title":"One"}}
                ],"cursor":null}"#,
            ),
        );
        // A pasta descoberta em f-1 também é lida (pode ter filhas).
        server.on(
            "GET",
            folders_path,
            ScriptedResponse::json(200, r#"{"items":[],"cursor":null}"#),
        );
        let (_tokens, api) = testing::api(&server);
        let folders = api.playlist_folders().await.expect("pastas");

        // Achatadas na ordem em que foram encontradas, com a pasta em que
        // cada uma está (`None` no nível raiz); a playlist solta não é
        // pasta.
        assert_eq!(
            folders,
            vec![
                model::PlaylistFolder {
                    id: "f-1".into(),
                    name: "Road trip".into(),
                    parent: None,
                },
                model::PlaylistFolder {
                    id: "f-2".into(),
                    name: "Home".into(),
                    parent: None,
                },
                model::PlaylistFolder {
                    id: "f-3".into(),
                    name: "Vinyl".into(),
                    parent: Some("f-1".into()),
                },
            ]
        );

        let gets = testing::gets_to(&server, folders_path);
        assert_eq!(gets.len(), 4, "raiz + uma leitura por pasta achada");
        assert!(gets[0].path.contains("folderId=root"), "{}", gets[0].path);
        assert!(gets[1].path.contains("folderId=f-2"), "{}", gets[1].path);
        assert!(gets[2].path.contains("folderId=f-1"), "{}", gets[2].path);
        assert!(gets[3].path.contains("folderId=f-3"), "{}", gets[3].path);
        for get in &gets {
            assert!(get.path.contains("limit=50"), "{}", get.path);
            assert!(get.path.contains("order=DATE"), "{}", get.path);
            assert!(get.path.contains("orderDirection=DESC"), "{}", get.path);
        }
    }

    #[tokio::test]
    async fn recently_played_maps_kinds() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(200, RECENTLY_PLAYED),
        );
        let (_tokens, api) = testing::api(&server);
        let items = api.recently_played(50).await.expect("recentes");

        // Um de cada tipo que este cliente mostra, na ordem do TIDAL, com
        // o `playedAt`; o mix é pulado.
        assert_eq!(items.len(), 4);
        assert!(
            matches!(&items[0], model::RecentItem::Track(track, played_at)
                if track.id == model::TrackId(77_646_168)
                    && track.title == "Get Lucky"
                    && track.artists[0].name == "Daft Punk"
                    && track.streamable
                    && played_at == "2026-11-26T21:00:00.000+0000"),
            "{:?}",
            items[0]
        );
        assert!(
            matches!(&items[1], model::RecentItem::Album(album, played_at)
                if album.id == model::AlbumId(77_646_164)
                    && album.title == "Random Access Memories"
                    && album.number_of_tracks == 13
                    && played_at == "2026-11-26T20:00:00.000+0000"),
            "{:?}",
            items[1]
        );
        assert!(
            matches!(&items[2], model::RecentItem::Artist(artist, played_at)
                if artist.id == model::ArtistId(8847)
                    && artist.name == "Daft Punk"
                    && artist.picture == Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into()))
                    && played_at == "2026-11-25T19:00:00.000+0000"),
            "{:?}",
            items[2]
        );
        assert!(
            matches!(&items[3], model::RecentItem::Playlist(playlist, played_at)
                if playlist.id == model::PlaylistId("11111111-aaaa-4bbb-8ccc-000000000003".into())
                    && playlist.title == "My Friday"
                    && playlist.number_of_tracks == 3
                    && played_at == "2026-11-25T18:00:00.000+0000"),
            "{:?}",
            items[3]
        );

        let gets = testing::gets_to(&server, "/v1/me/player/recently-played");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(
            path.contains("before="),
            "primeira página: cursor vazio: {path}"
        );
        assert!(path.contains("limit=50"), "{path}");
    }

    #[tokio::test]
    async fn user_top_tracks() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/me/toptracks",
            ScriptedResponse::json(200, TOP_TRACKS_USER),
        );
        let (_tokens, api) = testing::api(&server);
        let tracks = api.user_top_tracks().await.expect("top faixas");

        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].id, model::TrackId(77_646_168));
        assert_eq!(tracks[0].title, "Get Lucky");
        assert_eq!(
            tracks[0].version.as_deref(),
            Some("feat. Pharrell Williams & Nile Rodgers")
        );
        assert_eq!(tracks[0].duration_secs, 369);
        assert_eq!(tracks[0].artists.len(), 2);
        assert_eq!(tracks[0].quality, Some(model::AudioQuality::Lossless));
        assert_eq!(tracks[1].id, model::TrackId(77_646_169));
        assert_eq!(tracks[1].title, "Contact");
        // O `streamReady` true vence o `allowStreaming` false.
        assert!(tracks[1].streamable);

        let gets = testing::gets_to(&server, "/v1/me/toptracks");
        assert_eq!(gets.len(), 1);
        assert!(gets[0].path.contains("limit=50"), "{}", gets[0].path);
    }
}
