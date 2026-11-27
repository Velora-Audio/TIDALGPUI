use serde::{Deserialize, Serialize};

use crate::{Album, Artist, Playlist, Track};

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

/// Uma pasta de playlists da coleção do usuário (v2
/// `my-collection/playlists/folders`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaylistFolder {
    pub id: String,
    pub name: String,
    /// A pasta em que ela está; `None` no nível raiz.
    pub parent: Option<String>,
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
