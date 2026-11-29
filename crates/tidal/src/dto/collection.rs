//! Os DTOs da coleção e das listas da conta: os favoritos embrulhados
//! (`{created, item}`), os ids dos favoritos (`{TRACK: [...], ...}`), as
//! páginas de pastas de playlists (v2 `my-collection/playlists/folders`,
//! na forma `{items: [{itemType, data}], cursor}`) e o recentemente tocado
//! (`me/player/recently-played`), com a conversão para o `model`.

use serde::de::DeserializeOwned;
use serde_json::Value;
use tidalgpui_model as model;

use super::catalog::{AlbumDto, ArtistDto, PageDto, PlaylistDto, TrackDto, id_u64, null_default};
use super::text;

/// Uma entrada das listas de bloqueio (`users/{id}/blocks/{artists,tracks}`
/// embrulha cada item em `{item: {id, …}}`). O `model::BlockLists` só
/// precisa do id; o resto (nome, título) é do diálogo da F7.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct BlockEntryDto {
    pub item: Option<BlockIdDto>,
}

/// O id de um item bloqueado.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct BlockIdDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
}

/// Uma entrada de favorito (`users/{id}/favorites/{kind}` embrulha cada
/// item em `{created, item}` — o `created` não entra no `model`); entrada
/// sem item é um favorito que já não existe mais e some na conversão.
#[derive(Debug, serde::Deserialize)]
#[serde(bound(deserialize = "T: serde::Deserialize<'de>"))]
pub(crate) struct FavoriteEntryDto<T> {
    #[serde(default)]
    pub item: Option<T>,
}

/// A página de favoritos: entradas sem item somem; o `total` é o do
/// envelope e o `limit`, a janela que o TIDAL respondeu (senão a pedida)
/// — como em `into_track_page`.
pub(crate) fn into_favorite_page<T, U>(
    page: PageDto<FavoriteEntryDto<T>>,
    asked_limit: u32,
    convert: impl FnMut(T) -> U,
) -> model::Page<U> {
    let scanned = page.items.len() as u32;
    model::Page {
        items: page
            .items
            .into_iter()
            .filter_map(|entry| entry.item)
            .map(convert)
            .collect(),
        offset: page.offset.unwrap_or(0),
        limit: page.limit.unwrap_or(asked_limit),
        total: page.total_number_of_items.unwrap_or(0),
        scanned,
    }
}

/// Uma entrada de `users/{id}/playlistsAndFavoritePlaylists`
/// (`{type, created, playlist}`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct PlaylistEntryDto {
    pub playlist: Option<PlaylistDto>,
}

/// A página das playlists da coleção: entradas sem playlist somem.
pub(crate) fn into_playlist_page(
    page: PageDto<PlaylistEntryDto>,
    asked_limit: u32,
) -> model::Page<model::Playlist> {
    let scanned = page.items.len() as u32;
    model::Page {
        items: page
            .items
            .into_iter()
            .filter_map(|entry| entry.playlist)
            .map(PlaylistDto::into_playlist)
            .collect(),
        offset: page.offset.unwrap_or(0),
        limit: page.limit.unwrap_or(asked_limit),
        total: page.total_number_of_items.unwrap_or(0),
        scanned,
    }
}

/// A resposta de `users/{id}/favorites/ids`: um vetor de ids em texto por
/// tipo (`TRACK`, `ALBUM`, `ARTIST`, `PLAYLIST`, `VIDEO` — o TIDAL manda
/// as chaves em maiúsculas).
#[derive(Debug, Default, serde::Deserialize)]
pub(crate) struct FavoriteIdsDto {
    #[serde(
        default,
        rename = "TRACK",
        alias = "track",
        deserialize_with = "null_default"
    )]
    track: Vec<String>,
    #[serde(
        default,
        rename = "ALBUM",
        alias = "album",
        deserialize_with = "null_default"
    )]
    album: Vec<String>,
    #[serde(
        default,
        rename = "ARTIST",
        alias = "artist",
        deserialize_with = "null_default"
    )]
    artist: Vec<String>,
}

impl FavoriteIdsDto {
    /// Os ids do tipo pedido, como números; id que não é número some (o
    /// `model` numera faixas, álbuns e artistas — uma playlist não cabe no
    /// `u64` e não entra nesta lista).
    pub(crate) fn ids_of(&self, kind: model::FavoriteKind) -> model::FavoriteIds {
        let raw = match kind {
            model::FavoriteKind::Tracks => &self.track,
            model::FavoriteKind::Albums => &self.album,
            model::FavoriteKind::Artists => &self.artist,
        };
        model::FavoriteIds {
            ids: raw
                .iter()
                .filter_map(|id| id.trim().parse::<u64>().ok())
                .collect(),
        }
    }
}

