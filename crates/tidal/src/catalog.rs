//! Os endpoints do catálogo: a faixa (`v1/tracks/{id}`), o álbum
//! (`v1/albums/{id}` e as faixas dele), o artista (`v1/artists/{id}` e
//! as faixas principais dele), a playlist (`v1/playlists/{uuid}` e os
//! itens dela) e o mix (`v1/mixes/{id}/items`), cada um convertendo o
//! JSON do TIDAL para os tipos do `model` num só lugar (`dto`).

use serde_json::Value;
use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

/// O teto de itens por página dos endpoints de lista do artista e da
/// rádio (o que o v1 responde, como o TidalFast pede).
const ARTIST_ITEMS_LIMIT: u32 = 100;
/// Quantos similares no máximo (o que a página do TIDAL lista antes de
/// "ver mais" não existir lá).
const SIMILAR_ARTISTS_CAP: usize = 50;
/// Páginas do cursor dos similares no máximo (rede contida; a lista do
/// TIDAL cabe numa ou duas).
const SIMILAR_PAGES_CAP: u32 = 5;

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
        Ok(dto.into_page(limit, dto::catalog::TrackDto::into_track))
    }

    /// A resenha do álbum (TiVo), com a marcação do TIDAL em texto
    /// corrido; `None` quando o TIDAL não tem uma — ele responde 404
    /// (como na biografia do artista).
    pub async fn album_review(&self, id: model::AlbumId) -> Result<Option<String>, ApiError> {
        match self
            .get_json::<dto::catalog::BioDto>(Base::V1, &format!("albums/{}/review", id.0), &[])
            .await
        {
            Ok(review) => Ok(review.into_bio()),
            Err(ApiError::Status { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Os créditos do lançamento (`albums/{id}/credits`): uma linha por
    /// pessoa, com o papel que a entrada nomeia.
    pub async fn album_credits(&self, id: model::AlbumId) -> Result<Vec<model::Credit>, ApiError> {
        let entries: Vec<dto::catalog::CreditsEntryDto> = self
            .get_json(Base::V1, &format!("albums/{}/credits", id.0), &[])
            .await?;
        Ok(dto::catalog::into_credits(entries))
    }

    /// Os créditos da faixa (`tracks/{id}/credits`): uma linha por
    /// pessoa, com o papel que a entrada nomeia — o que a aba de créditos
    /// do agora tocando lista.
    pub async fn track_credits(&self, id: model::TrackId) -> Result<Vec<model::Credit>, ApiError> {
        let entries: Vec<dto::catalog::CreditsEntryDto> = self
            .get_json(
                Base::V1,
                &format!("tracks/{}/credits", id.0),
                &[("includeContributors", "true".to_string())],
            )
            .await?;
        Ok(dto::catalog::into_credits(entries))
    }

    /// Uma página dos créditos POR FAIXA do álbum (`albums/{id}/items/credits`,
    /// o que a página de créditos do álbum lista por música); vídeo sai e
    /// o `total` é o do envelope.
    pub async fn album_track_credits(
        &self,
        id: model::AlbumId,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::TrackCredits>, ApiError> {
        let dto: dto::catalog::PageDto<dto::catalog::CreditsItemDto> = self
            .get_json(
                Base::V1,
                &format!("albums/{}/items/credits", id.0),
                &[("offset", offset.to_string()), ("limit", limit.to_string())],
            )
            .await?;
        Ok(dto::catalog::into_track_credits_page(dto, limit))
    }

    /// As shelves do rodapé da página do álbum (`pages/album?albumId=` —
    /// outras versões, mais álbuns do artista, relacionados); o "view all"
    /// de cada módulo o app busca com `page_shelves` (o caminho vem no
    /// `more`).
    pub async fn album_page(&self, id: model::AlbumId) -> Result<Vec<model::Shelf>, ApiError> {
        self.page_shelves(&format!("pages/album?albumId={}", id.0))
            .await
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
        Ok(dto.into_page(limit, dto::catalog::TrackDto::into_track))
    }

    /// Um grupo da discografia do artista (álbuns, EPs e singles,
    /// compilações ou participações), com uma versão de cada título — o
    /// endpoint lista todas as versões de cada lançamento (limpa e
    /// explícita) sem ordem estável, e a página do TIDAL mostra uma de
    /// cada, a explícita quando há uma.
    ///
    /// O dedupe vale dentro da página: o `total` segue o do envelope
    /// (todas as versões) e, paginado em janelas, um título pode
    /// reaparecer numa janela seguinte — o cliente da página é quem não
    /// repete título entre janelas.
    pub async fn artist_albums(
        &self,
        id: model::ArtistId,
        filter: model::ReleaseFilter,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Album>, ApiError> {
        let asked_limit = limit.min(ARTIST_ITEMS_LIMIT);
        let dto: dto::catalog::PageDto<dto::catalog::AlbumDto> = self
            .get_json(
                Base::V1,
                &format!("artists/{}/albums", id.0),
                &[
                    ("filter", filter.as_query().to_string()),
                    ("offset", offset.to_string()),
                    ("limit", asked_limit.to_string()),
                ],
            )
            .await?;
        let mut page = dto.into_page(asked_limit, dto::catalog::AlbumDto::into_album);
        page.items = dto::catalog::one_version_per_title(page.items);
        Ok(page)
    }

    /// A biografia do artista em texto corrido (a marcação `[wimpLink]` e
    /// `<br/>` do TIDAL vira texto e quebra de linha); `None` quando o
    /// TIDAL não tem uma — ele responde 404.
    pub async fn artist_bio(&self, id: model::ArtistId) -> Result<Option<String>, ApiError> {
        match self
            .get_json::<dto::catalog::BioDto>(Base::V1, &format!("artists/{}/bio", id.0), &[])
            .await
        {
            Ok(bio) => Ok(bio.into_bio()),
            Err(ApiError::Status { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Os vídeos do artista, uma página.
    pub async fn artist_videos(
        &self,
        id: model::ArtistId,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Video>, ApiError> {
        let asked_limit = limit.min(ARTIST_ITEMS_LIMIT);
        let dto: dto::catalog::PageDto<dto::pages::VideoDto> = self
            .get_json(
                Base::V1,
                &format!("artists/{}/videos", id.0),
                &[
                    ("offset", offset.to_string()),
                    ("limit", asked_limit.to_string()),
                ],
            )
            .await?;
        Ok(dto.into_page(asked_limit, dto::pages::VideoDto::into_video))
    }

    /// Os artistas que a página do TIDAL lista em "Fans also like", na
    /// ordem do TIDAL (`openapi.tidal.com`:
    /// `artists/{id}/relationships/similarArtists`), seguindo o cursor
    /// até 50 artistas; artista que o TIDAL não lista (404) sai lista
    /// vazia, para a seção sumir.
    pub async fn similar_artists(
        &self,
        id: model::ArtistId,
    ) -> Result<Vec<model::Artist>, ApiError> {
        let mut artists = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..SIMILAR_PAGES_CAP {
            let mut query = vec![(
                "include",
                "similarArtists,similarArtists.profileArt".to_string(),
            )];
            if let Some(cursor) = &cursor {
                query.push(("page[cursor]", cursor.clone()));
            }
            let document: Value = self
                .get_json(
                    Base::OpenApi,
                    &format!("artists/{}/relationships/similarArtists", id.0),
                    &query,
                )
                .await?;
            artists.extend(dto::catalog::jsonapi_artists(&document));
            cursor = dto::catalog::jsonapi_cursor(&document);
            if cursor.is_none() || artists.len() >= SIMILAR_ARTISTS_CAP {
                break;
            }
        }
        artists.truncate(SIMILAR_ARTISTS_CAP);
        Ok(artists)
    }

    /// Quantas pessoas seguem o artista (openapi `artists/{id}`);
    /// `None` quando o TIDAL não dá contagem (ou não conhece o artista) —
    /// é o que faz a linha sumir na página.
    pub async fn artist_followers(&self, id: model::ArtistId) -> Result<Option<u64>, ApiError> {
        match self
            .get_json::<Value>(Base::OpenApi, &format!("artists/{}", id.0), &[])
            .await
        {
            Ok(document) => Ok(dto::catalog::jsonapi_followers(&document)),
            Err(ApiError::Status { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// As shelves da página do artista (`pages/artist?artistId=`), os
    /// módulos achatados como os da Home; o "view all" de cada módulo o
    /// app busca com `page_shelves` (o caminho vem no `more`).
    pub async fn artist_page(&self, id: model::ArtistId) -> Result<Vec<model::Shelf>, ApiError> {
        self.page_shelves(&format!("pages/artist?artistId={}", id.0))
            .await
    }

    /// As faixas da rádio da faixa (`tracks/{id}/radio?limit=`): o que o
    /// TIDAL recomenda a partir dela (o "Suggested tracks" e o autoplay
    /// da fila semeiam aqui). Faixa sem rádio (404) sai lista vazia.
    pub async fn track_radio(
        &self,
        id: model::TrackId,
        limit: u32,
    ) -> Result<Vec<model::Track>, ApiError> {
        self.radio_tracks(Base::V1, &format!("tracks/{}/radio", id.0), limit)
            .await
    }

    /// As faixas da rádio do artista (`artists/{id}/radio?limit=`).
    pub async fn artist_radio(
        &self,
        id: model::ArtistId,
        limit: u32,
    ) -> Result<Vec<model::Track>, ApiError> {
        self.radio_tracks(Base::V1, &format!("artists/{}/radio", id.0), limit)
            .await
    }

    /// A página v1 da rádio; o endpoint não tem paginação (só `limit`, no
    /// teto que o v1 responde) e responde 404 quando não há rádio — lista
    /// vazia, não erro (o `get_optional` do TidalFast).
    async fn radio_tracks(
        &self,
        base: Base,
        path: &str,
        limit: u32,
    ) -> Result<Vec<model::Track>, ApiError> {
        let page: Option<dto::catalog::PageDto<dto::catalog::TrackDto>> = match self
            .get_json(
                base,
                path,
                &[("limit", limit.min(ARTIST_ITEMS_LIMIT).to_string())],
            )
            .await
        {
            Ok(page) => Some(page),
            Err(ApiError::Status { status: 404, .. }) => None,
            Err(error) => return Err(error),
        };
        Ok(page
            .map(|page| {
                page.items
                    .into_iter()
                    .map(dto::catalog::TrackDto::into_track)
                    .collect()
            })
            .unwrap_or_default())
    }

    /// O id do mix da faixa (`v1 tracks/{id}/mix`), quando o TIDAL tem um
    /// — é ele que a rádio da faixa resolve para a lista completa. Id
    /// vazio (ou 404) vale `None`.
    pub async fn track_mix_id(&self, id: model::TrackId) -> Result<Option<model::MixId>, ApiError> {
        self.mix_id(Base::V1, &format!("tracks/{}/mix", id.0)).await
    }

    /// O id do mix do artista (`v1 artists/{id}/mix`).
    pub async fn artist_mix_id(
        &self,
        id: model::ArtistId,
    ) -> Result<Option<model::MixId>, ApiError> {
        self.mix_id(Base::V1, &format!("artists/{}/mix", id.0))
            .await
    }

    /// A resposta dos endpoints `…/{id}/mix`: `{id}` do mix; vazio (ou
    /// 404) vale `None`.
    async fn mix_id(&self, base: Base, path: &str) -> Result<Option<model::MixId>, ApiError> {
        let mix: Option<dto::catalog::MixRefDto> = match self.get_json(base, path, &[]).await {
            Ok(mix) => Some(mix),
            Err(ApiError::Status { status: 404, .. }) => None,
            Err(error) => return Err(error),
        };
        Ok(mix.and_then(dto::catalog::MixRefDto::into_id))
    }

    /// A playlist pelo uuid.
    pub async fn playlist(&self, id: &model::PlaylistId) -> Result<model::Playlist, ApiError> {
        let dto: dto::catalog::PlaylistDto = self
            .get_json(Base::V1, &format!("playlists/{}", id.0), &[])
            .await?;
        Ok(dto.into_playlist())
    }

    /// Os itens da playlist, na ordem em que foram adicionados; o que não
    /// é faixa (vídeo, por ora) é pulado.
    pub async fn playlist_items(
        &self,
        id: &model::PlaylistId,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Track>, ApiError> {
        let asked_limit = limit.min(100);
        let dto: dto::catalog::PageDto<dto::catalog::WrappedTrackDto> = self
            .get_json(
                Base::V1,
                &format!("playlists/{}/items", id.0),
                &[
                    ("offset", offset.to_string()),
                    ("limit", asked_limit.to_string()),
                    ("order", "INDEX".into()),
                    ("orderDirection", "ASC".into()),
                ],
            )
            .await?;
        Ok(dto::catalog::into_track_page(dto, asked_limit))
    }

    /// Uma página das faixas recomendadas para a playlist (as "Recommended
    /// songs" do fim da página); o que não é faixa é pulado.
    pub async fn playlist_recommendations(
        &self,
        id: &model::PlaylistId,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Track>, ApiError> {
        let asked_limit = limit.min(100);
        let dto: dto::catalog::PageDto<dto::catalog::WrappedTrackDto> = self
            .get_json(
                Base::V1,
                &format!("playlists/{}/recommendations/items", id.0),
                &[
                    ("offset", offset.to_string()),
                    ("limit", asked_limit.to_string()),
                ],
            )
            .await?;
        Ok(dto::catalog::into_track_page(dto, asked_limit))
    }

    /// Os itens do mix; o que não é faixa é pulado.
    pub async fn mix_items(
        &self,
        id: &model::MixId,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Track>, ApiError> {
        let dto: dto::catalog::PageDto<dto::catalog::WrappedTrackDto> = self
            .get_json(
                Base::V1,
                &format!("mixes/{}/items", id.0),
                &[("offset", offset.to_string()), ("limit", limit.to_string())],
            )
            .await?;
        Ok(dto::catalog::into_track_page(dto, limit))
    }

    /// O mix pelo cabeçalho da sua página (`pages/mix?mixId=`, módulo
    /// MIX_HEADER): título, subtítulo e a imagem maior, já em URL — é a
    /// página que carrega esses campos, não um endpoint do mix. Cabeçalho
    /// sem id fica com o pedido (o TIDAL às vezes omite); página sem
    /// cabeçalho é erro de decodificação.
    pub async fn mix(&self, id: &model::MixId) -> Result<model::Mix, ApiError> {
        let page: Value = self
            .get_json(
                Base::V1,
                "pages/mix",
                &[
                    ("mixId", id.0.clone()),
                    ("deviceType", "BROWSER".to_string()),
                    ("locale", self.locale()),
                ],
            )
            .await?;
        let mut mix = dto::pages::mix_header(&page)
            .ok_or_else(|| ApiError::Decode("a página do mix não trouxe o cabeçalho".into()))?;
        if mix.id.0.is_empty() {
            mix.id = id.clone();
        }
        Ok(mix)
    }
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use crate::api::testing;
    use crate::error::ApiError;
    use crate::test_server::{ScriptedResponse, TestServer};

    const TRACK: &str = include_str!("../tests/fixtures/track.json");
    const ALBUM: &str = include_str!("../tests/fixtures/album.json");
    const ALBUM_TRACKS: &str = include_str!("../tests/fixtures/album_tracks.json");
    const PLAYLIST: &str = include_str!("../tests/fixtures/playlist.json");
    const PLAYLIST_ITEMS: &str = include_str!("../tests/fixtures/playlist_items.json");
    const MIX_ITEMS: &str = include_str!("../tests/fixtures/mix_items.json");
    /// Sintética (o TidalFast não tem fixture de discografia): a página
    /// v1 de `artists/{id}/albums` com as versões repetidas de título que
    /// o endpoint lista de verdade (limpa e explícita, sem ordem estável).
    const ARTIST_ALBUMS: &str = include_str!("../tests/fixtures/artist_albums.json");
    /// Sintética (a biografia real não está no repositório): `{source,
    /// text}` com a marcação `[wimpLink]`/`<br/>` que o TIDAL manda.
    const ARTIST_BIO: &str = include_str!("../tests/fixtures/artist_bio.json");
    /// Sintética (o TidalFast não tem fixture de vídeos): a página v1 de
    /// `artists/{id}/videos`.
    const ARTIST_VIDEOS: &str = include_str!("../tests/fixtures/artist_videos.json");
    /// Sintética (o TidalFast só tem `openapi_artist.json`): o documento
    /// JSON:API de `relationships/similarArtists`, com um identificador
    /// sem recurso incluído e uma capa de `profileArt`.
    const SIMILAR_ARTISTS: &str = include_str!("../tests/fixtures/similar_artists.json");
    /// Sintética: a página v1 do artista (`pages/artist?artistId=`), com
    /// os módulos na ordem da real (`tidal-api.md:211`).
    const ARTIST_PAGE: &str = include_str!("../tests/fixtures/artist_page.json");
    /// Copiada de `labs/TidalFast/src/api/tidal/fixtures/album_review.json`
    /// (dados).
    const ALBUM_REVIEW: &str = include_str!("../tests/fixtures/album_review.json");
    /// Sintética (o TidalFast só tem `album_items_credits.json`, de outro
    /// endpoint): a resposta de `albums/{id}/credits`, `[{type,
    /// contributors: [{name}]}]` com os cantos que o TIDAL manda (papel
    /// sem gente, gente sem nome, entrada sem papel).
    const ALBUM_CREDITS: &str = include_str!("../tests/fixtures/album_credits.json");
    /// Copiada de `labs/TidalFast/src/api/tidal/fixtures/page_album.json`
    /// (dados): a página v1 do álbum (`pages/album?albumId=`).
    const ALBUM_PAGE: &str = include_str!("../tests/fixtures/album_page.json");
    /// Sintética (o TidalFast não tem fixture do cabeçalho): a página v1
    /// do mix (`pages/mix?mixId=`), módulo MIX_HEADER com o mix na forma
    /// v1 (`title`, `subTitle`, `images.{SMALL,MEDIUM,LARGE}` — docs
    /// `tidal-api.md:190,214`), mais o módulo de faixas logo depois.
    const MIX_HEADER: &str = include_str!("../tests/fixtures/mix_header.json");
    /// Copiada de
    /// `labs/TidalFast/src/api/tidal/fixtures/playlist_recommendations.json`
    /// (dados): uma página de `playlists/{id}/recommendations/items`.
    const PLAYLIST_RECOMMENDATIONS: &str =
        include_str!("../tests/fixtures/playlist_recommendations.json");
    /// Copiada de `labs/TidalFast/src/api/tidal/fixtures/openapi_artist.json`
    /// (dados).
    const OPENAPI_ARTIST: &str = include_str!("../tests/fixtures/openapi_artist.json");
    /// Sintética (o TidalFast não tem fixture de rádio): a página v1 de
    /// `tracks/{id}/radio`, duas faixas com ISRC e artistas convidados.
    const TRACK_RADIO: &str = include_str!("../tests/fixtures/track_radio.json");
    /// Sintética (o TidalFast não tem fixture de rádio): a página v1 de
    /// `artists/{id}/radio`.
    const ARTIST_RADIO: &str = include_str!("../tests/fixtures/artist_radio.json");
    /// Sintética (o TidalFast não tem fixture do mix): a resposta de
    /// `tracks/{id}/mix` — o id do TRACK_MIX que a faixa da fixture anuncia.
    const TRACK_MIX: &str = include_str!("../tests/fixtures/track_mix.json");
    /// Sintética: a resposta de `artists/{id}/mix`, o id do ARTIST_MIX do
    /// artista das fixtures.
    const ARTIST_MIX: &str = include_str!("../tests/fixtures/artist_mix.json");
    /// Sintética (o TidalFast não tem fixture de créditos de faixa): a
    /// resposta de `tracks/{id}/credits`, `[{type, contributors}]` com
    /// papel sem gente e gente sem nome.
    const TRACK_CREDITS: &str = include_str!("../tests/fixtures/track_credits.json");
    /// Copiada de
    /// `labs/TidalFast/src/api/tidal/fixtures/album_items_credits.json`
    /// (dados): a página de `albums/{id}/items/credits`, com faixa sem
    /// créditos e um vídeo no meio.
    const ALBUM_ITEMS_CREDITS: &str = include_str!("../tests/fixtures/album_items_credits.json");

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
                ai: false,
                artists: vec![
                    model::ArtistRef {
                        id: model::ArtistId(8847),
                        name: "Daft Punk".into(),
                        picture: Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into(),)),
                    },
                    model::ArtistRef {
                        id: model::ArtistId(3_532_225),
                        name: "Pharrell Williams".into(),
                        picture: None,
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
                date_added: None,
                added_by: None,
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
                    picture: Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into(),)),
                }],
                cover: Some(model::Image("7e58f111-5b1a-492a-aaf1-88fb55ce8a44".into())),
                release_date: Some("2013-05-17".into()),
                number_of_tracks: 13,
                duration_secs: 4_473,
                explicit: false,
                quality: Some(model::AudioQuality::Lossless),
                copyright: Some("(P) 2013 Daft Life Limited".into()),
                copyrights: vec![model::Copyright {
                    kind: model::CopyrightKind::P,
                    text: "(P) 2013 Daft Life Limited".into(),
                }],
                quality_tags: vec!["LOSSLESS".into(), "HIRES_LOSSLESS".into()],
                video_cover: None,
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
    async fn album_review_maps_markup_to_plain_text() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/albums/209237067/review",
            ScriptedResponse::json(200, ALBUM_REVIEW),
        );
        let (_tokens, api) = testing::api(&server);
        let review = api
            .album_review(model::AlbumId(209_237_067))
            .await
            .expect("resenha")
            .expect("o TIDAL tem uma");
        // A marcação do TIDAL vira texto: os links ficam só com o rótulo
        // (o colchete dobrado do rodapé guarda o rótulo de dentro e deixa
        // o fechamento de fora, como o conversor de bio faz).
        assert_eq!(
            review,
            "Named for a street, First Light is the third record by Ada Example \
             and the first without guests. It reads as a diary, \"heavy\" and plain. \
             First Light was also released on vinyl.] ~ A Reviewer"
        );
        assert_eq!(
            testing::gets_to(&server, "/v1/albums/209237067/review").len(),
            1
        );
    }

    #[tokio::test]
    async fn album_review_404_is_none() {
        let server = TestServer::start().await;
        // Álbum sem resenha: o TIDAL responde 404 (como na biografia).
        server.on(
            "GET",
            "/v1/albums/1/review",
            ScriptedResponse::json(404, r#"{"status":404,"subStatus":null}"#),
        );
        let (_tokens, api) = testing::api(&server);
        let review = api
            .album_review(model::AlbumId(1))
            .await
            .expect("sem resenha não é erro");
        assert_eq!(review, None);
        assert_eq!(testing::gets_to(&server, "/v1/albums/1/review").len(), 1);
    }

    #[tokio::test]
    async fn album_credits_map() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/albums/77646164/credits",
            ScriptedResponse::json(200, ALBUM_CREDITS),
        );
        let (_tokens, api) = testing::api(&server);
        let credits = api
            .album_credits(model::AlbumId(77_646_164))
            .await
            .expect("créditos");

        // Uma linha por pessoa, na ordem do TIDAL, com o papel da entrada;
        // papel sem gente (Mixing Engineer, Mastering Engineer) e gente sem
        // nome ("  ") somem; entrada sem papel sai com role None.
        assert_eq!(
            credits,
            vec![
                model::Credit {
                    name: "Daft Punk".into(),
                    role: Some("Main Artist".into()),
                    artist_id: Some(model::ArtistId(8847)),
                },
                model::Credit {
                    name: "Daft Punk".into(),
                    role: Some("Producer".into()),
                    artist_id: Some(model::ArtistId(8847)),
                },
                model::Credit {
                    name: "Thomas Bangalter".into(),
                    role: Some("Producer".into()),
                    artist_id: None,
                },
                model::Credit {
                    name: "Guy-Manuel de Homem-Christo".into(),
                    role: Some("Producer".into()),
                    artist_id: None,
                },
                model::Credit {
                    name: "Thomas Bangalter".into(),
                    role: Some("Composer".into()),
                    artist_id: None,
                },
                model::Credit {
                    name: "Guy-Manuel de Homem-Christo".into(),
                    role: Some("Composer".into()),
                    artist_id: None,
                },
                model::Credit {
                    name: "Sem Papel".into(),
                    role: None,
                    artist_id: None,
                },
            ]
        );
        assert_eq!(
            testing::gets_to(&server, "/v1/albums/77646164/credits").len(),
            1
        );
    }

    #[tokio::test]
    async fn album_page_shelves() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/pages/album",
            ScriptedResponse::json(200, ALBUM_PAGE),
        );
        let (_tokens, api) = testing::api(&server);
        let shelves = api
            .album_page(model::AlbumId(496_439_179))
            .await
            .expect("página do álbum");

        // ALBUM_HEADER e ALBUM_ITEMS (as faixas, que o app já tem por
        // `album_tracks`) não viram shelf; o rodapé, sim, na ordem.
        let titles: Vec<&str> = shelves
            .iter()
            .filter_map(|shelf| shelf.title.as_deref())
            .collect();
        assert_eq!(
            titles,
            [
                "Other versions",
                "More Albums by J. Cole",
                "Related Albums",
                "Related Artists",
            ]
        );

        // Outras versões do mesmo disco: cada uma com os próprios dados.
        let versions = &shelves[0].items;
        assert_eq!(versions.len(), 3);
        assert!(
            matches!(&versions[0].item, model::ShelfItem::Album(album)
                if album.id == model::AlbumId(497_910_903)
                    && album.title == "The Fall-Off"
                    && album.cover == Some(model::Image("147f169d-5234-4445-be76-2eed47ff9c17".into()))
                    && album.quality == Some(model::AudioQuality::Lossless)
                    && !album.explicit),
            "{:?}",
            versions[0]
        );
        assert!(
            matches!(&versions[1].item, model::ShelfItem::Album(album)
                if album.id == model::AlbumId(555_528_761) && album.explicit),
            "{:?}",
            versions[1]
        );
        assert!(
            matches!(&versions[2].item, model::ShelfItem::Album(album)
                if album.id == model::AlbumId(555_528_786)
                    && album.quality == Some(model::AudioQuality::Low)),
            "{:?}",
            versions[2]
        );

        // O "View all" de cada módulo segue o caminho do showMore.
        assert_eq!(
            shelves[1].more.as_deref(),
            Some(
                "pages/single-module-page/e6e3ff1b-d6c4-4773-88d0-0cf97ccfcb59/13/\
                 3f410242-777b-43b6-9acf-6ed91cb95327/1?albumId=496439179&artistId=3652822"
            )
        );
        assert!(
            matches!(&shelves[1].items[0].item, model::ShelfItem::Album(album)
                if album.id == model::AlbumId(432_959_631)
                    && album.title == "The Come Up Mixtape Vol. 1"),
            "{:?}",
            shelves[1].items[0]
        );
        assert!(
            matches!(&shelves[2].items[0].item, model::ShelfItem::Album(album)
                if album.id == model::AlbumId(541_730_786) && album.title == "NEVER SAY DIE"),
            "{:?}",
            shelves[2].items[0]
        );

        // Artistas relacionados, com a capa.
        assert!(
            matches!(&shelves[3].items[0].item, model::ShelfItem::Artist(artist)
                if artist.id == model::ArtistId(15_390_768)
                    && artist.name == "Dreamville"
                    && artist.picture == Some(model::Image("456d092d-b86b-438e-9e83-c2bb4dc14cf6".into()))),
            "{:?}",
            shelves[3].items[0]
        );

        let gets = testing::gets_to(&server, "/v1/pages/album");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("albumId=496439179"), "{path}");
        assert!(path.contains("deviceType=BROWSER"), "{path}");
        assert!(path.contains("locale=en_US"), "{path}");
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

    #[tokio::test]
    async fn playlist_fixture_maps() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003",
            ScriptedResponse::json(200, PLAYLIST),
        );
        let (_tokens, api) = testing::api(&server);
        let id = model::PlaylistId("11111111-aaaa-4bbb-8ccc-000000000003".into());
        let playlist = api.playlist(&id).await.expect("playlist");
        assert_eq!(
            playlist,
            model::Playlist {
                id: id.clone(),
                title: "My Friday".into(),
                description: Some("Songs for Friday".into()),
                creator_name: None, // a fixture só traz o id do criador
                image: Some(model::Image("4261748a-4475-4829-bb02-d0a7c16bb7e6".into())),
                square_image: Some(model::Image("a9e0c3fa-a1d4-4d17-94d7-a0d1ec1f6e3d".into())),
                number_of_tracks: 3,
                duration_secs: 900,
                last_updated: Some("2026-09-01T10:00:00.000+0000".into()),
                public: Some(false),
                followers: None,
            }
        );
        assert_eq!(
            testing::gets_to(
                &server,
                "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003"
            )
            .len(),
            1
        );
    }

    #[tokio::test]
    async fn playlist_items_skip_videos() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/items",
            ScriptedResponse::json(200, PLAYLIST_ITEMS),
        );
        let (_tokens, api) = testing::api(&server);
        let id = model::PlaylistId("11111111-aaaa-4bbb-8ccc-000000000003".into());
        let page = api
            .playlist_items(&id, 0, 100)
            .await
            .expect("itens da playlist");
        assert_eq!(page.total, 4, "o total é o do envelope, com o vídeo");
        assert_eq!(page.items.len(), 3, "o vídeo é pulado");
        assert_eq!(page.limit, 100, "o limit é a janela da resposta");
        assert!(
            !page.has_more(),
            "a janela cobre o total mesmo com o vídeo pulado"
        );
        assert_eq!(page.items[0].id, model::TrackId(77_646_168));
        assert_eq!(page.items[0].title, "Get Lucky");
        assert_eq!(
            page.items[0].date_added.as_deref(),
            Some("2026-09-01T10:00:00.000+0000"),
            "o `dateAdded` do item chega à faixa"
        );
        assert_eq!(page.items[0].added_by, None, "o v1 não traz `addedBy`");
        assert_eq!(page.items[1].id, model::TrackId(77_646_169));
        assert_eq!(page.items[1].title, "Contact");
        let gets = testing::gets_to(
            &server,
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/items",
        );
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("offset=0"), "{path}");
        assert!(path.contains("limit=100"), "{path}");
        assert!(path.contains("order=INDEX"), "{path}");
        assert!(path.contains("orderDirection=ASC"), "{path}");
    }

    #[tokio::test]
    async fn playlist_items_cap_limit_at_100() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/items",
            ScriptedResponse::json(200, PLAYLIST_ITEMS),
        );
        let (_tokens, api) = testing::api(&server);
        let id = model::PlaylistId("11111111-aaaa-4bbb-8ccc-000000000003".into());
        let page = api
            .playlist_items(&id, 0, 500)
            .await
            .expect("itens da playlist");
        assert_eq!(page.limit, 100);
        let path = &testing::gets_to(
            &server,
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/items",
        )[0]
        .path;
        assert!(path.contains("limit=100"), "{path}");
        assert!(!path.contains("limit=500"), "{path}");
    }

    #[tokio::test]
    async fn playlist_recommendations_page() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/recommendations/items",
            ScriptedResponse::json(200, PLAYLIST_RECOMMENDATIONS),
        );
        let (_tokens, api) = testing::api(&server);
        let id = model::PlaylistId("11111111-aaaa-4bbb-8ccc-000000000003".into());
        let page = api
            .playlist_recommendations(&id, 0, 50)
            .await
            .expect("recomendações");

        // O `total` é o do envelope (100 recomendadas); o `limit`, a
        // janela da resposta (2), que é o que mantém a paginação certa.
        assert_eq!(page.total, 100);
        assert_eq!(page.offset, 0);
        assert_eq!(page.limit, 2);
        assert!(page.has_more());
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].id, model::TrackId(332_900_812));
        assert_eq!(page.items[0].title, "Warrior Song");
        assert_eq!(page.items[0].duration_secs, 118);
        assert_eq!(page.items[0].artists[0].name, "An Artist");
        assert_eq!(page.items[0].artists[1].name, "A Guest");
        assert_eq!(
            page.items[0]
                .album
                .as_ref()
                .map(|album| album.title.as_str()),
            Some("Songs")
        );
        assert!(page.items[0].streamable);
        assert_eq!(page.items[1].id, model::TrackId(72_355_458));
        assert_eq!(page.items[1].title, "Stereo Test");
        assert!(page.items[1].explicit);
        assert_eq!(
            page.items[1]
                .album
                .as_ref()
                .and_then(|album| album.cover.clone()),
            None
        );

        let gets = testing::gets_to(
            &server,
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/recommendations/items",
        );
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("offset=0"), "{path}");
        assert!(path.contains("limit=50"), "{path}");
    }

    #[tokio::test]
    async fn playlist_recommendations_cap_limit_at_100() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/recommendations/items",
            ScriptedResponse::json(200, "{}"),
        );
        let (_tokens, api) = testing::api(&server);
        let id = model::PlaylistId("11111111-aaaa-4bbb-8ccc-000000000003".into());
        api.playlist_recommendations(&id, 100, 500)
            .await
            .expect("página vazia");
        let path = &testing::gets_to(
            &server,
            "/v1/playlists/11111111-aaaa-4bbb-8ccc-000000000003/recommendations/items",
        )[0]
        .path;
        assert!(path.contains("limit=100"), "{path}");
        assert!(!path.contains("limit=500"), "{path}");
        assert!(path.contains("offset=100"), "{path}");
    }

    #[tokio::test]
    async fn mix_items_skip_videos() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/mixes/000ec0b01da1ddd752ec5dee553d48/items",
            ScriptedResponse::json(200, MIX_ITEMS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api
            .mix_items(
                &model::MixId("000ec0b01da1ddd752ec5dee553d48".into()),
                0,
                100,
            )
            .await
            .expect("itens do mix");
        assert_eq!(page.total, 3, "o total é o do envelope, com o vídeo");
        assert_eq!(page.items.len(), 2, "o vídeo é pulado");
        assert_eq!(page.items[0].id, model::TrackId(77_646_168));
        assert_eq!(page.items[0].title, "Get Lucky");
        assert_eq!(page.items[1].id, model::TrackId(77_646_169));
        // O `streamReady` true vence o `allowStreaming` false.
        assert!(page.items[1].streamable);
        assert_eq!(
            testing::gets_to(&server, "/v1/mixes/000ec0b01da1ddd752ec5dee553d48/items").len(),
            1
        );
    }

    #[tokio::test]
    async fn mix_header_maps() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/pages/mix",
            ScriptedResponse::json(200, MIX_HEADER),
        );
        let (_tokens, api) = testing::api(&server);
        let mix = api
            .mix(&model::MixId("0011a3f1f4f6d36dd5a4c2e9a1c6b0".into()))
            .await
            .expect("mix");

        assert_eq!(
            mix.id,
            model::MixId("0011a3f1f4f6d36dd5a4c2e9a1c6b0".into())
        );
        assert_eq!(mix.title, "My Daily Discovery");
        assert_eq!(mix.subtitle.as_deref(), Some("Daft Punk, Justice and more"));
        // A imagem maior (LARGE, 1500), já em URL — o mix não dá uuid.
        assert_eq!(
            mix.image_url.as_deref(),
            Some("https://images.tidal.com/mix/daily/l.jpg")
        );

        let gets = testing::gets_to(&server, "/v1/pages/mix");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(
            path.contains("mixId=0011a3f1f4f6d36dd5a4c2e9a1c6b0"),
            "{path}"
        );
        assert!(path.contains("deviceType=BROWSER"), "{path}");
        assert!(path.contains("locale=en_US"), "{path}");
    }

    #[tokio::test]
    async fn mix_header_without_id_uses_the_requested_one() {
        let server = TestServer::start().await;
        // O mix do cabeçalho às vezes vem sem id: o pedido entra.
        server.on(
            "GET",
            "/v1/pages/mix",
            ScriptedResponse::json(
                200,
                r#"{"rows":[{"modules":[{"type":"MIX_HEADER","mix":{
                    "title":"My Mix 1","subTitle":"Daft Punk, Justice and more"}}]}]}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let mix = api
            .mix(&model::MixId("000ec0b01da1ddd752ec5dee553d48".into()))
            .await
            .expect("mix");
        assert_eq!(
            mix.id,
            model::MixId("000ec0b01da1ddd752ec5dee553d48".into())
        );
        assert_eq!(mix.title, "My Mix 1");
        assert_eq!(mix.image_url, None);
    }

    /// O cabeçalho do mix lê a cor do título (v2 `titleTextInfo.color`).
    #[tokio::test]
    async fn mix_header_reads_title_color() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/pages/mix",
            ScriptedResponse::json(
                200,
                r##"{"rows":[{"modules":[{"type":"MIX_HEADER","mix":{
                    "id":"0011a3f1f4f6d36dd5a4c2e9a1c6b0",
                    "titleTextInfo":{"text":"My Mix 1","color":"#DE6859"},
                    "subTitle":"Daft Punk"}}]}]}"##,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let mix = api
            .mix(&model::MixId("0011a3f1f4f6d36dd5a4c2e9a1c6b0".into()))
            .await
            .expect("mix");
        assert_eq!(mix.title, "My Mix 1");
        assert_eq!(mix.title_color.as_deref(), Some("#DE6859"));
    }

    /// Cor sem `#` não é cor: cai fora em vez de pintar errado.
    #[tokio::test]
    async fn mix_header_ignores_bare_title_color() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/pages/mix",
            ScriptedResponse::json(
                200,
                r##"{"rows":[{"modules":[{"type":"MIX_HEADER","mix":{
                    "id":"0011a3f1f4f6d36dd5a4c2e9a1c6b0",
                    "titleTextInfo":{"text":"My Mix 1","color":"DE6859"},
                    "subTitle":"Daft Punk"}}]}]}"##,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let mix = api
            .mix(&model::MixId("0011a3f1f4f6d36dd5a4c2e9a1c6b0".into()))
            .await
            .expect("mix");
        assert_eq!(mix.title_color, None);
    }

    #[tokio::test]
    async fn mix_page_without_header_is_an_error() {
        let server = TestServer::start().await;
        // Página sem MIX_HEADER (o TIDAL mudou a página): erro legível,
        // não um mix vazio a atravessar o app.
        server.on("GET", "/v1/pages/mix", ScriptedResponse::json(200, "{}"));
        let (_tokens, api) = testing::api(&server);
        let error = api
            .mix(&model::MixId("0000".into()))
            .await
            .expect_err("sem cabeçalho");
        assert!(matches!(error, ApiError::Decode(_)), "{error:?}");
    }

    #[tokio::test]
    async fn artist_albums_filter_and_dedupe() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/artists/8847/albums",
            ScriptedResponse::json(200, ARTIST_ALBUMS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api
            .artist_albums(model::ArtistId(8847), model::ReleaseFilter::Albums, 0, 100)
            .await
            .expect("discografia");

        // O endpoint lista todas as versões (o total é o do envelope); os
        // itens saem com uma versão de cada título, na ordem em que a
        // primeira veio.
        assert_eq!(page.total, 6, "o total é o do envelope, com as versões");
        let titles: Vec<&str> = page.items.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Discovery", "Random Access Memories", "TRON: Legacy"]
        );
        // A explícita fica no lugar da primeira versão do título.
        assert_eq!(page.items[0].id, model::AlbumId(77_646_002));
        assert!(page.items[0].explicit);
        assert_eq!(page.items[1].id, model::AlbumId(77_646_004));
        assert!(page.items[1].explicit);
        // Título sem versão repetida: o de sempre.
        assert_eq!(page.items[2].id, model::AlbumId(77_646_005));
        assert!(!page.items[2].explicit);
        assert_eq!(
            page.items[0].release_date.as_deref(),
            Some("2001-03-12"),
            "a versão guardada carrega os próprios dados"
        );

        let gets = testing::gets_to(&server, "/v1/artists/8847/albums");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("filter=ALBUMS"), "{path}");
        assert!(path.contains("offset=0"), "{path}");
        assert!(path.contains("limit=100"), "{path}");
    }

    #[tokio::test]
    async fn artist_albums_filter_value_follows_the_variant() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/artists/8847/albums",
            ScriptedResponse::json(200, ARTIST_ALBUMS),
        );
        let (_tokens, api) = testing::api(&server);
        api.artist_albums(
            model::ArtistId(8847),
            model::ReleaseFilter::EpSingles,
            50,
            25,
        )
        .await
        .expect("EPs e singles");
        // O AppearsOn divide o filtro do Compilations (é o que o v1 tem).
        api.artist_albums(
            model::ArtistId(8847),
            model::ReleaseFilter::AppearsOn,
            0,
            25,
        )
        .await
        .expect("appears on");

        let gets = testing::gets_to(&server, "/v1/artists/8847/albums");
        assert_eq!(gets.len(), 2);
        assert!(
            gets[0].path.contains("filter=EPSANDSINGLES"),
            "{}",
            gets[0].path
        );
        assert!(gets[0].path.contains("offset=50"), "{}", gets[0].path);
        assert!(gets[0].path.contains("limit=25"), "{}", gets[0].path);
        assert!(
            gets[1].path.contains("filter=COMPILATIONS"),
            "{}",
            gets[1].path
        );
    }

    #[tokio::test]
    async fn bio_404_is_none() {
        let server = TestServer::start().await;
        // Artista pequeno: o TIDAL responde 404 quando não tem biografia.
        server.on(
            "GET",
            "/v1/artists/1/bio",
            ScriptedResponse::json(404, r#"{"status":404,"subStatus":null}"#),
        );
        let (_tokens, api) = testing::api(&server);
        let bio = api
            .artist_bio(model::ArtistId(1))
            .await
            .expect("sem biografia não é erro");
        assert_eq!(bio, None);
        assert_eq!(testing::gets_to(&server, "/v1/artists/1/bio").len(), 1);
    }

    #[tokio::test]
    async fn bio_markup_becomes_plain_text() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/artists/8847/bio",
            ScriptedResponse::json(200, ARTIST_BIO),
        );
        let (_tokens, api) = testing::api(&server);
        let bio = api
            .artist_bio(model::ArtistId(8847))
            .await
            .expect("biografia")
            .expect("o TIDAL tem uma");
        // `<br/><br/>` separa os parágrafos; os links ficam só com o
        // rótulo e as outras marcações (`<i>`) somem.
        assert_eq!(
            bio,
            "Daft Punk is a French electronic duo formed in 1993 by Thomas Bangalter \
             and Guy-Manuel de Homem-Christo.\n\nThey rose to fame with Discovery (2001) \
             and won five awards for Random Access Memories (2013)."
        );
    }

    #[tokio::test]
    async fn artist_videos_page() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/artists/8847/videos",
            ScriptedResponse::json(200, ARTIST_VIDEOS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api
            .artist_videos(model::ArtistId(8847), 20, 10)
            .await
            .expect("vídeos");

        assert_eq!(page.offset, 20);
        assert_eq!(page.limit, 10);
        assert_eq!(page.total, 22);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].id, model::VideoId(9_000_001));
        assert_eq!(page.items[0].title, "Around the World (Video)");
        assert_eq!(page.items[0].duration_secs, 245);
        assert_eq!(
            page.items[0].cover,
            Some(model::Image("dddd0001-0000-4000-8000-000000000001".into()))
        );
        assert_eq!(page.items[0].artists[0].name, "Daft Punk");
        assert_eq!(
            page.items[1].artists[1].name, "Julian Casablancas",
            "o artista único vira lista quando a lista não veio"
        );
        assert_eq!(page.items[1].release_date.as_deref(), Some("2013-12-02"));

        let gets = testing::gets_to(&server, "/v1/artists/8847/videos");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("offset=20"), "{path}");
        assert!(path.contains("limit=10"), "{path}");
    }

    #[tokio::test]
    async fn similar_artists_map() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/artists/8847/relationships/similarArtists",
            ScriptedResponse::json(200, SIMILAR_ARTISTS),
        );
        let (_tokens, api) = testing::api(&server);
        let artists = api
            .similar_artists(model::ArtistId(8847))
            .await
            .expect("similares");

        // A ordem é a do `data` do documento; o identificador 88 não tem
        // recurso em `included` e é pulado, sem erro.
        let names: Vec<&str> = artists.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Air", "Cassius", "Justice"]);
        assert_eq!(artists[0].id, model::ArtistId(77));
        assert_eq!(artists[1].id, model::ArtistId(99));
        assert_eq!(artists[2].id, model::ArtistId(101));
        // A capa vem do `profileArt` incluído (o uuid atrás do endereço
        // do arquivo); artista sem capa fica `None`.
        assert_eq!(
            artists[0].picture,
            Some(model::Image("aa11bb22-cc33-dd44-ee55-ff6677889900".into()))
        );
        assert_eq!(artists[1].picture, None);
        assert_eq!(artists[2].picture, None);

        let gets = testing::gets_to(&server, "/v2/artists/8847/relationships/similarArtists");
        assert_eq!(gets.len(), 1, "sem cursor, uma página só");
        let path = &gets[0].path;
        assert!(
            path.contains("include=similarArtists%2CsimilarArtists.profileArt"),
            "{path}"
        );
    }

    #[tokio::test]
    async fn similar_artists_follow_cursor() {
        let server = TestServer::start().await;
        let page1 = r#"{"data":[{"id":"201","type":"artists"},{"id":"202","type":"artists"}],
            "included":[
                {"id":"201","type":"artists","attributes":{"name":"Justice"}},
                {"id":"202","type":"artists","attributes":{"name":"Polo & Pan"}}
            ],
            "links":{"meta":{"nextCursor":"c1%3Dnext"}}}"#;
        let page2 = r#"{"data":[{"id":"203","type":"artists"}],
            "included":[{"id":"203","type":"artists","attributes":{"name":"Kavinsky"}}],
            "links":{"self":"/x"}}"#;
        server.on(
            "GET",
            "/v2/artists/8847/relationships/similarArtists",
            ScriptedResponse::json(200, page1),
        );
        server.on(
            "GET",
            "/v2/artists/8847/relationships/similarArtists",
            ScriptedResponse::json(200, page2),
        );
        let (_tokens, api) = testing::api(&server);
        let artists = api
            .similar_artists(model::ArtistId(8847))
            .await
            .expect("similares em duas páginas");
        let names: Vec<&str> = artists.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Justice", "Polo & Pan", "Kavinsky"]);

        let gets = testing::gets_to(&server, "/v2/artists/8847/relationships/similarArtists");
        assert_eq!(gets.len(), 2);
        // O cursor vem decodificado (`c1%3Dnext` → `c1=next`) e volta
        // escapado só uma vez, na query.
        assert!(
            gets[1].path.contains("page%5Bcursor%5D=c1%3Dnext"),
            "{}",
            gets[1].path
        );
        assert!(
            !gets[1].path.contains("%25"),
            "cursor não é escapado duas vezes"
        );
    }

    #[tokio::test]
    async fn artist_followers_map_and_404_is_none() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/artists/9249",
            ScriptedResponse::json(200, OPENAPI_ARTIST),
        );
        server.on(
            "GET",
            "/v2/artists/1",
            ScriptedResponse::json(404, r#"{"status":404}"#),
        );
        let (_tokens, api) = testing::api(&server);
        let followers = api
            .artist_followers(model::ArtistId(9249))
            .await
            .expect("seguidores");
        assert_eq!(followers, Some(1_951_000), "numberOfFollowers da fixture");
        assert_eq!(
            api.artist_followers(model::ArtistId(1))
                .await
                .expect("artista sem ficha no openapi"),
            None
        );
    }

    #[tokio::test]
    async fn artist_page_modules() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/pages/artist",
            ScriptedResponse::json(200, ARTIST_PAGE),
        );
        let (_tokens, api) = testing::api(&server);
        let shelves = api
            .artist_page(model::ArtistId(8847))
            .await
            .expect("página do artista");

        // ARTIST_HEADER e ARTICLE_LIST não viram shelf; os módulos de
        // lista, sim, na ordem da página.
        let titles: Vec<&str> = shelves
            .iter()
            .filter_map(|shelf| shelf.title.as_deref())
            .collect();
        assert_eq!(titles, ["Top tracks", "Albums", "Videos", "Fans also like"]);

        assert!(
            matches!(
                &shelves[0].items[0].item,
                model::ShelfItem::Track(track)
                    if track.id == model::TrackId(77_646_168) && track.title == "Get Lucky"
            ),
            "{:?}",
            shelves[0].items[0]
        );
        assert!(
            matches!(
                &shelves[0].items[1].item,
                model::ShelfItem::Track(track) if track.title == "Instant Crush"
            ),
            "{:?}",
            shelves[0].items[1]
        );

        // O "View all" do módulo de álbuns segue marcado para o host v2.
        assert_eq!(
            shelves[1].more.as_deref(),
            Some("v2/artist/ARTIST_ALBUMS/view-all?artistId=8847&limit=50&offset=0")
        );
        assert!(
            matches!(
                &shelves[1].items[0].item,
                model::ShelfItem::Album(album)
                    if album.id == model::AlbumId(77_646_164)
                        && album.title == "Random Access Memories"
            ),
            "{:?}",
            shelves[1].items[0]
        );

        assert!(
            matches!(
                &shelves[2].items[0].item,
                model::ShelfItem::Video(video)
                    if video.id == model::VideoId(9_000_001)
                        && video.title == "Around the World (Video)"
            ),
            "{:?}",
            shelves[2].items[0]
        );

        assert!(
            matches!(
                &shelves[3].items[0].item,
                model::ShelfItem::Artist(artist)
                    if artist.id == model::ArtistId(101) && artist.name == "Justice"
            ),
            "{:?}",
            shelves[3].items[0]
        );

        let gets = testing::gets_to(&server, "/v1/pages/artist");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("artistId=8847"), "{path}");
        assert!(path.contains("deviceType=BROWSER"), "{path}");
    }

    #[tokio::test]
    async fn track_radio_maps() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/tracks/77646168/radio",
            ScriptedResponse::json(200, TRACK_RADIO),
        );
        let (_tokens, api) = testing::api(&server);
        let tracks = api
            .track_radio(model::TrackId(77_646_168), 50)
            .await
            .expect("rádio da faixa");

        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].id, model::TrackId(77_646_165));
        assert_eq!(tracks[0].title, "Instant Crush");
        assert_eq!(
            tracks[0].artists,
            vec![
                model::ArtistRef {
                    id: model::ArtistId(8847),
                    name: "Daft Punk".into(),
                    picture: Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into(),)),
                },
                model::ArtistRef {
                    id: model::ArtistId(146),
                    name: "Julian Casablancas".into(),
                    picture: None,
                },
            ]
        );
        assert_eq!(tracks[0].track_number, 5);
        assert_eq!(tracks[0].duration_secs, 337);
        assert_eq!(
            tracks[0].album.as_ref().map(|album| album.id),
            Some(model::AlbumId(77_646_164))
        );
        assert_eq!(tracks[0].quality, Some(model::AudioQuality::Lossless));
        assert!(tracks[0].streamable);
        assert_eq!(tracks[1].id, model::TrackId(77_646_169));
        assert_eq!(tracks[1].title, "Contact");

        let gets = testing::gets_to(&server, "/v1/tracks/77646168/radio");
        assert_eq!(gets.len(), 1);
        assert!(gets[0].path.contains("limit=50"), "{}", gets[0].path);
    }

    #[tokio::test]
    async fn track_radio_404_is_empty() {
        let server = TestServer::start().await;
        // Faixa sem rádio: o TIDAL responde 404 e a rádio sai vazia (como
        // o `get_optional` do TidalFast) — não é erro.
        server.on(
            "GET",
            "/v1/tracks/1/radio",
            ScriptedResponse::json(404, r#"{"status":404,"subStatus":null}"#),
        );
        let (_tokens, api) = testing::api(&server);
        let tracks = api
            .track_radio(model::TrackId(1), 50)
            .await
            .expect("sem rádio não é erro");
        assert!(tracks.is_empty());
        assert_eq!(testing::gets_to(&server, "/v1/tracks/1/radio").len(), 1);
    }

    #[tokio::test]
    async fn artist_radio_maps() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/artists/8847/radio",
            ScriptedResponse::json(200, ARTIST_RADIO),
        );
        let (_tokens, api) = testing::api(&server);
        let tracks = api
            .artist_radio(model::ArtistId(8847), 500)
            .await
            .expect("rádio do artista");

        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].id, model::TrackId(77_646_161));
        assert_eq!(tracks[0].title, "Da Funk");
        assert_eq!(tracks[1].title, "Around the World");
        assert_eq!(
            tracks[1].album.as_ref().map(|album| album.title.as_str()),
            Some("Homework")
        );

        // O limit é capado no teto que o v1 responde.
        let gets = testing::gets_to(&server, "/v1/artists/8847/radio");
        assert_eq!(gets.len(), 1);
        assert!(gets[0].path.contains("limit=100"), "{}", gets[0].path);
        assert!(!gets[0].path.contains("limit=500"), "{}", gets[0].path);
    }

    #[tokio::test]
    async fn mix_id_resolves() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/tracks/77646168/mix",
            ScriptedResponse::json(200, TRACK_MIX),
        );
        server.on(
            "GET",
            "/v1/tracks/77646169/mix",
            ScriptedResponse::json(200, r#"{"id":""}"#),
        );
        server.on(
            "GET",
            "/v1/artists/8847/mix",
            ScriptedResponse::json(200, ARTIST_MIX),
        );
        server.on(
            "GET",
            "/v1/artists/1/mix",
            ScriptedResponse::json(404, r#"{"status":404,"subStatus":null}"#),
        );
        let (_tokens, api) = testing::api(&server);

        let mix = api
            .track_mix_id(model::TrackId(77_646_168))
            .await
            .expect("mix da faixa")
            .expect("o TIDAL tem um");
        assert_eq!(mix, model::MixId("0016b9ee0a2a4c1f4d2c3e2d4f".into()));

        // Id vazio na resposta: sem mix para semear.
        assert_eq!(
            api.track_mix_id(model::TrackId(77_646_169))
                .await
                .expect("mix vazio"),
            None
        );

        let artist_mix = api
            .artist_mix_id(model::ArtistId(8847))
            .await
            .expect("mix do artista")
            .expect("o TIDAL tem um");
        assert_eq!(
            artist_mix,
            model::MixId("000ec0b01da1ddd752ec5dee553d48".into())
        );

        // Artista sem mix (404): `None`, não erro.
        assert_eq!(
            api.artist_mix_id(model::ArtistId(1))
                .await
                .expect("sem mix"),
            None
        );

        assert_eq!(
            testing::gets_to(&server, "/v1/tracks/77646168/mix").len(),
            1
        );
        assert_eq!(testing::gets_to(&server, "/v1/artists/8847/mix").len(), 1);
    }

    #[tokio::test]
    async fn isrc_parses_to_track() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/tracks/77646168",
            ScriptedResponse::json(200, TRACK),
        );
        let (_tokens, api) = testing::api(&server);
        let track = api.track(model::TrackId(77_646_168)).await.expect("faixa");
        // O ISRC é o que a dedupe por gravação da fila (Task 2) casa.
        assert_eq!(track.isrc.as_deref(), Some("USQX91300108"));
        assert_eq!(testing::gets_to(&server, "/v1/tracks/77646168").len(), 1);
    }

    #[tokio::test]
    async fn track_credits_map() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/tracks/77646168/credits",
            ScriptedResponse::json(200, TRACK_CREDITS),
        );
        let (_tokens, api) = testing::api(&server);
        let credits = api
            .track_credits(model::TrackId(77_646_168))
            .await
            .expect("créditos");

        // Uma linha por pessoa, na ordem do TIDAL, com o papel da entrada;
        // papel sem gente (Mixing Engineer) e gente sem nome ("  ") somem.
        assert_eq!(
            credits,
            vec![
                model::Credit {
                    name: "Daft Punk".into(),
                    role: Some("Main Artist".into()),
                    artist_id: Some(model::ArtistId(8847)),
                },
                model::Credit {
                    name: "Thomas Bangalter".into(),
                    role: Some("Producer".into()),
                    artist_id: None,
                },
                model::Credit {
                    name: "Guy-Manuel de Homem-Christo".into(),
                    role: Some("Producer".into()),
                    artist_id: None,
                },
            ]
        );
        let gets = testing::gets_to(&server, "/v1/tracks/77646168/credits");
        assert_eq!(gets.len(), 1);
        assert!(
            gets[0].path.contains("includeContributors=true"),
            "{}",
            gets[0].path
        );
    }

    #[tokio::test]
    async fn album_track_credits_paged() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v1/albums/209237067/items/credits",
            ScriptedResponse::json(200, ALBUM_ITEMS_CREDITS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api
            .album_track_credits(model::AlbumId(209_237_067), 0, 100)
            .await
            .expect("créditos por faixa");

        // O total é o do envelope (com o vídeo); o vídeo sai e cada faixa
        // segue com os próprios papéis.
        assert_eq!(page.total, 3);
        assert_eq!(page.limit, 100);
        assert_eq!(page.offset, 0);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].track_id, model::TrackId(209_237_068));
        assert_eq!(
            page.items[0].credits,
            vec![
                model::Credit {
                    name: "Ada Example".into(),
                    role: Some("Producer".into()),
                    artist_id: Some(model::ArtistId(3_652_822)),
                },
                model::Credit {
                    name: "Bo Sample".into(),
                    role: Some("Composer".into()),
                    artist_id: None,
                },
                model::Credit {
                    name: "Ada Example".into(),
                    role: Some("Composer".into()),
                    artist_id: Some(model::ArtistId(3_652_822)),
                },
                model::Credit {
                    name: "Cy Placeholder".into(),
                    role: Some("AdditionalProducer".into()),
                    artist_id: Some(model::ArtistId(7_776_423)),
                },
            ]
        );
        assert_eq!(page.items[1].track_id, model::TrackId(209_237_069));
        assert!(page.items[1].credits.is_empty(), "faixa sem créditos");

        let gets = testing::gets_to(&server, "/v1/albums/209237067/items/credits");
        assert_eq!(gets.len(), 1);
        assert!(gets[0].path.contains("offset=0"), "{}", gets[0].path);
        assert!(gets[0].path.contains("limit=100"), "{}", gets[0].path);
    }
}
