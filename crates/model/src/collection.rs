use serde::{Deserialize, Serialize};

use crate::{Album, AlbumId, Artist, ArtistId, MixId, Playlist, PlaylistId, Track, TrackId};

/// O tipo de favorito que a lista de ids traz. Fica no `model` (e não só
/// no `tidal`) porque é parte da assinatura pública de `favorite_ids` e
/// a coleção do app também o nomeia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FavoriteKind {
    Tracks,
    Albums,
    Artists,
}

/// Os ids dos favoritos de um tipo, numa lista só (é o cache barato de
/// "está favoritado?": uma chamada traz todos os ids da conta).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteIds {
    pub ids: Vec<u64>,
}

/// Um item que a conta favorita (ou segue: artista e playlist alheia são
/// favoritos no TIDAL).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FavoriteItem {
    Track(TrackId),
    Album(AlbumId),
    Artist(ArtistId),
    Playlist(PlaylistId),
    Mix(MixId),
}

/// As listas de bloqueio da conta (`users/{id}/blocks/{artists,tracks}`,
/// todas as páginas): o que a fila nunca toca (regra 13). Vídeos ficam de
/// fora — o TIDAL não os bloqueia.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockLists {
    /// Os artistas bloqueados.
    pub artists: Vec<ArtistId>,
    /// As faixas bloqueadas ("Don't play this").
    pub tracks: Vec<TrackId>,
}

/// Uma pasta de playlists da coleção do usuário (v2
/// `my-collection/playlists/folders`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaylistFolder {
    pub id: String,
    pub name: String,
    /// A pasta em que ela está; `None` no nível raiz.
    pub parent: Option<String>,
    /// As playlists dela, na ordem do TIDAL.
    #[serde(default)]
    pub playlists: Vec<PlaylistId>,
}

/// Um item do recentemente tocado (`me/player/recently-played`): o que
/// foi tocado e quando — o segundo campo é o `playedAt` como o TIDAL o
/// manda (texto, sem parse).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RecentItem {
    Track(Track, String),
    Album(Album, String),
    Artist(Artist, String),
    Playlist(Playlist, String),
}