/// Uma página de `v2/my-collection/playlists/folders`.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct FolderPageDto {
    #[serde(deserialize_with = "null_default")]
    items: Vec<Value>,
    cursor: Option<String>,
}

/// Uma pasta filha encontrada numa página de pastas.
pub(crate) struct FolderChild {
    pub id: String,
    pub name: String,
}

impl FolderPageDto {
    /// O cursor da página seguinte, quando há.
    pub(crate) fn next_cursor(&self) -> Option<&str> {
        text(&self.cursor)
    }

    /// As playlists da página (`itemType` `PLAYLIST`): o uuid sai de
    /// `data.uuid` ou `data.id`.
    pub(crate) fn playlists(&self) -> Vec<model::PlaylistId> {
        self.items
            .iter()
            .filter(|item| {
                item.get("itemType")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("playlist"))
            })
            .filter_map(|item| {
                let data = item.get("data").unwrap_or(item);
                id_text(data.get("uuid")).or_else(|| id_text(data.get("id")))
            })
            .filter(|id| !id.is_empty())
            .map(model::PlaylistId)
            .collect()
    }

    /// As pastas da página (`itemType` `FOLDER`): o id sai de `data.id`,
    /// de `item.id` ou do último trecho do `trn` (`trn:folder:<id>`); o
    /// nome, de `data.name` ou de `item.name`. Entrada de pasta sem id
    /// some (não dá para andar nela).
    pub(crate) fn folders(&self) -> Vec<FolderChild> {
        self.items
            .iter()
            .filter(|item| {
                item.get("itemType")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("folder"))
            })
            .filter_map(|item| {
                let data = item.get("data").unwrap_or(item);
                let id = id_text(data.get("id"))
                    .or_else(|| id_text(item.get("id")))
                    .or_else(|| {
                        item.get("trn")
                            .or(data.get("trn"))
                            .and_then(Value::as_str)
                            .and_then(|trn| trn.rsplit(':').next())
                            .map(str::to_string)
                    })?;
                if id.is_empty() {
                    return None;
                }
                let name = data
                    .get("name")
                    .or(item.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                Some(FolderChild { id, name })
            })
            .collect()
    }
}

/// Um id de `data`/`item` como texto (chega número ou texto).
fn id_text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// A resposta de `me/player/recently-played`: a lista do que foi tocado
/// (o envelope traz também `cursor`, que este cliente não segue — a
/// primeira página, com `before` vazio, basta para a Home).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct RecentlyPlayedDto {
    #[serde(deserialize_with = "null_default")]
    items: Vec<RecentEntryDto>,
}

impl RecentlyPlayedDto {
    pub(crate) fn into_recent_items(self) -> Vec<model::RecentItem> {
        self.items
            .into_iter()
            .filter_map(RecentEntryDto::into_recent_item)
            .collect()
    }
}

/// Uma entrada do recentemente tocado. O TIDAL manda `{itemType, data,
/// playedAt}` (a mesma forma das pastas de `my-collection`); `type`/`item`
/// e `played_at`/`created` entram como sinônimos porque o endpoint já
/// apareceu das duas formas nos clientes de terceiros.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct RecentEntryDto {
    #[serde(rename = "itemType", alias = "type")]
    item_type: Option<String>,
    #[serde(rename = "playedAt", alias = "played_at", alias = "created")]
    played_at: Option<String>,
    #[serde(rename = "data", alias = "item")]
    data: Option<Value>,
}

impl RecentEntryDto {
    /// O item convertido, com o `played_at` como veio (texto, sem parse);
    /// tipo que este cliente não mostra (mix, vídeo, upload) e payload
    /// que não decodifica somem — nunca é erro da lista inteira.
    pub(crate) fn into_recent_item(self) -> Option<model::RecentItem> {
        let kind = text(&self.item_type)?.to_ascii_uppercase();
        let played_at = text(&self.played_at).unwrap_or_default().to_string();
        let payload = self.data?;
        match kind.as_str() {
            "TRACK" | "TRACKS" => decode::<TrackDto>(&payload)
                .map(|dto| model::RecentItem::Track(dto.into_track(), played_at)),
            "ALBUM" | "ALBUMS" => decode::<AlbumDto>(&payload)
                .map(|dto| model::RecentItem::Album(dto.into_album(), played_at)),
            "ARTIST" | "ARTISTS" => decode::<ArtistDto>(&payload)
                .map(|dto| model::RecentItem::Artist(dto.into_artist(), played_at)),
            "PLAYLIST" | "PLAYLISTS" => decode::<PlaylistDto>(&payload)
                .map(|dto| model::RecentItem::Playlist(dto.into_playlist(), played_at)),
            _ => None,
        }
    }
}

