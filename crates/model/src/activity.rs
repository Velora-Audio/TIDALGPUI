//! O "My Activity" do TIDAL: os meses com relatório e os artistas mais
//! ouvidos de um mês.

use crate::{ArtistId, Image};

/// Um mês do calendário; a ordem é a do tempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActivityMonth {
    pub year: i32,
    /// De 1 a 12.
    pub month: u32,
}

/// Um artista do ranking de um mês.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityArtist {
    pub id: ArtistId,
    pub name: String,
    pub streams: u64,
    /// A foto do próprio artista: sem ela os cards mostram o microfone.
    pub picture: Option<Image>,
    /// A capa de álbum que a lista usa quando não há foto.
    pub cover: Option<Image>,
    /// A cor que o TIDAL tira da foto, para tingir os cards.
    pub color: Option<[u8; 3]>,
}

/// O relatório de um mês.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActivityReport {
    /// Do mais ouvido ao menos ouvido, no máximo [`TOP_ARTISTS`].
    pub artists: Vec<ActivityArtist>,
    /// Os dias até o mês fechar, enquanto ele corre.
    pub days_left: Option<u32>,
    pub disclaimer: Option<ActivityDisclaimer>,
    /// Os meses que o próprio relatório diz existirem.
    pub timeline: Vec<ActivityMonth>,
}

/// A nota do TIDAL sob a lista.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityDisclaimer {
    pub text: String,
    /// Sempre uma página `http`/`https`; `None` sem uma.
    pub url: Option<String>,
}

/// Quantos artistas a lista do TIDAL mostra.
pub const TOP_ARTISTS: usize = 25;
