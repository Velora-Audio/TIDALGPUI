//! A coleção do usuário e as listas da conta: os favoritos (faixas,
//! álbuns e artistas, embrulhados em `{created, item}`), os ids de todos
//! os favoritos de uma vez, as playlists próprias, as pastas de playlists
//! (v2), o recentemente tocado e as faixas mais ouvidas da conta. O id do
//! usuário vem dos tokens (`users/{id}`), como em `account.rs`.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use tidalgpui_model as model;

use crate::api::{Base, TidalApi, WriteBody};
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
/// O teto do `limit` de `favorites/mixes`.
const MIXES_LIMIT_CAP: u32 = 50;
/// O `limit` de cada página das listas de bloqueio.
const BLOCKS_PAGE_LIMIT: u32 = 100;
/// Teto de ids lidos de uma lista de bloqueio (uma resposta patológica não
/// prende o cliente — o mesmo teto do TidalFast).
const BLOCKS_ITEMS_CAP: usize = 5_000;
/// A pasta raiz do v2.
const ROOT_FOLDER: &str = "root";

/// O cache dos ids de favoritos da conta, por tipo. `epoch` sobe a cada
/// escrita: uma leitura que começou antes de uma escrita não grava o cache.
#[derive(Debug, Default)]
pub(crate) struct FavoriteCache {
    ids: HashMap<model::FavoriteKind, Vec<u64>>,
    epoch: u64,
}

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

    /// Uma página dos vídeos favoritados, do mais recente ao mais antigo.
    pub async fn favorite_videos(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Video>, ApiError> {
        let page = self
            .favorites_raw::<dto::pages::VideoDto>("videos", offset, limit)
            .await?;
        Ok(dto::collection::into_favorite_page(
            page,
            limit,
            dto::pages::VideoDto::into_video,
        ))
    }

    /// Uma página dos mixes e rádios da coleção (v2 `favorites/mixes`), do
    /// mais recente ao mais antigo; o teto do TIDAL é 50 por página.
    pub async fn favorite_mixes(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Mix>, ApiError> {
        let limit = limit.min(MIXES_LIMIT_CAP);
        let page: dto::catalog::PageDto<dto::pages::MixDto> = self
            .get_json(
                Base::V2,
                "favorites/mixes",
                &[
                    ("limit", limit.to_string()),
                    ("offset", offset.to_string()),
                    ("order", "DATE".to_string()),
                    ("orderDirection", "DESC".to_string()),
                ],
            )
            .await?;
        Ok(page.into_page(limit, dto::pages::MixDto::into_mix))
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

    /// Os ids de um tipo pelo cache da API: a primeira leitura vai ao TIDAL
    /// (`favorite_ids`), as seguintes saem dele. Cada escrita de favorito o
    /// atualiza.
    pub async fn cached_favorite_ids(
        &self,
        kind: model::FavoriteKind,
    ) -> Result<model::FavoriteIds, ApiError> {
        let epoch = {
            let cache = self.favorites.lock().expect("cache de favoritos");
            if let Some(ids) = cache.ids.get(&kind) {
                return Ok(model::FavoriteIds { ids: ids.clone() });
            }
            cache.epoch
        };
        let fresh = self.favorite_ids(kind).await?;
        let mut cache = self.favorites.lock().expect("cache de favoritos");
        if cache.epoch == epoch {
            cache.ids.insert(kind, fresh.ids.clone());
        }
        Ok(fresh)
    }

    /// Favorita um item. Faixa, álbum e artista vão para
    /// `users/{id}/favorites/{tipo}s`; playlist alheia entra na raiz da
    /// coleção (`add-favorites`); mix vai para `favorites/mixes/add`.
    pub async fn add_favorite(&self, item: &model::FavoriteItem) -> Result<(), ApiError> {
        let user = self.tokens().user_id();
        match item {
            model::FavoriteItem::Track(id) => {
                let path = format!("users/{user}/favorites/tracks");
                self.post_favorite_form(&path, ("trackIds", "trackId"), id.0)
                    .await?;
                self.note_favorite_write(Some((model::FavoriteKind::Tracks, id.0)), true);
            }
            model::FavoriteItem::Album(id) => {
                let path = format!("users/{user}/favorites/albums");
                self.post_favorite_form(&path, ("albumIds", "albumId"), id.0)
                    .await?;
                self.note_favorite_write(Some((model::FavoriteKind::Albums, id.0)), true);
            }
            model::FavoriteItem::Artist(id) => {
                let path = format!("users/{user}/favorites/artists");
                self.post_favorite_form(&path, ("artistIds", "artistId"), id.0)
                    .await?;
                self.note_favorite_write(Some((model::FavoriteKind::Artists, id.0)), true);
            }
            model::FavoriteItem::Playlist(id) => {
                self.send_write(
                    reqwest::Method::PUT,
                    Base::V2,
                    "my-collection/playlists/folders/add-favorites",
                    &[
                        ("folderId", ROOT_FOLDER.to_string()),
                        ("uuids", id.0.clone()),
                    ],
                    &[],
                    None,
                )
                .await?;
                self.note_favorite_write(None, true);
            }
            model::FavoriteItem::Mix(id) => {
                self.set_mix_favorite(id, true).await?;
                self.note_favorite_write(None, true);
            }
        }
        Ok(())
    }

    /// Desfavorita um item (o inverso de `add_favorite`). Faixa, álbum e
    /// artista são DELETE; um 404 vale como já removido.
    pub async fn remove_favorite(&self, item: &model::FavoriteItem) -> Result<(), ApiError> {
        let user = self.tokens().user_id();
        match item {
            model::FavoriteItem::Track(id) => {
                self.delete_favorite_path(&format!("users/{user}/favorites/tracks/{}", id.0))
                    .await?;
                self.note_favorite_write(Some((model::FavoriteKind::Tracks, id.0)), false);
            }
            model::FavoriteItem::Album(id) => {
                self.delete_favorite_path(&format!("users/{user}/favorites/albums/{}", id.0))
                    .await?;
                self.note_favorite_write(Some((model::FavoriteKind::Albums, id.0)), false);
            }
            model::FavoriteItem::Artist(id) => {
                self.delete_favorite_path(&format!("users/{user}/favorites/artists/{}", id.0))
                    .await?;
                self.note_favorite_write(Some((model::FavoriteKind::Artists, id.0)), false);
            }
            model::FavoriteItem::Playlist(id) => {
                self.remove_from_collection(format!("trn:playlist:{}", id.0))
                    .await?;
                self.note_favorite_write(None, false);
            }
            model::FavoriteItem::Mix(id) => {
                self.set_mix_favorite(id, false).await?;
                self.note_favorite_write(None, false);
            }
        }
        Ok(())
    }

    /// Segue um artista: é favoritá-lo (o TIDAL não tem outra lista).
    pub async fn follow_artist(&self, id: model::ArtistId) -> Result<(), ApiError> {
        self.add_favorite(&model::FavoriteItem::Artist(id)).await
    }

    /// Deixa de seguir um artista: é desfavoritá-lo.
    pub async fn unfollow_artist(&self, id: model::ArtistId) -> Result<(), ApiError> {
        self.remove_favorite(&model::FavoriteItem::Artist(id)).await
    }

    /// POST do form de um favorito. O campo vai no plural (`trackIds`…); um
    /// 400 repete uma vez com o singular (`trackId`…), como no TidalFast.
    async fn post_favorite_form(
        &self,
        path: &str,
        (plural, singular): (&str, &str),
        id: u64,
    ) -> Result<(), ApiError> {
        let form = |field: &str| Some(WriteBody::Form(vec![(field.to_string(), id.to_string())]));
        match self
            .send_write(
                reqwest::Method::POST,
                Base::V1,
                path,
                &[],
                &[],
                form(plural),
            )
            .await
        {
            Err(ApiError::Status { status: 400, .. }) => {
                self.send_write(
                    reqwest::Method::POST,
                    Base::V1,
                    path,
                    &[],
                    &[],
                    form(singular),
                )
                .await?;
                Ok(())
            }
            sent => sent.map(|_| ()),
        }
    }

    /// DELETE de um favorito; um 404 vale como já removido.
    async fn delete_favorite_path(&self, path: &str) -> Result<(), ApiError> {
        match self
            .send_write(reqwest::Method::DELETE, Base::V1, path, &[], &[], None)
            .await
        {
            Ok(_) | Err(ApiError::Status { status: 404, .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Põe ou tira um mix da coleção (`favorites/mixes/{add|remove}`, v2,
    /// `mixIds`).
    async fn set_mix_favorite(&self, id: &model::MixId, add: bool) -> Result<(), ApiError> {
        let mut query = vec![("mixIds", id.0.clone())];
        let path = if add {
            query.push(("onArtifactNotFound", "FAIL".to_string()));
            "favorites/mixes/add"
        } else {
            "favorites/mixes/remove"
        };
        self.send_write(reqwest::Method::PUT, Base::V2, path, &query, &[], None)
            .await?;
        Ok(())
    }

    /// Tira um trn (playlist ou pasta) da coleção, sem apagar nada:
    /// `my-collection/playlists/folders/remove` com `trns`.
    async fn remove_from_collection(&self, trn: String) -> Result<(), ApiError> {
        self.send_write(
            reqwest::Method::PUT,
            Base::V2,
            "my-collection/playlists/folders/remove",
            &[("trns", trn)],
            &[],
            None,
        )
        .await?;
        Ok(())
    }

    /// Cria uma pasta (`folders/create-folder`, com `name` e a pasta-mãe; a
    /// raiz quando `None`).
    pub async fn create_folder(&self, name: &str, parent: Option<&str>) -> Result<(), ApiError> {
        self.send_write(
            reqwest::Method::PUT,
            Base::V2,
            "my-collection/playlists/folders/create-folder",
            &[
                ("name", name.to_string()),
                ("folderId", parent.unwrap_or(ROOT_FOLDER).to_string()),
            ],
            &[],
            None,
        )
        .await?;
        Ok(())
    }

    /// Renomeia uma pasta (`folders/rename`, pelo `trn:folder:{id}`).
    pub async fn rename_folder(&self, id: &str, name: &str) -> Result<(), ApiError> {
        self.send_write(
            reqwest::Method::PUT,
            Base::V2,
            "my-collection/playlists/folders/rename",
            &[
                ("trn", format!("trn:folder:{id}")),
                ("name", name.to_string()),
            ],
            &[],
            None,
        )
        .await?;
        Ok(())
    }

    /// Move playlists para uma pasta (`folders/move`, com `trn:playlist:`);
    /// sem pasta, para a raiz.
    pub async fn move_playlists_to_folder(
        &self,
        playlists: &[model::PlaylistId],
        folder: Option<&str>,
    ) -> Result<(), ApiError> {
        let trns = playlists
            .iter()
            .map(|id| format!("trn:playlist:{}", id.0))
            .collect::<Vec<_>>()
            .join(",");
        self.send_write(
            reqwest::Method::PUT,
            Base::V2,
            "my-collection/playlists/folders/move",
            &[
                ("folderId", folder.unwrap_or(ROOT_FOLDER).to_string()),
                ("trns", trns),
            ],
            &[],
            None,
        )
        .await?;
        Ok(())
    }

    /// Apaga uma pasta. As playlists dela vão para a raiz antes, para que
    /// apagar a pasta nunca tire uma playlist da coleção. A pasta só sai
    /// se a leitura de volta mostrar que ficou vazia (o endpoint de mover
    /// não é verificado, como no TidalFast): com sub-pasta dentro, `409`
    /// e nada removido.
    pub async fn delete_folder(
        &self,
        id: &str,
        playlists: &[model::PlaylistId],
    ) -> Result<(), ApiError> {
        if !playlists.is_empty() {
            self.move_playlists_to_folder(playlists, None).await?;
        }
        let page: serde_json::Value = self
            .get_json(
                Base::V2,
                "my-collection/playlists/folders",
                &[
                    ("folderId", id.to_string()),
                    ("limit", FOLDERS_PAGE_LIMIT.to_string()),
                ],
            )
            .await?;
        if page["items"]
            .as_array()
            .is_none_or(|items| !items.is_empty())
        {
            return Err(ApiError::Status {
                status: 409,
                sub_status: None,
                message: "a pasta ainda tem itens; nada foi apagado".into(),
            });
        }
        self.remove_from_collection(format!("trn:folder:{id}"))
            .await
    }

    /// Anota uma escrita de favorito no cache: sobe a época (leituras
    /// em voo não gravam mais) e atualiza o tipo, se ele estiver lido.
    fn note_favorite_write(&self, change: Option<(model::FavoriteKind, u64)>, added: bool) {
        let mut cache = self.favorites.lock().expect("cache de favoritos");
        cache.epoch += 1;
        let Some((kind, id)) = change else {
            return;
        };
        if let Some(ids) = cache.ids.get_mut(&kind) {
            if added {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            } else {
                ids.retain(|known| *known != id);
            }
        }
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

    /// Uma página das playlists da coleção, próprias e seguidas
    /// (`users/{id}/playlistsAndFavoritePlaylists`, embrulhadas em
    /// `{type, playlist}`), da mais recente à mais antiga.
    pub async fn collection_playlists(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<model::Page<model::Playlist>, ApiError> {
        let id = self.tokens().user_id();
        let asked_limit = limit.min(PLAYLISTS_LIMIT_CAP);
        let page: dto::catalog::PageDto<dto::collection::PlaylistEntryDto> = self
            .get_json(
                Base::V1,
                &format!("users/{id}/playlistsAndFavoritePlaylists"),
                &[
                    ("offset", offset.to_string()),
                    ("limit", asked_limit.to_string()),
                    ("order", "DATE".to_string()),
                    ("orderDirection", "DESC".to_string()),
                ],
            )
            .await?;
        Ok(dto::collection::into_playlist_page(page, asked_limit))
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
                // A raiz não é pasta: as playlists dela ficam soltas.
                if let Some(folder) = folders.iter_mut().find(|folder| folder.id == folder_id) {
                    for playlist in page.playlists() {
                        if !folder.playlists.contains(&playlist) {
                            folder.playlists.push(playlist);
                        }
                    }
                }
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
                        playlists: Vec::new(),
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

    /// A lista de bloqueio de um tipo (`artists` ou `tracks`), em TODAS as
    /// páginas: o TIDAL pagina de 100 em 100 e o `item.id` de cada entrada
    /// é o que interessa. Um teto de 5000 ids impede que uma resposta
    /// patológica (total errado) prenda o cliente; um item sem id some.
    async fn blocked_ids(&self, kind: &str) -> Result<Vec<u64>, ApiError> {
        let user = self.tokens().user_id();
        let path = format!("users/{user}/blocks/{kind}");
        let mut ids = Vec::new();
        let mut offset = 0u32;
        loop {
            let page: dto::catalog::PageDto<dto::collection::BlockEntryDto> = self
                .get_json(
                    Base::V1,
                    &path,
                    &[
                        ("limit", BLOCKS_PAGE_LIMIT.to_string()),
                        ("offset", offset.to_string()),
                    ],
                )
                .await?;
            let got = page.items.len() as u32;
            let total = page.total_number_of_items.unwrap_or(0);
            ids.extend(
                page.items
                    .into_iter()
                    .filter_map(|entry| entry.item)
                    .map(|item| item.id),
            );
            offset = offset.saturating_add(got);
            if got == 0 || offset >= total || offset as usize >= BLOCKS_ITEMS_CAP {
                break;
            }
        }
        Ok(ids)
    }

    /// As listas de bloqueio da conta (regra 13), todas as páginas: os
    /// artistas e as faixas que a fila nunca toca. É a leitura de UMA vez
    /// por sessão que o app faz ao entrar (com retry de 30 s na falha).
    pub async fn blocked_lists(&self) -> Result<model::BlockLists, ApiError> {
        let artists = self.blocked_ids("artists").await?;
        let tracks = self.blocked_ids("tracks").await?;
        Ok(model::BlockLists {
            artists: artists.into_iter().map(model::ArtistId).collect(),
            tracks: tracks.into_iter().map(model::TrackId).collect(),
        })
    }

    /// (regra 13) Bloqueia uma faixa: `POST users/{id}/blocks/tracks` com
    /// o form `trackId` — o campo SINGULAR (o `trackIds` responde 404,
    /// como o TidalFast viu ao vivo em 2026-10-17).
    pub async fn block_track(&self, id: model::TrackId) -> Result<(), ApiError> {
        let user = self.tokens().user_id();
        self.send_write(
            reqwest::Method::POST,
            Base::V1,
            &format!("users/{user}/blocks/tracks"),
            &[],
            &[],
            Some(WriteBody::Form(vec![(
                "trackId".to_string(),
                id.0.to_string(),
            )])),
        )
        .await?;
        Ok(())
    }

    /// (regra 13) Levanta o bloqueio de uma faixa:
    /// `DELETE users/{id}/blocks/tracks/{id}`. Um 404 significa que ela já
    /// não estava bloqueada — o que foi pedido.
    pub async fn unblock_track(&self, id: model::TrackId) -> Result<(), ApiError> {
        let user = self.tokens().user_id();
        match self
            .send_write(
                reqwest::Method::DELETE,
                Base::V1,
                &format!("users/{user}/blocks/tracks/{}", id.0),
                &[],
                &[],
                None,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(ApiError::Status { status: 404, .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// (regra 13) Bloqueia um artista: `POST users/{id}/blocks/artists`
    /// com o form `artistId`.
    pub async fn block_artist(&self, id: model::ArtistId) -> Result<(), ApiError> {
        let user = self.tokens().user_id();
        self.send_write(
            reqwest::Method::POST,
            Base::V1,
            &format!("users/{user}/blocks/artists"),
            &[],
            &[],
            Some(WriteBody::Form(vec![(
                "artistId".to_string(),
                id.0.to_string(),
            )])),
        )
        .await?;
        Ok(())
    }

    /// (regra 13) Levanta o bloqueio de um artista:
    /// `DELETE users/{id}/blocks/artists/{id}`; um 404 vale como já
    /// desbloqueado.
    pub async fn unblock_artist(&self, id: model::ArtistId) -> Result<(), ApiError> {
        let user = self.tokens().user_id();
        match self
            .send_write(
                reqwest::Method::DELETE,
                Base::V1,
                &format!("users/{user}/blocks/artists/{}", id.0),
                &[],
                &[],
                None,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(ApiError::Status { status: 404, .. }) => Ok(()),
            Err(error) => Err(error),
        }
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
    const COLLECTION_PLAYLISTS: &str = include_str!("../tests/fixtures/collection_playlists.json");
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

    /// Copiada de `labs/TidalFast/src/api/tidal/fixtures/favorites_mixes.json`
    /// (dados): um mix em cada uma das duas formas.
    const FAVORITES_MIXES: &str = include_str!("../tests/fixtures/favorites_mixes.json");
    /// Sintética (o TidalFast não tem fixture de `users/{id}/favorites/videos`):
    /// a página v1 dos vídeos favoritados, embrulhados em `{created, item}`.
    const FAVORITES_VIDEOS: &str = include_str!("../tests/fixtures/favorite_videos.json");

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
    async fn favorite_videos_page() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            &user_path("favorites/videos"),
            ScriptedResponse::json(200, FAVORITES_VIDEOS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api.favorite_videos(0, 50).await.expect("vídeos");

        assert_eq!(page.total, 2);
        assert_eq!(page.offset, 0);
        assert_eq!(page.limit, 50);
        assert!(!page.has_more());
        assert_eq!(page.items.len(), 2);
        assert_eq!(
            page.items[0],
            model::Video {
                id: model::VideoId(113_264),
                title: "Around the World".into(),
                artists: vec![model::ArtistRef {
                    id: model::ArtistId(8847),
                    name: "Daft Punk".into(),
                    picture: Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into())),
                }],
                cover: Some(model::Image("9a8b7c6d-5e4f-3a2b-1c0d-9e8f7a6b5c4d".into())),
                duration_secs: 244,
                release_date: Some("2007-05-14".into()),
            }
        );
        assert_eq!(page.items[1].id, model::VideoId(208_625));
        assert_eq!(page.items[1].title, "Starboy");
        assert_eq!(page.items[1].cover, None);

        let gets = testing::gets_to(&server, &user_path("favorites/videos"));
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("order=DATE"), "{path}");
        assert!(path.contains("orderDirection=DESC"), "{path}");
        assert!(path.contains("offset=0"), "{path}");
        assert!(path.contains("limit=50"), "{path}");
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
                last_updated: Some("2026-09-01T10:00:00.000+0000".into()),
                public: Some(false),
                followers: None,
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
    async fn collection_playlists_page() {
        let server = TestServer::start().await;
        let path = user_path("playlistsAndFavoritePlaylists");
        server.on(
            "GET",
            &path,
            ScriptedResponse::json(200, COLLECTION_PLAYLISTS),
        );
        let (_tokens, api) = testing::api(&server);
        let page = api.collection_playlists(0, 500).await.expect("playlists");

        assert_eq!(page.total, 3);
        assert_eq!(page.limit, 50);
        let titles: Vec<&str> = page.items.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["My Friday", "Daily Delta"], "sem playlist, some");
        assert_eq!(page.items[1].creator_name, None);

        let gets = testing::gets_to(&server, &path);
        for part in ["limit=50", "offset=0", "order=DATE", "orderDirection=DESC"] {
            assert!(gets[0].path.contains(part), "{part}: {}", gets[0].path);
        }
    }

    #[tokio::test]
    async fn favorite_mixes_page() {
        let server = TestServer::start().await;
        let path = "/v2/favorites/mixes";
        server.on("GET", path, ScriptedResponse::json(200, FAVORITES_MIXES));
        let (_tokens, api) = testing::api(&server);
        let page = api.favorite_mixes(0, 200).await.expect("mixes");

        assert_eq!(page.total, 2);
        assert_eq!(page.limit, 50);
        assert_eq!(page.items.len(), 2);
        assert_eq!(
            page.items[0],
            model::Mix {
                id: model::MixId("0011a3f1f4f6d36dd5a4c2e9a1c6b0".into()),
                title: "My Mix 1".into(),
                subtitle: Some("Daft Punk, Justice and more".into()),
                image_url: Some("https://images.tidal.com/mix/large.jpg".into()),
                mix_type: Some("DISCOVERY_MIX".into()),
                title_color: None,
            }
        );
        assert_eq!(page.items[1].title, "Get Lucky Radio");
        assert_eq!(page.items[1].mix_type.as_deref(), Some("TRACK_MIX"));

        let gets = testing::gets_to(&server, path);
        for part in ["limit=50", "offset=0", "order=DATE", "orderDirection=DESC"] {
            assert!(gets[0].path.contains(part), "{part}: {}", gets[0].path);
        }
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
                    playlists: vec![model::PlaylistId("pl-1".into())],
                },
                model::PlaylistFolder {
                    id: "f-2".into(),
                    name: "Home".into(),
                    parent: None,
                    playlists: Vec::new(),
                },
                model::PlaylistFolder {
                    id: "f-3".into(),
                    name: "Vinyl".into(),
                    parent: Some("f-1".into()),
                    playlists: Vec::new(),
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

    // ===================== Escrita de favoritos =====================

    /// As requisições de um método cujo caminho começa com o prefixo (a
    /// query — `countryCode` e afins — vem junto no caminho registrado).
    fn sent(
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

    /// Favoritar faixa: POST em `users/{id}/favorites/tracks` com o form
    /// `trackIds` (plural, como o TidalFast manda), no escopo do usuário.
    #[tokio::test]
    async fn add_favorite_track_posts_user_scope() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            &user_path("favorites/tracks"),
            ScriptedResponse::json(201, "{}"),
        );
        let (_tokens, api) = testing::api(&server);

        api.add_favorite(&model::FavoriteItem::Track(model::TrackId(77_646_168)))
            .await
            .expect("favoritar");

        let posts = sent(&server, "POST", &user_path("favorites/tracks"));
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].body_text(), "trackIds=77646168");
    }

    /// Desfavoritar é DELETE no caminho do id; um 404 vale como já fora
    /// da lista.
    #[tokio::test]
    async fn remove_favorite_is_delete() {
        let server = TestServer::start().await;
        server.on(
            "DELETE",
            &user_path("favorites/tracks/77646168"),
            ScriptedResponse::json(204, ""),
        );
        server.on(
            "DELETE",
            &user_path("favorites/tracks/77646169"),
            ScriptedResponse::json(404, "{}"),
        );
        let (_tokens, api) = testing::api(&server);

        api.remove_favorite(&model::FavoriteItem::Track(model::TrackId(77_646_168)))
            .await
            .expect("desfavoritar");
        api.remove_favorite(&model::FavoriteItem::Track(model::TrackId(77_646_169)))
            .await
            .expect("404 já está fora da lista");

        let deletes = sent(&server, "DELETE", &user_path("favorites/tracks/77646168"));
        assert_eq!(deletes.len(), 1);
        assert!(deletes[0].body.is_empty());
        assert!(sent(&server, "POST", &user_path("favorites/tracks")).is_empty());
    }

    /// Seguir artista é favoritar o artista (`favorites/artists` com
    /// `artistIds`); deixar de seguir é o DELETE do mesmo caminho.
    #[tokio::test]
    async fn follow_artist_roundtrip() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            &user_path("favorites/artists"),
            ScriptedResponse::json(201, "{}"),
        );
        server.on(
            "DELETE",
            &user_path("favorites/artists/8847"),
            ScriptedResponse::json(204, ""),
        );
        let (_tokens, api) = testing::api(&server);

        api.follow_artist(model::ArtistId(8847))
            .await
            .expect("seguir");
        api.unfollow_artist(model::ArtistId(8847))
            .await
            .expect("deixar de seguir");

        let posts = sent(&server, "POST", &user_path("favorites/artists"));
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].body_text(), "artistIds=8847");
        assert_eq!(
            sent(&server, "DELETE", &user_path("favorites/artists/8847")).len(),
            1
        );
    }

    /// Um 400 no favoritar repete uma vez com o campo singular (`trackId`,
    /// `albumId`, `artistId`), como o TidalFast faz para os deployments
    /// que ainda só aceitam ele.
    #[tokio::test]
    async fn save_retries_with_the_singular_field_on_400() {
        let server = TestServer::start().await;
        let cases = [
            ("favorites/tracks", "trackIds=77646168", "trackId=77646168"),
            ("favorites/albums", "albumIds=77646168", "albumId=77646168"),
            (
                "favorites/artists",
                "artistIds=77646168",
                "artistId=77646168",
            ),
        ];
        for (path, _, _) in cases {
            server.on(
                "POST",
                &user_path(path),
                ScriptedResponse::json(400, r#"{"status":400}"#),
            );
            server.on("POST", &user_path(path), ScriptedResponse::json(201, "{}"));
        }
        let (_tokens, api) = testing::api(&server);
        let items = [
            model::FavoriteItem::Track(model::TrackId(77_646_168)),
            model::FavoriteItem::Album(model::AlbumId(77_646_168)),
            model::FavoriteItem::Artist(model::ArtistId(77_646_168)),
        ];

        for item in &items {
            api.add_favorite(item).await.expect("o singular é aceito");
        }

        for (path, plural, singular) in cases {
            let posts = sent(&server, "POST", &user_path(path));
            assert_eq!(posts.len(), 2, "{path}: o plural e depois o singular");
            assert_eq!(posts[0].body_text(), plural);
            assert_eq!(posts[1].body_text(), singular);
        }
    }

    /// Desfavoritar com 404 é feito: o item já não está na lista do TIDAL
    /// e nenhuma das três rotas devolve erro a quem chamou.
    #[tokio::test]
    async fn unsave_treats_404_as_done() {
        let server = TestServer::start().await;
        for path in [
            "favorites/tracks/77646168",
            "favorites/albums/77646168",
            "favorites/artists/77646168",
        ] {
            server.on(
                "DELETE",
                &user_path(path),
                ScriptedResponse::json(404, r#"{"status":404}"#),
            );
        }
        let (_tokens, api) = testing::api(&server);

        api.remove_favorite(&model::FavoriteItem::Track(model::TrackId(77_646_168)))
            .await
            .expect("404 da faixa é feito");
        api.remove_favorite(&model::FavoriteItem::Album(model::AlbumId(77_646_168)))
            .await
            .expect("404 do álbum é feito");
        api.remove_favorite(&model::FavoriteItem::Artist(model::ArtistId(77_646_168)))
            .await
            .expect("404 do artista é feito");

        assert_eq!(
            sent(&server, "DELETE", &user_path("favorites/tracks/77646168")).len(),
            1
        );
    }

    /// O cache de ids: a primeira leitura vai ao TIDAL, as escritas o
    /// atualizam (sem repetir a mesma id, sem nova leitura).
    #[tokio::test]
    async fn favorite_ids_cache_updates_after_write() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            &user_path("favorites/ids"),
            ScriptedResponse::json(200, r#"{"TRACK":["1","2"],"ALBUM":[],"ARTIST":[]}"#),
        );
        server.on(
            "POST",
            &user_path("favorites/tracks"),
            ScriptedResponse::json(201, "{}"),
        );
        server.on(
            "DELETE",
            &user_path("favorites/tracks/1"),
            ScriptedResponse::json(204, ""),
        );
        server.on(
            "POST",
            &user_path("favorites/artists"),
            ScriptedResponse::json(201, "{}"),
        );
        server.on(
            "POST",
            &user_path("favorites/albums"),
            ScriptedResponse::json(201, "{}"),
        );
        let (_tokens, api) = testing::api(&server);
        let tracks = model::FavoriteKind::Tracks;

        let ids = api.cached_favorite_ids(tracks).await.expect("ids");
        assert_eq!(ids.ids, vec![1, 2]);

        api.add_favorite(&model::FavoriteItem::Track(model::TrackId(3)))
            .await
            .expect("favoritar");
        api.add_favorite(&model::FavoriteItem::Track(model::TrackId(2)))
            .await
            .expect("de novo não duplica");
        let ids = api.cached_favorite_ids(tracks).await.expect("cache");
        assert_eq!(ids.ids, vec![1, 2, 3]);

        api.remove_favorite(&model::FavoriteItem::Track(model::TrackId(1)))
            .await
            .expect("desfavoritar");
        let ids = api.cached_favorite_ids(tracks).await.expect("cache");
        assert_eq!(ids.ids, vec![2, 3]);

        let artists = model::FavoriteKind::Artists;
        assert!(
            api.cached_favorite_ids(artists)
                .await
                .expect("ids")
                .ids
                .is_empty()
        );
        api.follow_artist(model::ArtistId(8847))
            .await
            .expect("seguir");
        let ids = api.cached_favorite_ids(artists).await.expect("cache");
        assert_eq!(ids.ids, vec![8847]);

        let albums = model::FavoriteKind::Albums;
        assert!(
            api.cached_favorite_ids(albums)
                .await
                .expect("ids")
                .ids
                .is_empty()
        );
        api.add_favorite(&model::FavoriteItem::Album(model::AlbumId(77_646_164)))
            .await
            .expect("favoritar álbum");
        let ids = api.cached_favorite_ids(albums).await.expect("cache");
        assert_eq!(ids.ids, vec![77_646_164]);

        assert_eq!(
            sent(&server, "GET", &user_path("favorites/ids")).len(),
            3,
            "uma leitura por tipo; as escritas não relêem"
        );
    }

    // ===================== Playlists e pastas (escrita) =====================

    /// O valor de uma chave da query de um caminho registrado, decodificado.
    fn query_value(path: &str, key: &str) -> Option<String> {
        let query = path.split_once('?').map_or("", |(_, query)| query);
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.into_owned())
    }

    /// Mover playlists para uma pasta: PUT v2 `folders/move` com `folderId`
    /// e `trns` (`trn:playlist:{id}`, separados por vírgula); sem pasta, a
    /// raiz. Renomear pasta usa `trn:folder:{id}`.
    #[tokio::test]
    async fn folder_move_uses_trn() {
        let server = TestServer::start().await;
        let move_path = "/v2/my-collection/playlists/folders/move";
        let rename_path = "/v2/my-collection/playlists/folders/rename";
        server.on("PUT", move_path, ScriptedResponse::json(200, "{}"));
        server.on("PUT", rename_path, ScriptedResponse::json(200, "{}"));
        let (_tokens, api) = testing::api(&server);
        let playlists = [
            model::PlaylistId("pl-1".into()),
            model::PlaylistId("pl-2".into()),
        ];

        api.move_playlists_to_folder(&playlists, Some("f-1"))
            .await
            .expect("mover");
        api.move_playlists_to_folder(&playlists[..1], None)
            .await
            .expect("para a raiz");
        api.rename_folder("f-1", "Viagem").await.expect("renomear");

        let moves = sent(&server, "PUT", move_path);
        assert_eq!(moves.len(), 2);
        assert_eq!(
            query_value(&moves[0].path, "folderId").as_deref(),
            Some("f-1")
        );
        assert_eq!(
            query_value(&moves[0].path, "trns").as_deref(),
            Some("trn:playlist:pl-1,trn:playlist:pl-2")
        );
        assert_eq!(
            query_value(&moves[1].path, "folderId").as_deref(),
            Some("root")
        );
        assert_eq!(
            query_value(&moves[1].path, "trns").as_deref(),
            Some("trn:playlist:pl-1")
        );

        let renames = sent(&server, "PUT", rename_path);
        assert_eq!(renames.len(), 1);
        assert_eq!(
            query_value(&renames[0].path, "trn").as_deref(),
            Some("trn:folder:f-1")
        );
        assert_eq!(
            query_value(&renames[0].path, "name").as_deref(),
            Some("Viagem")
        );
    }

    /// Apagar pasta com itens: as playlists vão para a raiz antes, e a
    /// pasta só sai se a leitura de volta mostrar que ficou vazia. Com
    /// sub-pasta dentro, nada é removido.
    #[tokio::test]
    async fn delete_folder_refuses_when_not_empty() {
        let server = TestServer::start().await;
        server.on(
            "PUT",
            "/v2/my-collection/playlists/folders/move",
            ScriptedResponse::json(200, "{}"),
        );
        server.on(
            "GET",
            "/v2/my-collection/playlists/folders",
            ScriptedResponse::json(
                200,
                r#"{"items":[{"itemType":"FOLDER","data":{"id":"f-9","name":"Sub"}}],"cursor":null}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);

        let error = api
            .delete_folder("f-1", &[model::PlaylistId("pl-1".into())])
            .await
            .expect_err("pasta não vazia");
        assert!(
            matches!(error, crate::error::ApiError::Status { status: 409, .. }),
            "{error:?}"
        );
        assert!(
            sent(&server, "PUT", "/v2/my-collection/playlists/folders/remove").is_empty(),
            "nada removido"
        );
    }

    // ===================== Bloqueios (regra 13) =====================

    /// As listas de bloqueio vêm em TODAS as páginas (`limit`/`offset` do
    /// envelope); o `item.id` de cada entrada vira o id do `model`.
    #[tokio::test]
    async fn blocked_lists_read_all_pages() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            &user_path("blocks/artists"),
            ScriptedResponse::json(
                200,
                r#"{"limit":2,"offset":0,"totalNumberOfItems":3,"items":[
                    {"item":{"id":8847,"name":"Daft Punk"}},
                    {"item":{"id":3532225,"name":"Pharrell Williams"}}
                ]}"#,
            ),
        );
        server.on(
            "GET",
            &user_path("blocks/artists"),
            ScriptedResponse::json(
                200,
                r#"{"limit":2,"offset":2,"totalNumberOfItems":3,"items":[
                    {"item":{"id":99,"name":"Terceiro"}}
                ]}"#,
            ),
        );
        server.on(
            "GET",
            &user_path("blocks/tracks"),
            ScriptedResponse::json(
                200,
                r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[
                    {"item":{"id":77646168,"title":"Get Lucky"}},
                    {"item":{"id":"77646169"}}
                ]}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let lists = api.blocked_lists().await.expect("listas de bloqueio");

        assert_eq!(
            lists.artists,
            vec![
                model::ArtistId(8847),
                model::ArtistId(3_532_225),
                model::ArtistId(99)
            ]
        );
        assert_eq!(
            lists.tracks,
            vec![model::TrackId(77_646_168), model::TrackId(77_646_169)]
        );

        let gets = testing::gets_to(&server, &user_path("blocks/artists"));
        assert_eq!(gets.len(), 2, "andou as duas páginas");
        assert!(gets[0].path.contains("offset=0"), "{}", gets[0].path);
        assert!(gets[1].path.contains("offset=2"), "{}", gets[1].path);
        assert!(
            gets.iter().all(|get| get.path.contains("limit=100")),
            "janela de 100"
        );
    }

    /// Bloquear/desbloquear faixa: POST com o form `trackId` singular e
    /// DELETE no caminho do id; um 404 do DELETE vale como já desbloqueada.
    #[tokio::test]
    async fn block_and_unblock_track_writes() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            &user_path("blocks/tracks"),
            ScriptedResponse::json(201, "{}"),
        );
        server.on(
            "DELETE",
            "/v1/users/12345678/blocks/tracks/77646168",
            ScriptedResponse::json(204, ""),
        );
        server.on(
            "DELETE",
            "/v1/users/12345678/blocks/tracks/77646169",
            ScriptedResponse::json(404, r#"{"status":404,"subStatus":404}"#),
        );
        let (_tokens, api) = testing::api(&server);

        api.block_track(model::TrackId(77_646_168))
            .await
            .expect("bloquear");
        let posts: Vec<_> = server
            .requests()
            .into_iter()
            .filter(|request| {
                request.method == "POST" && request.path.starts_with(&user_path("blocks/tracks"))
            })
            .collect();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].body_text(), "trackId=77646168");

        api.unblock_track(model::TrackId(77_646_168))
            .await
            .expect("desbloquear");
        api.unblock_track(model::TrackId(77_646_169))
            .await
            .expect("404 já está desbloqueada");
    }

    /// Bloquear/desbloquear artista: POST com o form `artistId` e DELETE
    /// no caminho do id (404 também vale).
    #[tokio::test]
    async fn block_and_unblock_artist_writes() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            &user_path("blocks/artists"),
            ScriptedResponse::json(201, "{}"),
        );
        server.on(
            "DELETE",
            "/v1/users/12345678/blocks/artists/8847",
            ScriptedResponse::json(204, ""),
        );
        server.on(
            "DELETE",
            "/v1/users/12345678/blocks/artists/3",
            ScriptedResponse::json(404, "{}"),
        );
        let (_tokens, api) = testing::api(&server);

        api.block_artist(model::ArtistId(8847))
            .await
            .expect("bloquear");
        let posts: Vec<_> = server
            .requests()
            .into_iter()
            .filter(|request| {
                request.method == "POST" && request.path.starts_with(&user_path("blocks/artists"))
            })
            .collect();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].body_text(), "artistId=8847");

        api.unblock_artist(model::ArtistId(8847))
            .await
            .expect("desbloquear");
        api.unblock_artist(model::ArtistId(3))
            .await
            .expect("404 já está desbloqueado");
    }
}