/// JSON decodificado; o que falha vale `None` (a leitura tolerante).
fn decode<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A entrada do recentemente tocado nas duas formas vistas nos
    /// clientes de terceiros (`itemType`/`data`/`playedAt` e
    /// `type`/`item`/`created`) mapeia igual; tipo desconhecido, entrada
    /// sem tipo e payload que não decodifica somem.
    #[test]
    fn recent_entry_reads_both_field_spellings_and_skips_the_unknown() {
        let entry: RecentEntryDto = serde_json::from_value(serde_json::json!({
            "type": "track",
            "item": {"id": 7, "title": "Só", "duration": 60, "allowStreaming": true},
            "created": "2026-11-26T21:00:00.000+0000"
        }))
        .expect("entrada");
        assert!(
            matches!(entry.into_recent_item(), Some(model::RecentItem::Track(track, played_at))
                if track.id == model::TrackId(7) && played_at == "2026-11-26T21:00:00.000+0000"),
        );

        let entry: RecentEntryDto = serde_json::from_value(serde_json::json!({
            "itemType": "PLAYLIST",
            "playedAt": "2026-11-25T18:00:00.000+0000",
            "data": {"uuid": "p-1", "title": "Minha"}
        }))
        .expect("entrada");
        assert!(
            matches!(entry.into_recent_item(), Some(model::RecentItem::Playlist(playlist, played_at))
                if playlist.id == model::PlaylistId("p-1".into()) && played_at == "2026-11-25T18:00:00.000+0000"),
        );

        for raw in [
            serde_json::json!({"itemType": "MIX", "data": {"id": "x"}}),
            serde_json::json!({"data": {"id": 1}}),
            serde_json::json!({"itemType": "TRACK", "data": "não objeto"}),
            serde_json::json!({"itemType": "TRACK"}),
        ] {
            let entry: RecentEntryDto = serde_json::from_value(raw).expect("entrada");
            assert!(entry.into_recent_item().is_none());
        }

        // Sem `playedAt`, o item segue com texto vazio.
        let entry: RecentEntryDto = serde_json::from_value(serde_json::json!({
            "itemType": "ARTIST", "data": {"id": 8847, "name": "Daft Punk"}
        }))
        .expect("entrada");
        assert!(
            matches!(entry.into_recent_item(), Some(model::RecentItem::Artist(artist, played_at))
                if artist.id == model::ArtistId(8847) && played_at.is_empty()),
        );
    }

    #[test]
    fn favorite_ids_pick_the_kind_and_skip_non_numeric() {
        let dto: FavoriteIdsDto = serde_json::from_value(serde_json::json!({
            "TRACK": ["77646168", "abc"],
            "ALBUM": null,
            "ARTIST": ["8847"]
        }))
        .expect("ids");
        assert_eq!(
            dto.ids_of(model::FavoriteKind::Tracks),
            model::FavoriteIds {
                ids: vec![77_646_168]
            }
        );
        assert_eq!(
            dto.ids_of(model::FavoriteKind::Albums),
            model::FavoriteIds { ids: vec![] },
            "lista nula vale vazia"
        );
        assert_eq!(
            dto.ids_of(model::FavoriteKind::Artists),
            model::FavoriteIds { ids: vec![8847] }
        );
    }

    #[test]
    fn folder_page_reads_folders_and_the_cursor() {
        let page: FolderPageDto = serde_json::from_value(serde_json::json!({
            "items": [
                {"itemType": "FOLDER", "data": {"id": "f-1", "name": "Road trip"}},
                {"itemType": "FOLDER", "trn": "trn:folder:f-2", "name": "Pelo trn"},
                {"itemType": "FOLDER", "data": {"name": "sem id"}},
                {"itemType": "PLAYLIST", "data": {"uuid": "pl-1", "title": "One"}}
            ],
            "cursor": "c1"
        }))
        .expect("página");
        let folders = page.folders();
        assert_eq!(folders.len(), 2, "só pastas, e pasta sem id some");
        assert_eq!(folders[0].id, "f-1");
        assert_eq!(folders[0].name, "Road trip");
        assert_eq!(folders[1].id, "f-2", "o id sai do último trecho do trn");
        assert_eq!(folders[1].name, "Pelo trn", "o nome sai do item");
        assert_eq!(page.next_cursor(), Some("c1"));

        let empty: FolderPageDto = serde_json::from_value(serde_json::json!({})).expect("vazia");
        assert!(empty.folders().is_empty());
        assert_eq!(empty.next_cursor(), None);
    }
}
