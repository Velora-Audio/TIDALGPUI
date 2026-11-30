use serde::{Deserialize, Serialize};

use crate::{Album, Artist, Image, Mix, Playlist, Track, Video};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    pub title: Option<String>,
    pub layout: ShelfLayout,
    /// Um cartão por item; `marks` são as marcas daquele cartão
    /// (upload, em destaque, pago para tocar).
    pub items: Vec<ShelfCard>,
    pub more: Option<String>,
    /// O "Porque você ouviu/gostou": o disco ouvido, que o cabeçalho
    /// mostra em duas linhas (kicker + título) com a capa. `#[serde(default)]`:
    /// o JSON guardado sem o campo continua decodificando (sem cabeçalho).
    #[serde(default)]
    pub header_title: Option<String>,
    /// A capa do disco do cabeçalho; sem ela, só o texto.
    #[serde(default)]
    pub header_cover: Option<Image>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShelfCard {
    pub item: ShelfItem,
    pub marks: Vec<CardMark>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShelfLayout {
    Cards,
    Compact,
    Shortcuts,
    List,
    /// Links de página numa fileira de pílulas (`PAGE_LINKS_CLOUD`).
    Pills,
    /// Links de página numa grade com ícone (`PAGE_LINKS`).
    Links,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShelfItem {
    Track(Track),
    Album(Album),
    Artist(Artist),
    Playlist(Playlist),
    Mix(Mix),
    Video(Video),
    Promo {
        title: Option<String>,
        /// O kicker em maiúsculas ("Fresh picks" vira "FRESH PICKS"), como
        /// o TIDAL manda no `header` da promoção.
        #[serde(default)]
        kicker: Option<String>,
        /// A linha de texto sob o título (`shortSubHeader`); ausente ou em
        /// branco vale ausente.
        #[serde(default)]
        text: Option<String>,
        image: Option<Image>,
        path: Option<String>,
    },
    Shortcut {
        title: String,
        image: Option<Image>,
        path: String,
    },
    /// Um link para outra página do TIDAL (gênero, humor, década, "New").
    PageLink {
        title: String,
        /// O caminho da página, para o `page_shelves`.
        path: String,
        /// O nome do ícone que o TIDAL manda, quando manda.
        icon: Option<String>,
    },
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CardMark {
    Upload,
    Spotlighted,
    PayToStream,
}
